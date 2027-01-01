//! Enrolment: the client certificate this Client asks the Server to issue
//! (SEC-admission-bootstrap-ca-optional).
//!
//! The Baseline's CSR flow keeps the private key on the host. This module generates that key and
//! the request over its public half, and takes in the certificate that comes back through the
//! ordinary connection-settings offer. What leaves the host is a signing request; what is written
//! beside it is a key nothing ever sends.
//!
//! Enrolment is driven by capability, not by a switch in `supervisor.toml`: a Client asks when the
//! Server says it signs (`AcceptsConnectionSettingsRequest`) and it has no certificate, or the one
//! it holds is two thirds through its life. A Server that declares nothing is never asked, which is
//! the protocol's own negotiation rule — and a certificate obtained before mutual TLS is switched
//! on is exactly what makes switching it on uneventful.

use std::path::Path;

use rcgen::{CertificateParams, KeyPair};
use tracing::{info, warn};
use zeroize::Zeroizing;

use crate::config::ClientConfig;
use crate::connection::tls::{
    ISSUED_CERT_FILE, ISSUED_KEY_FILE, PENDING_CERT_FILE, PENDING_CSR_FILE, PENDING_KEY_FILE,
};
use crate::observability::telemetry::{CertificateEnds, CertificateRole, Validity, CERTIFICATES};
use hivevm_nofollow::HeldDir;

/// A certificate is renewed once it is this far through its validity — early enough that a Server
/// that cannot sign for a while costs nothing, and that the attempt can fail twice before the
/// certificate it replaces actually expires.
const RENEW_AFTER: f64 = 2.0 / 3.0;

/// The PEM certificate signing request to send, or `None` when this Client needs no certificate
/// right now.
///
/// A request in flight is re-sent unchanged until it is answered: an enrolment waits for an
/// operator, and the Server's queue knows a request by its public key
/// (SEC-enrolment-bootstrap-or-token §14). Generating one **writes the private key** to the state
/// directory before the request goes out, as a pending key beside the one in force, so an answer
/// arriving after a restart is still usable and the certificate in force keeps its own key until
/// the new one is proved.
pub fn request(config: &ClientConfig) -> Option<Vec<u8>> {
    if !needs_certificate(config) {
        return None;
    }
    if let Some(pending) = pending(config) {
        return Some(pending);
    }
    match generate(config) {
        Ok(csr) => {
            info!("requesting a client certificate from the Server");
            Some(csr)
        }
        Err(e) => {
            warn!(error = %e, "cannot build a certificate signing request");
            None
        }
    }
}

/// Stores an issued certificate beside the key it was requested for, putting it in force on the
/// next connection (SEC-admission-bootstrap-ca-optional).
///
/// The certificate and its key are two files, so the swap runs in an order every step of which
/// [`recover`] completes: the certificate is staged whole beside the pending key, then the key goes
/// into force, then the certificate. A crash after the staging leaves the old pair in force and
/// the new one staged; a crash after the key leaves the staged certificate as the one thing to
/// finish.
///
/// # Errors
/// Returns an error when the certificate cannot be written, or when no pending key is there to go
/// with it — a certificate this Client did not ask for is refused rather than stored.
pub fn accept(state_dir: &Path, cert_pem: &[u8]) -> Result<(), String> {
    accept_into(state_dir, cert_pem, &CERTIFICATES)
}

/// [`accept`], keeping the end of the certificate then in force in `ends`: a renewed certificate
/// replaces the end kept before it (CLT-client-measures §27).
fn accept_into(state_dir: &Path, cert_pem: &[u8], ends: &CertificateEnds) -> Result<(), String> {
    let pending = state_dir.join(PENDING_KEY_FILE);
    if !pending.exists() {
        return Err(format!(
            "an offered certificate has no key to go with it — {} is missing",
            pending.display()
        ));
    }
    // Whole or not at all, through a temporary name and a rename in the held directory, so a link
    // the service's account put at either name is replaced rather than written through
    // (CLT-service-accounts-sysusers-network).
    // Owner-only, as every file of the Client's in a state directory the process account's group
    // may pass through (CLT-service-accounts-sysusers-network §21).
    held(state_dir)?
        .write(PENDING_CERT_FILE, cert_pem, 0o600)
        .map_err(|e| format!("cannot store the issued certificate: {e}"))?;
    recover(state_dir)?;
    // What is in force now, read back: a staged certificate that certified no key was dropped.
    if let Ok(in_force) =
        held(state_dir)?.read(ISSUED_CERT_FILE, crate::connection::tls::MAX_PEM_BYTES)
    {
        keep_end(ends, CertificateRole::Client, &in_force);
    }
    Ok(())
}

/// The state directory, held without following a link at its name: an install enrols as root in a
/// directory that belongs to the service's account (CLT-service-accounts-sysusers-network).
pub(crate) fn held(state_dir: &Path) -> Result<HeldDir, String> {
    HeldDir::open(state_dir).map_err(|e| format!("cannot open {}: {e}", state_dir.display()))
}

