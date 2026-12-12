//! When the Server's certificates end (OPS-operator-program-fleetctl).
//!
//! `server pki status` says when each certificate the Server host depends on ends, and the running
//! Server reads the same ends and warns before one of them does. The Server makes no certificate
//! authority, no server certificate and no bootstrap certificate: those are made by the operator
//! tool's `pki` commands, on the operator's machine (OPS-operator-program-fleetctl). When a certificate counts as ending,
//! and how its end is read and said, is [`fleet_core::ending`], so both programs judge alike.

use std::path::{Path, PathBuf};

use fleet_core::ending::Standing;
use time::OffsetDateTime;

use crate::config::ServerConfig;

pub use fleet_core::ending::read::Ending;

/// Reads the end of the first certificate of a PEM file.
///
/// # Errors
/// Returns the message to print when the file cannot be read or holds no certificate.
pub fn read_ending(file: &Path) -> Result<Ending, String> {
    let pem = std::fs::read(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let der = fleet_tls::first_certificate(&pem)
        .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    Ending::read(file, der.as_ref())
}

/// Reads the end of every certificate of a PEM file: each CA of a bundle such as
/// `client_ca_file`, which holds the classical and the ML-DSA client CA
/// (SEC-agent-plane-ml-dsa-chains §4, OPS-operator-program-fleetctl §21).
///
/// # Errors
/// Returns the message to print when the file cannot be read or holds no certificate.
pub fn read_endings(file: &Path) -> Result<Vec<Ending>, String> {
    let pem = std::fs::read(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    fleet_tls::certificates(&pem)
        .map_err(|e| format!("cannot read {}: {e}", file.display()))?
        .iter()
        .map(|der| Ending::read(file, der.as_ref()))
        .collect()
}

/// The certificates a running Server depends on (OPS-operator-program-fleetctl §21): its own on each plane
/// (SEC-tls13-bounded-input-capped-waits), the client CA as both `[tls]` and `[client_ca]` name it, and the bootstrap CA,
/// each ML-DSA file beside its classical twin (SEC-agent-plane-ml-dsa-chains §6). Each file once.
#[must_use]
pub fn depended_on(config: &ServerConfig) -> Vec<PathBuf> {
    let mut files = Vec::new();
    if let Some(tls) = &config.tls {
        files.push(tls.cert_file.clone());
        files.extend(tls.cert_file_ml_dsa.clone());
        files.extend(tls.client_ca_file.clone());
    }
    if let Some(operator) = &config.rest.tls {
        files.push(operator.cert_file.clone());
    }
    if let Some(ca) = &config.client_ca {
        files.push(ca.cert_file.clone());
        files.extend(ca.cert_file_ml_dsa.clone());
    }
    if let Some(enrolment) = &config.enrolment {
        files.extend(enrolment.bootstrap_ca_file.clone());
    }
    let mut seen = std::collections::HashSet::new();
    files.retain(|file| seen.insert(file.clone()));
    files
}

/// The CA bundles among [`depended_on`]: `[tls] client_ca_file`, which holds every client CA, and
/// `[enrolment] bootstrap_ca_file`. Each CA of a bundle is read and judged; of every other file,
/// a certificate chain, the first certificate alone, as before (SEC-agent-plane-ml-dsa-chains §4).
fn bundles(config: &ServerConfig) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = Vec::new();
    if let Some(tls) = &config.tls {
        files.extend(tls.client_ca_file.clone());
    }
    if let Some(enrolment) = &config.enrolment {
        files.extend(enrolment.bootstrap_ca_file.clone());
    }
    files
}

/// The ends of `file`: every CA of it when it is one of `bundles`, else its first certificate.
fn endings_of(file: &Path, bundles: &[PathBuf]) -> Result<Vec<Ending>, String> {
    if bundles.iter().any(|bundle| bundle == file) {
        read_endings(file)
    } else {
        read_ending(file).map(|ending| vec![ending])
    }
}

/// `server pki status` (OPS-operator-program-fleetctl §22): every certificate the configuration depends on, with
/// its end.
///
/// # Errors
/// Returns the message to print when a named file cannot be read.
pub fn status(config: &ServerConfig) -> Result<Vec<Ending>, String> {
    let bundles = bundles(config);
    let mut endings = Vec::new();
    for file in depended_on(config) {
        endings.extend(endings_of(&file, &bundles)?);
    }
    Ok(endings)
}

/// The certificates a running Server depends on as it read them at startup, which is what it
/// serves and trusts until it restarts, and which of their files are bundles.
pub struct Watched {
    endings: Vec<Ending>,
    bundles: Vec<PathBuf>,
}

/// What the Server reads at startup of the files `config` depends on: every CA of each bundle,
/// the first certificate of every other file. A file that cannot be read is said once, here.
#[must_use]
pub fn loaded_of(config: &ServerConfig) -> Watched {
    watched(&depended_on(config), bundles(config))
}

/// The ends of `files`, every CA of those among `bundles` and the first certificate of the rest.
fn watched(files: &[PathBuf], bundles: Vec<PathBuf>) -> Watched {
    let endings = files
        .iter()
        .flat_map(|file| match endings_of(file, &bundles) {
            Ok(endings) => endings,
            Err(e) => {
                tracing::warn!("cannot read when a certificate ends: {e}");
                Vec::new()
            }
        })
        .collect();
    Watched { endings, bundles }
}

/// The audit key `[audit] key_label` names on the `[pkcs11]` token, as `server pki status` prints
/// it: its label, its public half as PEM, and the SHA-256 of that half the checkpoints carry in
/// `key`
/// (SEC-append-only-audit-record §12). `None`
/// without an audit key.
///
/// # Errors
/// Returns an error when the token cannot be opened or holds no such key.
pub fn audit_key(config: &ServerConfig) -> Result<Option<(String, String, String)>, String> {
    let (Some(pkcs11), Some(label)) = (&config.pkcs11, &config.audit.key_label) else {
        return Ok(None);
    };
    let token = crate::trust::pkcs11::Token::open(pkcs11)?;
    let key = token.key("[audit] key_label", label)?;
    let spki = crate::trust::signing::CheckpointSigner::public_key_der(&key);
    Ok(Some((
        label.clone(),
        crate::trust::signing::public_pem(&spki),
        crate::trust::signing::key_sha256(&spki),
    )))
}

/// The exit code of `server pki status`: `0` when nothing is ending, `1` when something is, `2`
/// when something has ended.
#[must_use]
pub fn exit_code(endings: &[Ending], now: OffsetDateTime) -> i32 {
    fleet_core::ending::exit_code(endings.iter().map(|ending| ending.standing(now)))
}

/// The running Server's look at what it depends on (OPS-operator-program-fleetctl §21): a certificate that is
/// ending is a warning and `pki.expiring`, one that has ended an error and `pki.expired`.
/// Nothing stops: the hosts decide for themselves.
///
/// It judges the certificates as [`loaded_of`] read them, since those are what the Server serves
/// until it restarts. A file that now holds another certificate is said too, as one a restart
/// would take, and answered, so a replaced file neither silences the warning for the certificate
/// still served nor goes unnoticed. It reads each file as [`loaded_of`] did: every CA of a
/// bundle, the first certificate of a chain.
pub fn warn_endings(
    loaded: &Watched,
    audit: Option<&dyn crate::domain::audit::Audit>,
    now: OffsetDateTime,
) -> Vec<PathBuf> {
    let mut replaced = Vec::new();
    for ending in &loaded.endings {
        match endings_of(&ending.file, &loaded.bundles) {
            Ok(on_disk)
                if !on_disk.iter().any(|on_disk| {
                    on_disk.serial == ending.serial && on_disk.not_after == ending.not_after
                }) =>
            {
                tracing::warn!(
                    file = %ending.file.display(),
                    serving_until = %ending.not_after.date(),
                    file_until = ?on_disk.first().map(|on_disk| on_disk.not_after.date()),
                    "the file holds another certificate than the Server serves; restart the Server to serve it"
                );
                if !replaced.contains(&ending.file) {
                    replaced.push(ending.file.clone());
                }
            }
            Ok(_) => {}
            // Said every day, as before: the next start reads this file and would fail on it.
            Err(e) => tracing::warn!("cannot read when a certificate ends: {e}"),
        }
        let (event, outcome) = match ending.standing(now) {
            Standing::Fine => continue,
            Standing::Ending => {
                tracing::warn!(
                    file = %ending.file.display(),
                    subject = %ending.subject,
                    not_after = %ending.not_after.date(),
                    days_left = ending.days_left(now),
                    "a certificate the Server depends on ends soon; renew it"
                );
                ("pki.expiring", "expiring")
            }
            Standing::Ended => {
                tracing::error!(
                    file = %ending.file.display(),
                    subject = %ending.subject,
                    not_after = %ending.not_after.date(),
                    "a certificate the Server depends on has ended; renew it"
                );
                ("pki.expired", "expired")
            }
        };
        if let Some(audit) = audit {
            let not_after_ms = u64::try_from(ending.not_after.unix_timestamp())
                .unwrap_or(0)
                .saturating_mul(1000);
            let _ = audit.record(
                crate::domain::audit::Entry::new(event, outcome)
                    .with("file", ending.file.display().to_string())
                    .with("subject", ending.subject.clone())
                    .with("serial", ending.serial.clone())
                    .with("not_after_ms", not_after_ms),
            );
        }
    }
    replaced
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, KeyPair};
    use time::Duration;

    /// A self-signed CA that lived `lived` days and has `left` days left, written to `file`.
    fn aged_ca(file: &Path, lived: i64, left: i64) {
        let key = KeyPair::generate().expect("key");
        let mut params = CertificateParams::default();
        params
            .distinguished_name
            .push(DnType::CommonName, "aged CA");
        params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        let now = OffsetDateTime::now_utc();
        params.not_before = now - Duration::days(lived);
        params.not_after = now + Duration::days(left);
        std::fs::write(file, params.self_signed(&key).expect("ca").pem()).expect("write");
    }

    #[derive(Default)]
    struct Recorded(std::sync::Arc<std::sync::Mutex<Vec<crate::domain::audit::Entry>>>);

    impl crate::domain::audit::Audit for Recorded {
        fn record(
            &self,
            entry: crate::domain::audit::Entry,
        ) -> Result<(), crate::domain::audit::Unavailable> {
            self.0.lock().expect("lock").push(entry);
            Ok(())
        }

        fn reserve(
            &self,
        ) -> Result<crate::domain::audit::Permit, crate::domain::audit::Unavailable> {
            let entries = self.0.clone();
            Ok(crate::domain::audit::Permit::new(move |entry| {
                entries.lock().expect("lock").push(entry);
            }))
        }
    }

    // Verifies: OPS-operator-program-fleetctl
    #[test]
    fn the_server_records_what_is_ending_and_what_has_ended() {
        let root = tempfile::tempdir().expect("tempdir");
        let fine = root.path().join("fine.pem");
        let ending = root.path().join("ending.pem");
        let ended = root.path().join("ended.pem");
        aged_ca(&fine, 10, 3000);
        aged_ca(&ending, 3600, 10);
        aged_ca(&ended, 3650, -1);
        let audit = Recorded::default();
        let replaced = warn_endings(
            &watched(&[fine, ending.clone(), ended.clone()], Vec::new()),
            Some(&audit),
            OffsetDateTime::now_utc(),
        );
        assert!(replaced.is_empty(), "an unchanged file is no replacement");
        let recorded = audit.0.lock().expect("lock");
        let seen: Vec<(String, String)> = recorded
            .iter()
            .map(|entry| (entry.event.clone(), entry.outcome.clone()))
            .collect();
        assert_eq!(
            seen,
            [
                ("pki.expiring".to_string(), "expiring".to_string()),
                ("pki.expired".to_string(), "expired".to_string())
            ]
        );
        assert_eq!(
            recorded[0].fields.get("file"),
            Some(&crate::domain::audit::Field::Text(
                ending.display().to_string()
            ))
        );
    }

    /// The running Server judges the certificate it serves, read at startup, not whatever the
    /// file holds a day later: a file replaced without a restart neither silences the warning
    /// for the certificate still served nor goes unsaid (OPS-operator-program-fleetctl §21).
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn a_file_replaced_without_a_restart_neither_silences_the_warning_nor_goes_unsaid() {
        let root = tempfile::tempdir().expect("tempdir");
        let served = root.path().join("server.pem");
        aged_ca(&served, 3600, 10);
        let loaded = watched(std::slice::from_ref(&served), Vec::new());
        aged_ca(&served, 1, 3000);
        let audit = Recorded::default();
        let replaced = warn_endings(&loaded, Some(&audit), OffsetDateTime::now_utc());
        let recorded = audit.0.lock().expect("lock");
        assert_eq!(
            recorded
                .iter()
                .map(|entry| entry.event.as_str())
                .collect::<Vec<_>>(),
            ["pki.expiring"],
            "the certificate still served is ending, whatever the file holds now"
        );
        assert_eq!(
            replaced,
            [served],
            "the replaced file is named for a restart"
        );
    }

    /// The Operator plane's own certificate is one the Server depends on, and a file both
    /// sections name is watched once (SEC-tls13-bounded-input-capped-waits §13).
    /// Verifies: SEC-tls13-bounded-input-capped-waits
    #[test]
    fn the_operator_planes_certificate_is_watched_once() {
        let config: ServerConfig = toml::from_str(
            "[tls]\ncert_file = \"server.pem\"\nkey_file = \"server-key.pem\"\n\
             [rest.tls]\ncert_file = \"ui.pem\"\nkey_file = \"ui-key.pem\"\n",
        )
        .expect("parse");
        assert_eq!(
            depended_on(&config),
            [PathBuf::from("server.pem"), PathBuf::from("ui.pem")]
        );
        let config: ServerConfig = toml::from_str(
            "[tls]\ncert_file = \"server.pem\"\nkey_file = \"server-key.pem\"\n\
             [rest.tls]\ncert_file = \"server.pem\"\nkey_file = \"server-key.pem\"\n",
        )
        .expect("parse");
        assert_eq!(depended_on(&config), [PathBuf::from("server.pem")]);
    }

    // Verifies: OPS-operator-program-fleetctl
    #[test]
    fn status_exits_by_the_worst_end() {
        let now = OffsetDateTime::now_utc();
        let ending = |lived: i64, left: i64| Ending {
            file: PathBuf::from("x.pem"),
            subject: String::new(),
            serial: String::new(),
            not_before: now - Duration::days(lived),
            not_after: now + Duration::days(left),
        };
        assert_eq!(exit_code(&[ending(0, 400)], now), 0);
        assert_eq!(exit_code(&[ending(0, 400), ending(380, 20)], now), 1);
        assert_eq!(exit_code(&[ending(380, 20), ending(30, -1)], now), 2);
        assert_eq!(exit_code(&[], now), 0);
    }

    /// `server pki status` and the running Server read the end of every CA of a bundle, such as
    /// a `client_ca_file` with the classical and the ML-DSA client CA, and the ML-DSA files
    /// beside their classical twins; of a certificate chain, the first certificate alone.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn every_ca_of_a_bundle_and_every_ml_dsa_file_is_read() {
        let root = tempfile::tempdir().expect("tempdir");
        let at = |name: &str| root.path().join(name);
        aged_ca(&at("classical.pem"), 10, 3000);
        aged_ca(&at("ml-dsa.pem"), 3600, 10);
        let bundle = format!(
            "{}{}",
            std::fs::read_to_string(at("classical.pem")).expect("read"),
            std::fs::read_to_string(at("ml-dsa.pem")).expect("read")
        );
        std::fs::write(at("client-cas.pem"), bundle).expect("write");
        for file in ["server.pem", "server-ml-dsa.pem", "ca.pem", "ca-ml-dsa.pem"] {
            aged_ca(&at(file), 10, 3000);
        }
        // A chain's certificates after its first are not judged, as before: this one has ended.
        aged_ca(&at("intermediate.pem"), 3650, -1);
        let chain = format!(
            "{}{}",
            std::fs::read_to_string(at("server.pem")).expect("read"),
            std::fs::read_to_string(at("intermediate.pem")).expect("read")
        );
        std::fs::write(at("server.pem"), chain).expect("write");
        let config: ServerConfig = toml::from_str(&format!(
            "[tls]\ncert_file = {:?}\nkey_file = \"k.pem\"\nclient_ca_file = {:?}\n\
             cert_file_ml_dsa = {:?}\nkey_file_ml_dsa = \"mk.pem\"\n\
             [client_ca]\ncert_file = {:?}\nkey_file = \"ck.pem\"\ncert_file_ml_dsa = {:?}\n\
             key_file_ml_dsa = \"cmk.pem\"\n",
            at("server.pem"),
            at("client-cas.pem"),
            at("server-ml-dsa.pem"),
            at("ca.pem"),
            at("ca-ml-dsa.pem"),
        ))
        .expect("parse");
        let endings = status(&config).expect("status");
        let of = |name: &str| endings.iter().filter(|e| e.file == at(name)).count();
        assert_eq!(of("client-cas.pem"), 2, "both CAs of the bundle");
        assert_eq!(of("server.pem"), 1, "a chain's first certificate alone");
        assert_eq!(of("server-ml-dsa.pem"), 1);
        assert_eq!(of("ca-ml-dsa.pem"), 1);
        let now = OffsetDateTime::now_utc();
        assert_eq!(
            exit_code(&endings, now),
            1,
            "the second CA of the bundle is ending"
        );
        let audit = Recorded::default();
        let replaced = warn_endings(&loaded_of(&config), Some(&audit), now);
        assert!(replaced.is_empty(), "{replaced:?}");
        assert_eq!(
            audit.0.lock().expect("lock").len(),
            1,
            "the ending CA is recorded"
        );
    }

    /// The daily look reads a `cert_file` chain as startup did, for its first certificate: a
    /// replaced chain whose later certificate does not read is still named for a restart.
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn the_daily_look_reads_a_chain_for_its_first_certificate() {
        let root = tempfile::tempdir().expect("tempdir");
        let served = root.path().join("server.pem");
        aged_ca(&served, 10, 3000);
        let config: ServerConfig = toml::from_str(&format!(
            "[tls]\ncert_file = {served:?}\nkey_file = \"k.pem\"\nclient_ca_file = {:?}\n",
            root.path().join("client-ca.pem")
        ))
        .expect("parse");
        aged_ca(&root.path().join("client-ca.pem"), 10, 3000);
        let loaded = loaded_of(&config);
        aged_ca(&served, 1, 3000);
        let unreadable = "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n";
        let chain = std::fs::read_to_string(&served).expect("read") + unreadable;
        std::fs::write(&served, chain).expect("write");
        let replaced = warn_endings(&loaded, None, OffsetDateTime::now_utc());
        assert_eq!(replaced, [served]);
    }
}
