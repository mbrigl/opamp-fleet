//! `opamp-fleetctl` — the operator tool (OPS-operator-program-fleetctl): what an operator makes before a fleet does
//! anything useful, on the operator's own machine. `package` fetches, packs, hashes and signs
//! package artifacts and makes the signing key; `pki` makes the fleet's certificates and says when
//! they end. Neither the Server nor a Client depends on it, and a managed host never runs it.
//!
//! Status goes to stderr and results to stdout, so a hash, a key or a signature composes into a
//! shell variable while the commentary stays on the terminal.

#![forbid(unsafe_code)]

mod error;
mod fetch;
mod gpgv;
mod package;
mod pki;
mod signing;
mod token;

use std::process::ExitCode;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "opamp-fleetctl",
    about = "The OpAMP Fleet operator tool: package artifacts and the fleet's certificates",
    // The git-derived version baked in at build time (OPS-cargo-decides-product-version) — never clap's default, which
    // would report the static crate version.
    version = fleet_core::version::current()
)]
struct Cli {
    #[command(subcommand)]
    tree: Tree,
}

/// The two command trees, and nothing else (PKG-versions-high-water-mark-floor §22).
#[derive(Subcommand)]
enum Tree {
    /// Fetch, pack, hash and sign package artifacts, and make the package signing key.
    #[command(subcommand)]
    Package(package::Command),
    /// Make the fleet's certificate authorities, server and bootstrap certificates, and say when
    /// they end.
    #[command(subcommand)]
    Pki(pki::Command),
}