/// Completes a swap [`accept`] began, when one was cut short: a staged certificate goes into force
/// beside the key it certifies — the pending key, which goes into force first, or the key already
/// in force when the crash came between the two renames. A staged certificate that certifies
/// neither is stale and dropped, so it is never paired with a key it does not belong to. Nothing
/// staged is nothing to do — a pending key alone is a request in flight. Run before the identity
/// in force is read.
///
/// # Errors
/// Returns an error when a file of the swap cannot be renamed or removed.
pub fn recover(state_dir: &Path) -> Result<(), String> {
    // A state directory not made yet holds nothing to recover; one that is a link is refused.
    let dir = match HeldDir::open(state_dir) {
        Ok(dir) => dir,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("cannot open {}: {e}", state_dir.display())),
    };
    let cert_pem = match dir.read(PENDING_CERT_FILE, crate::connection::tls::MAX_PEM_BYTES) {
        Ok(cert_pem) => cert_pem,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => {
            return Err(format!(
                "cannot read {}: {e}",
                state_dir.join(PENDING_CERT_FILE).display()
            ))
        }
    };
    if certifies(&dir, &cert_pem, PENDING_KEY_FILE) {
        dir.rename(PENDING_KEY_FILE, ISSUED_KEY_FILE)
            .map_err(|e| format!("cannot put the issued key in force: {e}"))?;
    } else if !certifies(&dir, &cert_pem, ISSUED_KEY_FILE) {
        let staged = state_dir.join(PENDING_CERT_FILE);
        warn!(file = %staged.display(), "a staged certificate certifies no key on this host; dropping it");
        return dir
            .remove(PENDING_CERT_FILE)
            .map_err(|e| format!("cannot remove {}: {e}", staged.display()));
    }
    dir.rename(PENDING_CERT_FILE, ISSUED_CERT_FILE)
        .map_err(|e| format!("cannot put the issued certificate in force: {e}"))?;
    // The request is answered — unless a later one is in flight beside it.
    if !state_dir.join(PENDING_KEY_FILE).exists() {
        let _ = dir.remove(PENDING_CSR_FILE);
    }
    Ok(())
}

/// Whether the PEM certificate `cert_pem` is issued for the private key in the file `key_name`.
fn certifies(dir: &HeldDir, cert_pem: &[u8], key_name: &str) -> bool {
    use rcgen::PublicKeyData as _;
    let Ok(key_bytes) = dir.read(key_name, crate::connection::tls::MAX_PEM_BYTES) else {
        return false;
    };
    let Ok(key_pem) = std::str::from_utf8(&key_bytes) else {
        return false;
    };
    let Ok(key) = KeyPair::from_pem(key_pem) else {
        return false;
    };
    let Ok((_, block)) = x509_parser::pem::parse_x509_pem(cert_pem) else {
        return false;
    };
    block
        .parse_x509()
        .is_ok_and(|cert| cert.public_key().raw == key.subject_public_key_info().as_slice())
}

/// The SHA-256 fingerprint of the key a request in flight asks to be certified — the one logged
/// when the request was generated, and the `id` the Server's queue lists it under
/// (SEC-enrolment-bootstrap-or-token §16). `None` when no request is in flight or its key cannot be
/// read.
#[must_use]
pub fn pending_fingerprint(state_dir: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    let pem = hivevm_nofollow::read(
        &state_dir.join(PENDING_KEY_FILE),
        crate::connection::tls::MAX_PEM_BYTES,
    )
    .ok()?;
    let key = KeyPair::from_pem(std::str::from_utf8(&pem).ok()?).ok()?;
    Some(hex::encode(Sha256::digest(key.public_key_raw())))
}

/// The request in flight, if one is: its key and its CSR are both on disk.
fn pending(config: &ClientConfig) -> Option<Vec<u8>> {
    if !config.state_dir.join(PENDING_KEY_FILE).exists() {
        return None;
    }
    hivevm_nofollow::read(
        &config.state_dir.join(PENDING_CSR_FILE),
        crate::connection::tls::MAX_PEM_BYTES,
    )
    .ok()
    .map(|mut csr| std::mem::take(&mut *csr))
}

/// Whether this Client should ask for a certificate: it has none, or the one it has is into its
/// renewal window.
fn needs_certificate(config: &ClientConfig) -> bool {
    let cert = config.state_dir.join(ISSUED_CERT_FILE);
    let key = config.state_dir.join(ISSUED_KEY_FILE);
    if !cert.exists() || !key.exists() {
        return true;
    }
    match renewal_due(&cert) {
        Ok(due) => due,
        Err(e) => {
            // A certificate that cannot be read is one that cannot be presented either; asking for
            // a new one is the recovery, and refusing to ask would strand the host.
            warn!(error = %e, "cannot read the stored client certificate; requesting a new one");
            true
        }
    }
}

/// Whether the stored certificate is at least [`RENEW_AFTER`] through its validity.
fn renewal_due(cert_file: &Path) -> Result<bool, String> {
    let pem = hivevm_nofollow::read(cert_file, crate::connection::tls::MAX_PEM_BYTES)
        .map_err(|e| format!("cannot read {}: {e}", cert_file.display()))?;
    let Validity {
        not_before,
        not_after,
    } = validity(&pem).map_err(|e| format!("cannot read {}: {e}", cert_file.display()))?;
    let life = not_after - not_before;
    if life <= 0 {
        return Ok(true);
    }
    let elapsed = crate::observability::telemetry::unix_seconds() - not_before;
    #[allow(clippy::cast_precision_loss)] // seconds of a certificate's life fit an f64 exactly
    Ok(elapsed as f64 >= life as f64 * RENEW_AFTER)
}

