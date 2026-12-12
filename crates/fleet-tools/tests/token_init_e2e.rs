//! What `opamp-fleetctl pki token-init` makes on a SoftHSM2 token is what the Server signs with: the
//! Server, configured from `token.toml.fragment`, opens the token, loads both CAs by their labels
//! and signs a host certificate that `client-ca.pem` verifies
//! (OPS-operator-program-fleetctl §8). The program is run as an operator runs
//! it; without `FLEET_TEST_PKCS11_MODULE` the test says so and skips.
#![cfg(unix)]

#[path = "../../fleet-server/tests/support/token.rs"]
mod token;

use std::process::Command;
use std::sync::Arc;

use fleet_server::trust::ca::{BootstrapCa, ClientCa, UseCase};

/// The sections of `token.toml.fragment`, read as the Server reads them.
#[derive(serde::Deserialize)]
struct Fragment {
    pkcs11: fleet_server::config::Pkcs11Config,
    client_ca: fleet_server::config::ClientCaConfig,
    enrolment: fleet_server::config::EnrolmentConfig,
    audit: fleet_server::config::AuditConfig,
}

/// Verifies: OPS-operator-program-fleetctl, SEC-admission-bootstrap-ca-optional
#[test]
fn the_server_signs_with_what_token_init_made() {
    let Some(test) = token::TestToken::named() else {
        return;
    };
    let dir = tempfile::tempdir().expect("tempdir");
    let out = dir.path().join("token");
    let made = Command::new(env!("CARGO_BIN_EXE_opamp-fleetctl"))
        .args(["pki", "token-init", "--pkcs11-module"])
        .arg(&test.config.module)
        .arg("--token-label")
        .arg(&test.config.token_label)
        .arg("--pin-file")
        .arg(&test.config.pin_file)
        .arg("--out")
        .arg(&out)
        .output()
        .expect("run opamp-fleetctl");
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let fragment: Fragment = toml::from_str(
        &std::fs::read_to_string(out.join("token.toml.fragment")).expect("fragment"),
    )
    .expect("the fragment reads as server.toml's sections");
    assert!(fragment.client_ca.key_file.is_none());
    let audit_label = fragment.audit.key_label.clone().expect("an audit key");

    let token = fleet_server::trust::pkcs11::Token::open(&fragment.pkcs11).expect("open the token");
    token
        .key("[audit] key_label", &audit_label)
        .expect("the audit key");
    let recorded = Arc::new(token::Recorded::default());
    token.set_audit(recorded.clone());
    let ca =
        ClientCa::from_config_on(&fragment.client_ca, Some(&token), true).expect("the client CA");
    assert!(
        BootstrapCa::from_config_on(&fragment.enrolment, Some(&fragment.client_ca), Some(&token))
            .expect("the bootstrap CA")
            .is_some(),
        "the Server issues bootstrap certificates with the token's key"
    );
    let csr = rcgen::CertificateParams::new(Vec::<String>::new())
        .expect("params")
        .serialize_request(&rcgen::KeyPair::generate().expect("key"))
        .expect("csr")
        .pem()
        .expect("pem");
    let signed = ca
        .sign(
            &csr,
            "host-1",
            &fleet_server::trust::revocation::SubjectValues::default(),
            UseCase::MemberCsr,
        )
        .expect("signed through the token");
    let der = |pem: &str| {
        hivevm_tls::certificates(pem.as_bytes()).expect("pem")[0]
            .as_ref()
            .to_vec()
    };
    let ca_pem = std::fs::read_to_string(out.join("client-ca.pem")).expect("client CA");
    let (leaf, issuer) = (der(&signed.pem), der(&ca_pem));
    use x509_parser::prelude::{FromDer, X509Certificate};
    let (_, leaf) = X509Certificate::from_der(&leaf).expect("leaf");
    let (_, issuer) = X509Certificate::from_der(&issuer).expect("issuer");
    assert!(leaf.verify_signature(Some(issuer.public_key())).is_ok());
    assert_eq!(recorded.events("pkcs11.signed").len(), 1);
}

/// With `--ml-dsa`, `pki init --ca-keys-on-token` and then `pki token-init` leave the classical
/// client CA's key on the token and the ML-DSA client CA as files beside `client-cas.pem`, and a
/// Server configured from both fragments starts on them (SEC-agent-plane-ml-dsa-chains §16).
/// Verifies: SEC-agent-plane-ml-dsa-chains
#[test]
fn a_server_starts_on_both_fragments_of_the_ml_dsa_set_with_the_token() {
    let Some(test) = token::TestToken::named() else {
        return;
    };
    let dir = tempfile::tempdir().expect("tempdir");
    let (server_dir, offline_dir) = (dir.path().join("server"), dir.path().join("offline"));
    let run = |args: &[&std::ffi::OsStr]| {
        let made = Command::new(env!("CARGO_BIN_EXE_opamp-fleetctl"))
            .args(args)
            .output()
            .expect("run opamp-fleetctl");
        assert!(
            made.status.success(),
            "{}",
            String::from_utf8_lossy(&made.stderr)
        );
    };
    let os = |arg: &'static str| -> &std::ffi::OsStr { arg.as_ref() };
    run(&[
        os("pki"),
        os("init"),
        os("--ml-dsa"),
        os("--ca-keys-on-token"),
        os("--name"),
        os("localhost"),
        os("--server-dir"),
        server_dir.as_os_str(),
        os("--offline-dir"),
        offline_dir.as_os_str(),
    ]);
    run(&[
        os("pki"),
        os("token-init"),
        os("--ml-dsa"),
        os("--pkcs11-module"),
        test.config.module.as_os_str(),
        os("--token-label"),
        test.config.token_label.as_ref(),
        os("--pin-file"),
        test.config.pin_file.as_os_str(),
        os("--out"),
        server_dir.as_os_str(),
    ]);
    for name in [
        "client-ca-ml-dsa.pem",
        "client-ca-ml-dsa-key.pem",
        "client-cas.pem",
    ] {
        assert!(server_dir.join(name).exists(), "{name}");
    }
    assert!(
        !server_dir.join("client-ca-key.pem").exists(),
        "the classical key is on the token"
    );
    {
        use std::os::unix::fs::PermissionsExt as _;
        let key = server_dir.join("client-ca-ml-dsa-key.pem");
        let mode = std::fs::metadata(&key).expect("meta").permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{}", key.display());
    }
    let mut merged = String::from("data_dir = ");
    merged
        .push_str(&toml::Value::String(dir.path().join("data").display().to_string()).to_string());
    merged.push('\n');
    for fragment in ["server.toml.fragment", "token.toml.fragment"] {
        merged.push_str(&std::fs::read_to_string(server_dir.join(fragment)).expect("fragment"));
        merged.push('\n');
    }
    let file = dir.path().join("server.toml");
    std::fs::write(&file, merged).expect("write");
    let config = fleet_server::config::ServerConfig::load(&file).expect("the Server takes it");
    let token = fleet_server::trust::pkcs11::Token::open(config.pkcs11.as_ref().expect("[pkcs11]"))
        .expect("open the token");
    let tls = config.tls.as_ref().expect("[tls]");
    ClientCa::for_server(
        config.client_ca.as_ref().expect("[client_ca]"),
        tls,
        Some(&token),
        true,
    )
    .expect("the Server signs with both client CAs");
    fleet_server::listeners::tls::server_tls(tls, None, config.enrolment.as_ref(), true)
        .expect("the Server serves both chains");
}
