//! The audit key's adapter and the checkpoints' source on the filesystem
//! (SEC-audit-records-chained, SRV-groups-ranked-stores-behind-ports §17).
//!
//! About once a minute, and at an orderly shutdown, the process that signs writes the entry
//! `audit.checkpoint` into its own chain. It names the head of every chain and is signed with the
//! audit key on the PKCS#11 token. Whoever can rewrite the store but cannot use the token cannot
//! cut, remove or rewrite a chain before the newest checkpoint unseen: `server audit-verify
//! --audit-key` checks every chain against the checkpoints.
//!
//! The checkpoint's entry, the port that tells the writer which heads it names, and the check
//! `audit-verify` runs are the core's, in `domain::audit`. This module holds what is technology:
//! [`AuditKey`], which checks a signature with the public key, the wait for the token's signature,
//! and [`OneChain`], the source of the filesystem store.

use std::time::Duration;

use base64::Engine as _;
use serde_json::Value;

use crate::domain::audit::{CheckpointKey, CheckpointSource, Prepared, Tip};
use crate::trust::signing::key_sha256;

/// How long the writer waits for the token's signature before it takes the checkpoint back.
pub const SIGN_WAIT: Duration = Duration::from_secs(2);

/// The source of the filesystem store: the Server signs, its own chain is the only one, and the
/// newest checkpoint is the one it wrote last or found at startup.
#[derive(Debug)]
pub struct OneChain {
    tip: Option<Tip>,
}

impl OneChain {
    /// The source that goes on from `tip`, the newest checkpoint the record holds.
    #[must_use]
    pub fn new(tip: Option<Tip>) -> Self {
        OneChain { tip }
    }
}

impl CheckpointSource for OneChain {
    fn prepare(&mut self) -> Result<Option<Prepared>, String> {
        Ok(Some(Prepared {
            tip: self.tip.clone(),
            heads: Vec::new(),
        }))
    }

    fn written(&mut self, tip: Tip) {
        self.tip = Some(tip);
    }
}

/// The audit key a verifier checks against: its public half as PEM.
#[derive(Clone, Debug)]
pub struct AuditKey {
    spki: Vec<u8>,
    /// The uncompressed P-256 point inside it.
    point: Vec<u8>,
    sha256: String,
}

impl AuditKey {
    /// Reads the public key PEM `pem`.
    ///
    /// # Errors
    /// Returns an error when it is no PEM `PUBLIC KEY` holding a P-256 key.
    pub fn from_pem(pem: &[u8]) -> Result<Self, String> {
        // One block, read here: the text between its armour lines is base64 of the DER.
        let text = std::str::from_utf8(pem).map_err(|_| "the audit key is no PEM".to_string())?;
        let (_, rest) = text
            .split_once("-----BEGIN PUBLIC KEY-----")
            .ok_or_else(|| "the audit key's PEM holds no PUBLIC KEY".to_string())?;
        let (body, _) = rest
            .split_once("-----END PUBLIC KEY-----")
            .ok_or_else(|| "the audit key's PEM does not end its PUBLIC KEY".to_string())?;
        let body: String = body.split_whitespace().collect();
        let der = base64::engine::general_purpose::STANDARD
            .decode(body)
            .map_err(|e| format!("the audit key's PEM is no base64: {e}"))?;
        Self::from_der(&der)
    }

    /// Reads the public key from DER `SubjectPublicKeyInfo`.
    ///
    /// # Errors
    /// Returns an error when it is no P-256 key.
    pub fn from_der(spki: &[u8]) -> Result<Self, String> {
        use x509_parser::prelude::FromDer as _;
        let (rest, info) = x509_parser::x509::SubjectPublicKeyInfo::from_der(spki)
            .map_err(|e| format!("the audit key is no public key: {e}"))?;
        if !rest.is_empty() {
            return Err("the audit key has bytes after its public key".to_string());
        }
        let curve = info
            .algorithm
            .parameters
            .as_ref()
            .and_then(|parameters| parameters.as_oid().ok());
        if info.algorithm.algorithm != x509_parser::oid_registry::OID_KEY_TYPE_EC_PUBLIC_KEY
            || curve != Some(x509_parser::oid_registry::OID_EC_P256)
        {
            return Err(
                "the audit key is not an ECDSA key on the curve P-256, as the audit key is"
                    .to_string(),
            );
        }
        let point = info.subject_public_key.data.to_vec();
        if point.len() != 65 || point[0] != 4 {
            return Err("the audit key is not an uncompressed P-256 key".to_string());
        }
        Ok(AuditKey {
            spki: spki.to_vec(),
            point,
            sha256: key_sha256(spki),
        })
    }

    /// The SHA-256 of the key a checkpoint names.
    #[must_use]
    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    /// The key as DER `SubjectPublicKeyInfo`.
    #[must_use]
    pub fn der(&self) -> &[u8] {
        &self.spki
    }
}

impl CheckpointKey for AuditKey {
    fn sha256(&self) -> &str {
        AuditKey::sha256(self)
    }

    fn verifies(&self, line: &str, sig: &[u8]) -> bool {
        let Ok(mut value) = serde_json::from_str::<Value>(line) else {
            return false;
        };
        if let Some(object) = value.as_object_mut() {
            object.remove("sig");
        }
        ring::signature::UnparsedPublicKey::new(
            &ring::signature::ECDSA_P256_SHA256_ASN1,
            &self.point,
        )
        .verify(value.to_string().as_bytes(), sig)
        .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The audit key is read only as a P-256 public key: another curve, another algorithm, or
    /// bytes after the key are refused, naming it.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn an_audit_key_not_on_p256_is_refused() {
        let p256 = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("key");
        let pem = p256.public_key_pem();
        assert!(AuditKey::from_pem(pem.as_bytes()).is_ok());
        for other in [&rcgen::PKCS_ECDSA_P384_SHA384, &rcgen::PKCS_ED25519] {
            let key = rcgen::KeyPair::generate_for(other).expect("key");
            let err = AuditKey::from_pem(key.public_key_pem().as_bytes()).expect_err("refused");
            assert!(err.contains("P-256"), "{err}");
        }
        let mut trailing = rcgen::PublicKeyData::subject_public_key_info(&p256);
        trailing.push(0);
        assert!(AuditKey::from_der(&trailing).is_err());
    }
}