/// The validity of the first certificate of a PEM text: the leaf, where it carries its chain.
///
/// Read with `x509-parser` — the parser rcgen itself uses, whose own X.509 entry point is private.
///
/// # Errors
/// Returns an error when the text holds no certificate that parses.
pub fn validity(cert_pem: &[u8]) -> Result<Validity, String> {
    let (_, block) = x509_parser::pem::parse_x509_pem(cert_pem).map_err(|e| e.to_string())?;
    let certificate = block.parse_x509().map_err(|e| e.to_string())?;
    let validity = certificate.validity();
    Ok(Validity {
        not_before: validity.not_before.timestamp(),
        not_after: validity.not_after.timestamp(),
    })
}

/// Reads the end of the certificate `cert_pem` of `role` and keeps it in `ends`
/// (CLT-client-measures §27). The first end kept for a role is checked at once, as the
/// start of the Client's hourly check (CLT-client-measures §28).
pub fn keep_end(ends: &CertificateEnds, role: CertificateRole, cert_pem: &[u8]) {
    match validity(cert_pem) {
        Ok(validity) => {
            if ends.keep(role, validity).is_none() {
                warn_if_ending(
                    role,
                    validity,
                    crate::observability::telemetry::unix_seconds(),
                );
            }
        }
        Err(e) => {
            warn!(role = role.name(), error = %e, "cannot read the end of a certificate; not measuring it");
        }
    }
}

/// Warns for each certificate kept in `ends` that has less than a sixth of its validity left at
/// `now` (CLT-client-measures §28).
pub fn warn_near_end(ends: &CertificateEnds, now: i64) {
    for role in [CertificateRole::Client, CertificateRole::Gateway] {
        if let Some(validity) = ends.kept(role) {
            warn_if_ending(role, validity, now);
        }
    }
}

/// The warning for one certificate, naming its role, its end and the time left.
fn warn_if_ending(role: CertificateRole, validity: Validity, now: i64) {
    let left = validity.not_after.saturating_sub(now);
    let life = validity.not_after.saturating_sub(validity.not_before);
    if left.saturating_mul(6) >= life {
        return;
    }
    let end = time::OffsetDateTime::from_unix_timestamp(validity.not_after)
        .ok()
        .and_then(|end| {
            end.format(&time::format_description::well_known::Rfc3339)
                .ok()
        })
        .unwrap_or_else(|| validity.not_after.to_string());
    warn!(
        role = role.name(),
        end = %end,
        left = %time_left(left),
        "the {} certificate has less than a sixth of its validity left; renew or replace it",
        role.name()
    );
}

/// `seconds` as days, hours and minutes, or how long ago a certificate ended.
fn time_left(seconds: i64) -> String {
    let magnitude = seconds.unsigned_abs();
    let (days, hours, minutes) = (
        magnitude / 86_400,
        magnitude % 86_400 / 3600,
        magnitude % 3600 / 60,
    );
    let span = format!("{days}d {hours}h {minutes}m");
    if seconds < 0 {
        format!("ended {span} ago")
    } else {
        span
    }
}