fn main() -> ExitCode {
    // reqwest is built with `rustls-no-provider`, which refuses to construct a TLS client until a
    // process-wide provider exists (SEC-tls13-bounded-input-capped-waits).
    hivevm_tls::install_ring_provider();
    // Whether this build carries ML-DSA-65: without it every ML-DSA option is refused
    // (PKG-signatures-hybrid-ml-dsa §14, DEV-post-quantum-in-tls-pki §5).
    let ml_dsa_65 = hivevm_pki::ml_dsa::available();
    let result = match Cli::parse().tree {
        Tree::Package(command) => package::run(command, ml_dsa_65).map(|()| 0),
        Tree::Pki(command) => pki::run(command, ml_dsa_65),
    };
    match result {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory as _;

    fn subcommands(command: &clap::Command) -> Vec<String> {
        command
            .get_subcommands()
            .map(|sub| sub.get_name().to_string())
            .collect()
    }

    // Verifies: OPS-operator-program-fleetctl, PKG-versions-high-water-mark-floor
    #[test]
    fn the_program_has_two_trees_holding_the_operator_commands() {
        let cli = Cli::command();
        assert_eq!(cli.get_name(), "opamp-fleetctl");
        assert_eq!(subcommands(&cli), ["package", "pki"]);
        let tree = |name| cli.find_subcommand(name).expect(name);
        assert_eq!(
            subcommands(tree("package")),
            [
                "fetch",
                "keygen",
                "sign",
                "floor",
                "public-key",
                "pack",
                "sha256"
            ]
        );
        assert_eq!(
            subcommands(tree("pki")),
            [
                "init",
                "token-init",
                "server-cert",
                "add-ml-dsa",
                "bootstrap-ca",
                "status",
                "p12-extract"
            ]
        );
        assert!(
            Cli::try_parse_from(["opamp-fleetctl", "pki", "bootstrap-cert", "--out", "b"]).is_err(),
            "the Server issues bootstrap certificates (SEC-bootstrap-certificates-and-enrolment)"
        );
    }

    /// `pki init --ml-dsa` asks for the ML-DSA-65 key pair, and a fleet needs none
    /// (PKG-signatures-hybrid-ml-dsa §5).
    /// Verifies: PKG-signatures-hybrid-ml-dsa
    #[test]
    fn pki_init_takes_ml_dsa() {
        let init = |extra: &[&str]| {
            let mut all = vec![
                "opamp-fleetctl",
                "pki",
                "init",
                "--server-dir",
                "s",
                "--offline-dir",
                "o",
                "--name",
                "fleet.example.com",
            ];
            all.extend_from_slice(extra);
            match Cli::try_parse_from(all).expect("parse").tree {
                Tree::Pki(pki::Command::Init { ml_dsa, .. }) => ml_dsa,
                _ => panic!("init"),
            }
        };
        assert!(!init(&[]));
        assert!(init(&["--ml-dsa"]));
    }

    // Verifies: OPS-operator-program-fleetctl
    #[test]
    fn the_version_flag_reports_the_baked_version() {
        let err = Cli::try_parse_from(["opamp-fleetctl", "--version"])
            .err()
            .expect("--version ends parsing");
        assert_eq!(err.kind(), clap::error::ErrorKind::DisplayVersion);
        assert!(err.to_string().contains(fleet_core::version::current()));
    }

    /// `keygen --ml-dsa` writes the seed to its own default file, and both forms of `sign` take
    /// `--ml-dsa-key` (PKG-signatures-hybrid-ml-dsa §4 and §13).
    /// Verifies: PKG-signatures-hybrid-ml-dsa
    #[test]
    fn keygen_takes_ml_dsa_and_the_artifact_form_of_sign_takes_its_key() {
        let keygen = |args: &[&str]| {
            let mut all = vec!["opamp-fleetctl", "package", "keygen"];
            all.extend_from_slice(args);
            match Cli::try_parse_from(all).expect("parse").tree {
                Tree::Package(package::Command::Keygen { out, ml_dsa }) => (out, ml_dsa),
                _ => panic!("keygen"),
            }
        };
        assert_eq!(
            keygen(&[]),
            (std::path::PathBuf::from("package-signing-key.pk8"), false)
        );
        assert_eq!(
            keygen(&["--ml-dsa"]),
            (
                std::path::PathBuf::from("package-signing-key-ml-dsa.seed"),
                true
            )
        );
        assert_eq!(
            keygen(&["--ml-dsa", "--out", "k.seed"]),
            (std::path::PathBuf::from("k.seed"), true)
        );
        let sign = |args: &[&str]| {
            let mut all = vec!["opamp-fleetctl", "package", "sign", "--key", "k.pk8"];
            all.extend_from_slice(args);
            Cli::try_parse_from(all)
        };
        assert!(sign(&[
            "--agent-type",
            "a",
            "--version",
            "1",
            "art",
            "--ml-dsa-key",
            "k.seed"
        ])
        .is_ok());
        assert!(sign(&["--signing-info", "s.json", "--ml-dsa-key", "k.seed"]).is_ok());
    }

    /// Where the build carries no ML-DSA-65, passed as absent, every ML-DSA option still parses
    /// and is then refused naming the option and the feature, before anything is read or written
    /// (PKG-signatures-hybrid-ml-dsa §14).
    /// Verifies: PKG-signatures-hybrid-ml-dsa, DEV-post-quantum-in-tls-pki
    #[test]
    fn without_ml_dsa_65_every_ml_dsa_option_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        // A temporary directory's path holds no blank, so a line splits into the arguments.
        let d = dir.path().display();
        for (line, option) in [
            (format!("package keygen --ml-dsa --out {d}/k.seed"), "keygen --ml-dsa"),
            (
                format!(
                    "package sign --key {d}/k.pk8 --agent-type a --version 1.0.0 {d}/artifact \
                     --ml-dsa-key {d}/k.seed"
                ),
                "sign --ml-dsa-key",
            ),
            (
                format!("package sign --key {d}/k.pk8 --signing-info {d}/s.json --ml-dsa-key {d}/k.seed"),
                "sign --ml-dsa-key",
            ),
            (
                format!(
                    "package floor --key {d}/k.pk8 --agent-type a --version 1.0.0 \
                     --ml-dsa-key {d}/k.seed"
                ),
                "floor --ml-dsa-key",
            ),
            (
                format!(
                    "pki init --server-dir {d}/s --offline-dir {d}/o --name fleet.example.com \
                     --ml-dsa"
                ),
                "pki init --ml-dsa",
            ),
        ] {
            let args = std::iter::once("opamp-fleetctl").chain(line.split_whitespace());
            let parsed = Cli::try_parse_from(args).unwrap_or_else(|e| panic!("{line}: {e}"));
            let error = match parsed.tree {
                Tree::Package(command) => package::run(command, false).expect_err(option),
                Tree::Pki(command) => pki::run(command, false).expect_err(option),
            };
            // Today's text, verbatim (DEV-post-quantum-in-tls-pki §5).
            assert_eq!(
                error,
                format!(
                    "{option}: this opamp-fleetctl is built without the post-quantum feature and \
                     makes no ML-DSA-65 key or signature — use a release build, or build with \
                     --features post-quantum"
                ),
                "{line}"
            );
            assert_eq!(
                std::fs::read_dir(dir.path()).expect("read_dir").count(),
                0,
                "{line} wrote nothing"
            );
        }
    }

    /// `sign` has two forms and no mixture of them: the artifact form names the type, the version
    /// and the file; the signing-file form names the file alone, since the type and version are in
    /// it. A mixture would leave a reader guessing which statement got signed.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn sign_takes_an_artifact_or_a_signing_file_and_never_both() {
        let parse = |args: &[&str]| {
            let mut all = vec!["opamp-fleetctl", "package", "sign", "--key", "k.pk8"];
            all.extend_from_slice(args);
            Cli::try_parse_from(all)
        };
        assert!(parse(&["--agent-type", "a", "--version", "1", "art"]).is_ok());
        assert!(parse(&["--signing-info", "s.json"]).is_ok());
        assert!(parse(&["--signing-info", "s.json", "--out", "o.json"]).is_ok());
        assert!(parse(&["--signing-info", "s.json", "--version", "1"]).is_err());
        assert!(parse(&["--signing-info", "s.json", "art"]).is_err());
        assert!(parse(&["--agent-type", "a", "--version", "1", "art", "--out", "o"]).is_err());
        assert!(parse(&[]).is_err());
    }
}
