//! The signing ports of the Server (SEC-admission-bootstrap-ca-optional): what signs an Agent's
//! certificate signing request, and what signs an audit checkpoint, with the values they name.

use base64::Engine as _;
use sha2::{Digest, Sha256};

use crate::trust::revocation::{CertId, Facts, Signed, SubjectValues};

/// What asked for a signature with a token key, as its audit entry names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UseCase {
    /// A host certificate for a valid renewal proof.
    Renewal,
    /// A host certificate for an approved enrolment request.
    EnrolmentApproval,
    /// A host certificate for a member's CSR on its own connection.
    MemberCsr,
    /// A bootstrap certificate for an operator's request.
    BootstrapIssue,
}
impl UseCase {
    /// The name the audit entry gives it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            UseCase::Renewal => "renewal",
            UseCase::EnrolmentApproval => "enrolment_approval",
            UseCase::MemberCsr => "member_csr",
            UseCase::BootstrapIssue => "bootstrap_issue",
        }
    }
}

/// The kind of a key a request asks to be certified, or a CA signs with
/// (SEC-post-quantum-hybrid §43).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyKind {
    /// ECDSA, Ed25519 or RSA.
    Classical,
    /// ML-DSA-65, only where the build carries it, as `hivevm_tls::ml_dsa::available` answers.
    MlDsa65,
}

/// The CSR flow's port (SEC-admission-bootstrap-ca-optional): what signs an Agent's certificate
/// signing request. The local CA ([`ClientCa`](crate::trust::ca::ClientCa)) is the adapter the
/// composition root wires when `[client_ca]` is configured.
pub trait CertificateSigner: Send + Sync {
    /// The signed certificate, PEM, for a CSR in PEM, and what it says about itself. Its subject
    /// carries `subject` — the values copied from the bootstrap certificate or the predecessor
    /// (CLT-modes-and-gateway-bounds §23 and SEC-enrolment-bootstrap-or-token §18) — and never the
    /// request's. `use_case` is what asked for it, which the audit entry of a signature with a
    /// token key names (SEC-admission-bootstrap-ca-optional §38).
    ///
    /// # Errors
    /// Returns an error when the request does not parse or cannot be signed.
    fn sign(
        &self,
        csr_pem: &str,
        host: &str,
        subject: &SubjectValues,
        use_case: UseCase,
    ) -> Result<Signed, String>;

    /// The certificate a CSR proves it renews, when it carries a renewal proof
    /// (CLT-modes-and-gateway-bounds §18); `Ok(None)` when it carries none.
    ///
    /// # Errors
    /// Returns the `BadRequest` text for a proof that does not hold.
    fn renewal_proof(&self, csr_pem: &str) -> Result<Option<Facts>, String>;

    /// The issuer and serial of the bootstrap certificate a CSR's bootstrap proof names
    /// (CLT-modes-and-gateway-bounds §18), read without checking the proof; `Ok(None)` when it
    /// carries none.
    ///
    /// # Errors
    /// Returns the `BadRequest` text for a proof that does not parse.
    fn bootstrap_proof_id(&self, csr_pem: &str) -> Result<Option<CertId>, String>;

    /// Checks the request's claims to an `instance_uid` against its sender's
    /// (SEC-admission-bootstrap-ca-optional).
    ///
    /// # Errors
    /// Returns the `BadRequest` text for a request that claims another identity.
    fn check_claims(&self, csr_pem: &str, sender: &[u8]) -> Result<(), String>;

    /// The kind of the key a CSR asks to be certified, which the rules of signing turn on
    /// (SEC-post-quantum-hybrid §43). A signer that holds no CA of that kind refuses it,
    /// and so is a request for an ML-DSA-44 or ML-DSA-87 key refused. Every signer answers it, so
    /// none takes an ML-DSA request for a classical one by default.
    ///
    /// # Errors
    /// Returns the `BadRequest` text, naming the missing CA or the parameter set.
    fn requested_kind(&self, csr_pem: &str) -> Result<KeyKind, String>;

    /// The kind of the CA whose subject hashes to `issuer` ([`CertId::issuer`]), when it is one
    /// of the client CAs this signer knows: its own, or another of `[tls] client_ca_file`.
    fn issuer_kind(&self, issuer: &str) -> Option<KeyKind>;
}

/// The signer port for checkpoints
/// (SEC-admission-bootstrap-ca-optional §37):
/// the audit key, by its label, with its public half.
pub trait CheckpointSigner: Send + Sync {
    /// The key's label.
    fn label(&self) -> &str;

    /// The public half as DER `SubjectPublicKeyInfo`.
    fn public_key_der(&self) -> Vec<u8>;

    /// Signs the SHA-256 `digest` with ECDSA P-256: one `C_Sign`, answered as a DER
    /// `ECDSA-Sig-Value`.
    ///
    /// # Errors
    /// Returns the token's error when it does not sign.
    fn sign_digest(&self, digest: &[u8]) -> Result<Vec<u8>, String>;
}

/// The SHA-256, hex, of a public key as DER `SubjectPublicKeyInfo`: what a checkpoint's `key`
/// names.
#[must_use]
pub fn key_sha256(spki: &[u8]) -> String {
    hex::encode(Sha256::digest(spki))
}

/// A public key as DER `SubjectPublicKeyInfo`, as PEM.
#[must_use]
pub fn public_pem(spki: &[u8]) -> String {
    let encoded = base64::engine::general_purpose::STANDARD.encode(spki);
    let mut pem = String::from("-----BEGIN PUBLIC KEY-----\n");
    for chunk in encoded.as_bytes().chunks(64) {
        pem.push_str(&String::from_utf8_lossy(chunk));
        pem.push('\n');
    }
    pem.push_str("-----END PUBLIC KEY-----\n");
    pem
}