/// Generates the keypair and the request over it. The key lands in the state directory; only the
/// request travels.
fn generate(config: &ClientConfig) -> Result<Vec<u8>, String> {
    // P-256 by name, as the Client has always made its key: rcgen's default is P-384 since 0.14.11.
    let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)
        .map_err(|e| format!("cannot generate a key: {e}"))?;
    // The subject says which Client this is, for a human reading a certificate — never for the
    // Server to match on (SEC-admission-bootstrap-ca-optional): identity is `instance_uid`, and the
    // Server may re-key it.
    let mut params = CertificateParams::new(vec![config.name.clone()])
        .map_err(|e| format!("cannot build a certificate request: {e}"))?;
    // The subject an operator reads in the enrolment queue (SEC-enrolment-bootstrap-or-token §16);
    // rcgen's default names every host alike.
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, config.name.clone());
    // A renewal says which certificate it renews, signed with that certificate's key
    // (CLT-modes-and-gateway-bounds §18): the Server carries the host on from it even when a
    // Gateway is in between.
    if let Some(proof) = renewal_proof(config, &key) {
        let uri = rcgen::string::Ia5String::try_from(proof)
            .map_err(|e| format!("cannot build a renewal proof: {e}"))?;
        params.subject_alt_names.push(rcgen::SanType::URI(uri));
    } else if let Some(proof) = bootstrap_proof(config, &key) {
        // An enrolment says which bootstrap certificate it enrols with, signed with its key
        // (CLT-modes-and-gateway-bounds): the Server files the request under it, directly or
        // through a Gateway.
        let uri = rcgen::string::Ia5String::try_from(proof)
            .map_err(|e| format!("cannot build a bootstrap proof: {e}"))?;
        params.subject_alt_names.push(rcgen::SanType::URI(uri));
    }
    let csr = params
        .serialize_request(&key)
        .map_err(|e| format!("cannot build a certificate request: {e}"))?
        .pem()
        .map_err(|e| format!("cannot encode the certificate request: {e}"))?;

    // Held without following a link at its name, and each file written whole over a link at its
    // own: an install enrols as root in a directory that belongs to the service's account
    // (CLT-service-accounts-sysusers-network). Passed through by the process group where one is
    // registered (CLT-service-accounts-sysusers-network §21).
    crate::platform::storage::create_shared_dir(
        &config.state_dir,
        &config.state_dir,
        config.process_account_group,
        crate::platform::storage::Shared::Traversed,
    )
    .map_err(|e| format!("cannot create {}: {e}", config.state_dir.display()))?;
    let dir = HeldDir::open(&config.state_dir)
        .map_err(|e| format!("cannot open {}: {e}", config.state_dir.display()))?;
    // The key is written no wider than its owner, the mode set in the open call so it is never on
    // disk at the umask default even briefly; it replaces a key file a prior enrolment left at a
    // wider mode. On Windows the state directory's ACL under `%ProgramData%` protects it
    // (CLT-installed-service-and-layout).
    dir.write(
        PENDING_KEY_FILE,
        Zeroizing::new(key.serialize_pem()).as_bytes(),
        0o600,
    )
    .map_err(|e| format!("cannot store the private key: {e}"))?;
    // Owner-only, as every file of the Client's in a state directory the process account's group
    // may pass through (CLT-service-accounts-sysusers-network §21).
    dir.write(PENDING_CSR_FILE, csr.as_bytes(), 0o600)
        .map_err(|e| format!("cannot store the certificate request: {e}"))?;
    // What the operator matches in the enrolment queue (SEC-enrolment-bootstrap-or-token §16): the
    // same SHA-256 the Server lists as the request's key fingerprint.
    {
        use sha2::{Digest, Sha256};
        info!(
            key_fingerprint = %hex::encode(Sha256::digest(key.public_key_raw())),
            "certificate request generated; an enrolling host waits for an operator's approval"
        );
    }
    Ok(csr.into_bytes())
}

/// The renewal proof for `new_key`, while a certificate and its key are in force; `None` for a
/// first enrolment, or when they cannot be read — the Server then renews what the connection
/// presents.
fn renewal_proof(config: &ClientConfig, new_key: &KeyPair) -> Option<String> {
    use base64::Engine as _;
    use rcgen::{PublicKeyData as _, SigningKey as _};
    use sha2::{Digest as _, Sha256};
    let dir = HeldDir::open(&config.state_dir).ok()?;
    let cert_pem = dir
        .read(ISSUED_CERT_FILE, crate::connection::tls::MAX_PEM_BYTES)
        .ok()?;
    let key_pem = dir
        .read(ISSUED_KEY_FILE, crate::connection::tls::MAX_PEM_BYTES)
        .ok()?;
    let (_, block) = x509_parser::pem::parse_x509_pem(&cert_pem).ok()?;
    let old_key = KeyPair::from_pem(std::str::from_utf8(&key_pem).ok()?).ok()?;
    let new_key_sha256 = Sha256::digest(new_key.subject_public_key_info());
    let signature = old_key
        .sign(&fleet_protocol::renewal::statement(&new_key_sha256))
        .ok()?;
    Some(format!(
        "{}{}",
        fleet_protocol::renewal::URI_PREFIX,
        base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(fleet_protocol::renewal::encode(&block.contents, &signature))
    ))
}

/// The bootstrap proof for `new_key` (CLT-modes-and-gateway-bounds), while this Client holds no
/// certificate the Server issued: the certificate it presents — the bootstrap certificate it enrols
/// with — and a signature with that certificate's key. `None` with nothing to present, or when the
/// pair cannot be read or its key cannot sign; the Server then reads the certificate from the
/// handshake of a direct connection. A certificate an operator provisioned cannot be told apart
/// from a bootstrap one here, so it is proved the same way, and the Server renews it as one without
/// a proof.
fn bootstrap_proof(config: &ClientConfig, new_key: &KeyPair) -> Option<String> {
    use base64::Engine as _;
    use rcgen::{PublicKeyData as _, SigningKey as _};
    use sha2::{Digest as _, Sha256};
    if config.is_enrolled() {
        return None;
    }
    let identity = crate::connection::tls::client_tls(config).ok()?.identity?;
    // Read here only to sign, from a buffer wiped on drop
    // (DEV-communication-libraries-count-senders §3).
    let certificate = hivevm_tls::certificates(&identity.cert_pem).ok()?;
    let leaf = certificate.first()?;
    let key = KeyPair::from_pem(std::str::from_utf8(&identity.key_pem).ok()?).ok()?;
    let new_key_sha256 = Sha256::digest(new_key.subject_public_key_info());
    let signature = key
        .sign(&fleet_protocol::bootstrap_proof::statement(&new_key_sha256))
        .ok()?;
    Some(format!(
        "{}{}",
        fleet_protocol::bootstrap_proof::URI_PREFIX,
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(
            fleet_protocol::bootstrap_proof::encode(leaf.as_ref(), &signature)
        )
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(state_dir: &Path) -> ClientConfig {
        ClientConfig {
            state_dir: state_dir.to_path_buf(),
            ..ClientConfig::default()
        }
    }

    /// A fresh host asks, and the key is on disk before the request leaves — but the Client still
    /// presents nothing, because half an identity is not one.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_client_without_a_certificate_asks_and_keeps_its_key() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = config(dir.path());
        let csr = request(&config).expect("a request");
        assert!(String::from_utf8_lossy(&csr).contains("BEGIN CERTIFICATE REQUEST"));
        assert!(dir.path().join(PENDING_KEY_FILE).exists());
        assert!(config.client_identity().is_none(), "a key alone is inert");
        assert_eq!(
            request(&config).expect("asked again"),
            csr,
            "a request in flight is re-sent unchanged until it is answered"
        );
    }

    /// The key a request is made over stays ECDSA P-256, the curve the Client has always made,
    /// whatever rcgen's default is. No clause binds the Client's own key to a curve; this keeps
    /// today's behaviour.
    #[test]
    fn the_key_a_request_is_made_over_is_ecdsa_p256() {
        let dir = tempfile::tempdir().expect("tempdir");
        request(&config(dir.path())).expect("a request");
        let pem = std::fs::read_to_string(dir.path().join(PENDING_KEY_FILE)).expect("read");
        let key = KeyPair::from_pem(&pem).expect("key");
        assert_eq!(key.algorithm(), &rcgen::PKCS_ECDSA_P256_SHA256);
    }

    /// The private key is never on disk wider than its owner — set in the open call, so there is no
    /// window between a world-readable create and a later chmod for a local attacker to read it.
    #[cfg(unix)]
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn the_private_key_is_written_owner_only() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let config = config(dir.path());
        request(&config).expect("a request");

        let mode = dir
            .path()
            .join(PENDING_KEY_FILE)
            .metadata()
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "the private key must be owner-only");
    }

    /// A state directory the request creates is owner-only, like every other one the Client
    /// creates for its secrets — the key in it is `0600`, and the directory listing is no wider.
    #[cfg(unix)]
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn the_state_directory_a_request_creates_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let state_dir = dir.path().join("state");
        request(&config(&state_dir)).expect("a request");
        let mode = state_dir.metadata().expect("metadata").permissions().mode();
        assert_eq!(
            mode & 0o777,
            0o700,
            "the state directory must be owner-only"
        );
    }

    /// Where a process account is registered, its group passes through the state directory, and
    /// the request and the certificate are the Client's alone: `0600`, beside the key.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn with_a_process_account_the_request_and_the_certificate_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let state_dir = dir.path().join("state");
        let mut config = config(&state_dir);
        // SAFETY: getegid(2) cannot fail and touches no memory.
        let group = unsafe { libc::getegid() };
        config.process_account_group = Some(crate::supervisor::ports::ProcessAccountGroup(group));
        let signed = sign(request(&config).expect("a request"));
        let mode = |name: &str| {
            state_dir
                .join(name)
                .metadata()
                .expect("metadata")
                .permissions()
                .mode()
                & 0o7777
        };
        assert_eq!(
            mode(""),
            0o710,
            "passed through by the process account's group"
        );
        assert_eq!(mode(PENDING_CSR_FILE), 0o600);
        accept(&state_dir, signed.as_bytes()).expect("accept");
        assert_eq!(mode(ISSUED_CERT_FILE), 0o600);
        assert_eq!(mode(ISSUED_KEY_FILE), 0o600);
    }

    /// Signs `csr` the way a Server does.
    fn sign(csr: Vec<u8>) -> String {
        let ca_key = KeyPair::generate().expect("ca key");
        let mut ca_params = CertificateParams::new(vec!["test-ca".to_string()]).expect("ca params");
        ca_params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let ca_cert = ca_params.self_signed(&ca_key).expect("ca");
        let issuer = rcgen::Issuer::from_ca_cert_pem(&ca_cert.pem(), ca_key).expect("issuer");
        rcgen::CertificateSigningRequestParams::from_pem(&String::from_utf8(csr).unwrap())
            .expect("csr")
            .signed_by(&issuer)
            .expect("signed")
            .pem()
    }

    /// Whether the certificate and the key in force belong together.
    fn pair_in_force_matches(state_dir: &Path) -> bool {
        use rcgen::PublicKeyData as _;
        let cert_pem = std::fs::read(state_dir.join(ISSUED_CERT_FILE)).expect("certificate");
        let key_pem = std::fs::read_to_string(state_dir.join(ISSUED_KEY_FILE)).expect("key");
        let (_, block) = x509_parser::pem::parse_x509_pem(&cert_pem).expect("pem");
        let cert = block.parse_x509().expect("x509");
        let key = KeyPair::from_pem(&key_pem).expect("key pem");
        cert.public_key().raw == key.subject_public_key_info().as_slice()
    }

    /// A host enrolled once, with a renewal requested and answered: the pair in force is the old
    /// one, the pending key the new one, and `signed` its certificate.
    fn renewal_answered(state_dir: &Path) -> String {
        let config = config(state_dir);
        accept(state_dir, sign(request(&config).expect("first")).as_bytes()).expect("accept");
        sign(generate(&config).expect("a renewal request"))
    }

    /// Storing an issued certificate is two files, and a crash between them must not leave a
    /// certificate in force beside a key it does not belong to: from the certificate staged
    /// beside the pending key, and from the key put in force before the certificate, the next start
    /// completes the swap into the new pair.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_swap_cut_short_recovers_to_a_matching_pair() {
        // Staged, nothing renamed yet.
        let dir = tempfile::tempdir().expect("tempdir");
        let signed = renewal_answered(dir.path());
        std::fs::write(dir.path().join(PENDING_CERT_FILE), &signed).expect("stage");
        recover(dir.path()).expect("recover");
        assert!(pair_in_force_matches(dir.path()));
        assert_eq!(
            std::fs::read_to_string(dir.path().join(ISSUED_CERT_FILE)).expect("cert"),
            signed,
            "the swap is completed, not undone"
        );
        assert!(!dir.path().join(PENDING_KEY_FILE).exists());
        assert!(!dir.path().join(PENDING_CERT_FILE).exists());
        assert!(!dir.path().join(PENDING_CSR_FILE).exists());

        // The key in force already, the certificate still staged.
        let dir = tempfile::tempdir().expect("tempdir");
        let signed = renewal_answered(dir.path());
        std::fs::write(dir.path().join(PENDING_CERT_FILE), &signed).expect("stage");
        std::fs::rename(
            dir.path().join(PENDING_KEY_FILE),
            dir.path().join(ISSUED_KEY_FILE),
        )
        .expect("key in force");
        assert!(!pair_in_force_matches(dir.path()), "the torn state");
        recover(dir.path()).expect("recover");
        assert!(pair_in_force_matches(dir.path()));
        assert_eq!(
            std::fs::read_to_string(dir.path().join(ISSUED_CERT_FILE)).expect("cert"),
            signed
        );
    }

    /// A request in flight with nothing staged is no torn swap: recovery leaves it alone.
    #[test]
    fn recovery_leaves_a_request_in_flight_alone() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _ = renewal_answered(dir.path());
        recover(dir.path()).expect("recover");
        assert!(dir.path().join(PENDING_KEY_FILE).exists());
        assert!(dir.path().join(PENDING_CSR_FILE).exists());
        assert!(pair_in_force_matches(dir.path()));
    }

    /// A staged certificate is put in force only beside the key it certifies. Left staged after
    /// its key went into force, it outlives the next renewal's pending key — and is paired with the
    /// key in force, not with that one; a staged certificate that certifies neither is dropped.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_stale_staged_certificate_is_never_paired_with_another_key() {
        let dir = tempfile::tempdir().expect("tempdir");
        let signed = renewal_answered(dir.path());
        std::fs::write(dir.path().join(PENDING_CERT_FILE), &signed).expect("stage");
        std::fs::rename(
            dir.path().join(PENDING_KEY_FILE),
            dir.path().join(ISSUED_KEY_FILE),
        )
        .expect("key in force");
        // The next renewal, before any start completed the swap.
        generate(&config(dir.path())).expect("another request");
        let next_key = std::fs::read(dir.path().join(PENDING_KEY_FILE)).expect("pending");

        recover(dir.path()).expect("recover");
        assert!(pair_in_force_matches(dir.path()));
        assert_eq!(
            std::fs::read_to_string(dir.path().join(ISSUED_CERT_FILE)).expect("cert"),
            signed
        );
        assert_eq!(
            std::fs::read(dir.path().join(PENDING_KEY_FILE)).expect("still pending"),
            next_key,
            "the request in flight is left alone"
        );

        // A certificate for a key this host does not hold.
        let stranger =
            sign(generate(&config(tempfile::tempdir().expect("t").path())).expect("csr"));
        std::fs::write(dir.path().join(PENDING_CERT_FILE), stranger).expect("stage");
        recover(dir.path()).expect("recover");
        assert!(!dir.path().join(PENDING_CERT_FILE).exists(), "dropped");
        assert!(pair_in_force_matches(dir.path()));
        assert!(dir.path().join(PENDING_KEY_FILE).exists());
    }

    /// `accept` stopped at each of its steps — a directory standing where the step writes makes
    /// exactly that write fail — leaves a state `recover` turns into a matching pair.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn accept_cut_short_at_any_step_recovers_to_a_matching_pair() {
        for (blocked, completes) in [
            (PENDING_CERT_FILE, false),
            (ISSUED_KEY_FILE, true),
            (ISSUED_CERT_FILE, true),
        ] {
            let dir = tempfile::tempdir().expect("tempdir");
            let signed = renewal_answered(dir.path());
            let target = dir.path().join(blocked);
            let _ = std::fs::remove_file(&target);
            std::fs::create_dir_all(target.join("in-the-way")).expect("block");

            accept(dir.path(), signed.as_bytes()).expect_err(blocked);
            std::fs::remove_dir_all(&target).expect("unblock");
            recover(dir.path()).expect("recover");
            assert!(pair_in_force_matches(dir.path()), "{blocked}");
            assert_eq!(
                dir.path().join(PENDING_KEY_FILE).exists(),
                !completes,
                "{blocked}: the swap is completed exactly when the certificate was staged"
            );
        }
    }

    /// What comes back is stored beside the key and is what the Client presents from then on.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn an_issued_certificate_becomes_the_identity() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = config(dir.path());
        let csr = request(&config).expect("a request");

        // Stand in for the Server: sign what was actually sent.
        let ca_key = KeyPair::generate().expect("ca key");
        let mut ca_params = CertificateParams::new(vec!["test-ca".to_string()]).expect("ca params");
        ca_params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let ca_cert = ca_params.self_signed(&ca_key).expect("ca");
        let issuer = rcgen::Issuer::from_ca_cert_pem(&ca_cert.pem(), ca_key).expect("issuer");
        let signed =
            rcgen::CertificateSigningRequestParams::from_pem(&String::from_utf8(csr).unwrap())
                .expect("csr")
                .signed_by(&issuer)
                .expect("signed");

        accept(dir.path(), signed.pem().as_bytes()).expect("accept");
        let (cert, key) = config.client_identity().expect("an identity");
        assert_eq!(cert, dir.path().join(ISSUED_CERT_FILE));
        assert_eq!(key, dir.path().join(ISSUED_KEY_FILE));
        // And with one in force and fresh, nothing more is asked for.
        assert!(request(&config).is_none());
    }

    /// A certificate the Client never asked for has no key to go with it, and is refused rather
    /// than written where the connection code would then try to present it.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_certificate_without_a_pending_key_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let error = accept(dir.path(), b"-----BEGIN CERTIFICATE-----").expect_err("refused");
        assert!(error.contains("no key to go with it"), "{error}");
    }

    /// The bootstrap proof `csr` carries: its certificate, and whether its signature verifies with
    /// that certificate's key over the request's own key.
    fn bootstrap_proof_of(csr: &[u8]) -> Option<(Vec<u8>, bool)> {
        use base64::Engine as _;
        use sha2::{Digest as _, Sha256};
        let der = hivevm_pki::csr::der(csr).expect("one PEM block");
        let encoded =
            hivevm_pki::csr::requested_uri(&der, fleet_protocol::bootstrap_proof::URI_PREFIX)
                .expect("a request")?;
        let content = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(encoded)
            .expect("base64url");
        let (cert, signature) = fleet_protocol::bootstrap_proof::decode(&content).expect("a proof");
        let (_, request) = <x509_parser::certification_request::X509CertificationRequest as
            x509_parser::prelude::FromDer<'_, _>>::from_der(&der)
        .expect("csr");
        let new_key = Sha256::digest(request.certification_request_info.subject_pki.raw);
        let (_, parsed) =
            <x509_parser::certificate::X509Certificate as x509_parser::prelude::FromDer<'_, _>>::from_der(cert)
                .expect("certificate");
        let verifies = ring::signature::UnparsedPublicKey::new(
            &ring::signature::ECDSA_P256_SHA256_ASN1,
            parsed.public_key().subject_public_key.data.as_ref(),
        )
        .verify(
            &fleet_protocol::bootstrap_proof::statement(&new_key),
            signature,
        )
        .is_ok();
        Some((cert.to_vec(), verifies))
    }

    /// An enrolling Client proves in its request the bootstrap certificate it presents — from the
    /// configured pair, and from the identity a `bootstrap.p12` opened to — signed with its key;
    /// once it holds a certificate the Server issued, its renewal carries a renewal proof alone.
    /// Verifies: CLT-modes-and-gateway-bounds
    #[test]
    fn an_enrolment_request_proves_its_bootstrap_certificate() {
        let dir = tempfile::tempdir().expect("tempdir");
        let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("key");
        let cert = CertificateParams::new(vec!["bootstrap".to_string()])
            .expect("params")
            .self_signed(&key)
            .expect("cert");
        std::fs::write(dir.path().join("bootstrap.pem"), cert.pem()).expect("write");
        std::fs::write(dir.path().join("bootstrap-key.pem"), key.serialize_pem()).expect("write");
        let state_dir = dir.path().join("state");
        let enrolling = ClientConfig {
            tls: Some(crate::config::TlsConfig {
                ca_file: None,
                cert_file: Some(dir.path().join("bootstrap.pem")),
                key_file: Some(dir.path().join("bootstrap-key.pem")),
            }),
            ..config(&state_dir)
        };
        let csr = request(&enrolling).expect("a request");
        assert_eq!(
            bootstrap_proof_of(&csr),
            Some((cert.der().to_vec(), true)),
            "the proof names the bootstrap certificate and its key signed the request's"
        );

        let p12_state = dir.path().join("p12-state");
        let from_p12 = ClientConfig {
            bootstrap_identity: Some(
                fleet_protocol::identity::BootstrapIdentity {
                    cert_pem: cert.pem().into_bytes(),
                    key_pem: zeroize::Zeroizing::new(key.serialize_pem().into_bytes()),
                }
                .into(),
            ),
            ..config(&p12_state)
        };
        let csr = request(&from_p12).expect("a request");
        assert_eq!(bootstrap_proof_of(&csr), Some((cert.der().to_vec(), true)));

        accept(
            &state_dir,
            sign(request(&enrolling).expect("pending")).as_bytes(),
        )
        .expect("accept");
        let renewal = generate(&enrolling).expect("a renewal request");
        assert_eq!(
            bootstrap_proof_of(&renewal),
            None,
            "a renewal is no enrolment"
        );
        assert!(
            hivevm_pki::csr::requested_uri(
                &hivevm_pki::csr::der(&renewal).expect("one PEM block"),
                fleet_protocol::renewal::URI_PREFIX
            )
            .expect("a request")
            .is_some(),
            "it carries the renewal proof"
        );
    }

    /// The renewal window: a certificate two thirds through its life is asked for again, and the
    /// old one stays in force until the new one is verified.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_certificate_in_its_renewal_window_is_requested_again() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = config(dir.path());
        let _ = request(&config).expect("a request");

        let key = KeyPair::generate().expect("key");
        let mut params = CertificateParams::new(vec!["edge-01".to_string()]).expect("params");
        let now = time::OffsetDateTime::now_utc();
        params.not_before = now - time::Duration::days(80);
        params.not_after = now + time::Duration::days(10);
        let cert = params.self_signed(&key).expect("cert");
        std::fs::write(dir.path().join(ISSUED_CERT_FILE), cert.pem()).expect("write");

        assert!(
            request(&config).is_some(),
            "eight ninths through its life is past the renewal point"
        );
    }

    /// A renewed certificate replaces the end kept for the one before it, so the next reading
    /// carries the new end (CLT-client-measures §27).
    /// Verifies: CLT-client-measures
    #[test]
    fn an_accepted_certificate_replaces_the_kept_end() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = config(dir.path());
        let ends = CertificateEnds::new();
        let old = Validity {
            not_before: 0,
            not_after: 1000,
        };
        ends.keep(CertificateRole::Client, old);

        let signed = sign(request(&config).expect("a request"));
        accept_into(dir.path(), signed.as_bytes(), &ends).expect("accept");

        let new = validity(signed.as_bytes()).expect("a validity");
        assert_ne!(new, old);
        assert_eq!(ends.kept(CertificateRole::Client), Some(new));
        assert_eq!(ends.kept(CertificateRole::Gateway), None);
    }

    /// The log `run` writes, captured.
    fn logged(run: impl FnOnce()) -> String {
        #[derive(Clone, Default)]
        struct Captured(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
        impl std::io::Write for Captured {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().expect("lock").extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let captured = Captured::default();
        let writer = captured.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        tracing::subscriber::with_default(subscriber, run);
        let log = captured.0.lock().expect("lock").clone();
        String::from_utf8(log).expect("utf-8")
    }

    /// Less than a sixth of the validity left is warned about, naming the role, the end and the
    /// time left; more is not. The first end kept is checked at once, as the check at start
    /// (CLT-client-measures §28).
    /// Verifies: CLT-client-measures
    #[test]
    fn a_certificate_with_less_than_a_sixth_left_is_warned_about() {
        const DAY: i64 = 86_400;
        let now = 1_800_000_000;
        // 60 days of validity: a sixth is 10 days.
        let ending = Validity {
            not_before: now - 51 * DAY,
            not_after: now + 9 * DAY,
        };
        let ends = CertificateEnds::new();
        ends.keep(CertificateRole::Gateway, ending);
        let log = logged(|| warn_near_end(&ends, now));
        assert!(log.contains("WARN"), "{log}");
        assert!(log.contains("role=\"gateway\""), "{log}");
        assert!(log.contains("end=2027-01-24T08:00:00Z"), "{log}");
        assert!(log.contains("left=9d 0h 0m"), "{log}");

        let log = logged(|| warn_near_end(&ends, now + 10 * DAY));
        assert!(log.contains("left=ended 1d 0h 0m ago"), "{log}");

        let fresh = Validity {
            not_before: now - 49 * DAY,
            not_after: now + 11 * DAY,
        };
        ends.keep(CertificateRole::Gateway, fresh);
        let log = logged(|| warn_near_end(&ends, now));
        assert!(log.is_empty(), "more than a sixth left: {log}");

        // A certificate that has ended, kept for the first time: warned about as it is kept.
        let key = KeyPair::generate().expect("key");
        let mut params = CertificateParams::new(vec!["edge-01".to_string()]).expect("params");
        let today = time::OffsetDateTime::now_utc();
        params.not_before = today - time::Duration::days(60);
        params.not_after = today - time::Duration::days(1);
        let cert = params.self_signed(&key).expect("cert");
        let ends = CertificateEnds::new();
        let log = logged(|| keep_end(&ends, CertificateRole::Client, cert.pem().as_bytes()));
        assert!(
            log.contains("role=\"client\"") && log.contains("ago"),
            "{log}"
        );
        let log = logged(|| keep_end(&ends, CertificateRole::Client, cert.pem().as_bytes()));
        assert!(log.is_empty(), "checked once at start, then hourly: {log}");
    }
}
