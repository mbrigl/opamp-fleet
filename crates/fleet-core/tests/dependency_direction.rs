//! Structural: reads the sources and the manifests of the workspace's library crates.
//!
//! The dependency direction of DEV-ports-and-adapters: a module of the core depends on no adapter
//! and on no technology. Every source file of the workspace's library crates has a role in `ROLES`;
//! the core files are read and every path they name is held to the rule. A new module fails until
//! it is given a role, so where it belongs is decided when it is written, and a role whose module
//! is gone fails until it is removed, so the table never names a module the tree lacks. A module
//! with a role that `docs/ARCHITECTURE.md` names nowhere fails too, unless `OVERVIEW_EXEMPT` holds
//! it with its reason.
//!
//! The test reads source text, not the compiled crate, so every `cfg` branch is checked whatever
//! the host — the Windows and macOS paths included. Code under `#[cfg(test)]` is not checked.
//!
//! The crate edges of DEV-client-server-own-repositories §8, DEV-client-server-own-repositories §9:
//! a crate below the
//! ends names in its manifest only the workspace crates `CRATE_EDGES` gives it, no crate re-exports
//! an item of a neutral crate, and the shipped code of a neutral crate names no URI, no name and no
//! workspace crate of this project.
//!
//! The `post-quantum` feature of SEC-post-quantum-hybrid: no product names it in code, only
//! the programs declare it, as a forwarding to `hivevm-pki` and `hivevm-tls`, no product takes the
//! crates behind it as a normal or build dependency or requires it of a test target, and production
//! code passes each capability check the run-time answer of `hivevm-pki` or `hivevm-tls`.
//!
//! The driver of DEV-tests-nextest-sensor-chromium §12: chromiumoxide is a dev-dependency of
//! `fleet-server` alone, without its default features and without `fetcher`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use quote::ToTokens;

// The Server's reader of shipped code, which cuts what only the tests build.
#[path = "../../fleet-server/tests/source/mod.rs"]
mod source;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    /// Domain or port: holds the rule.
    Core,
    /// Binds a port to a technology.
    Adapter,
    /// Composition root: wires adapters to the core and may depend on everything.
    Root,
    /// A Supervisor Plugin: names the Plugin port and nothing of the host
    /// (CLT-plugins-act-through-the-core §1); [`a_plugin_names_only_the_port`] holds it.
    Plugin,
}
use Role::*;

/// Every module of the checked crates, by crate directory and module path. A module path is the
/// file's path under `src` without `.rs`, `mod.rs`, or `lib.rs`; `""` is the crate root.
const ROLES: &[(&str, &[(&str, Role)])] = &[
    (
        "hivevm-opamp",
        &[
            ("", Root),
            // Inline in lib.rs: the generated protobuf types.
            ("proto", Core),
            ("attributes", Core),
            ("endpoint", Core),
            ("frame", Core),
            ("uid", Core),
            // The client's protocol and the traits a driver calls, with no I/O
            // (DEV-communication-libraries-count-senders §6).
            ("client", Core),
            ("client::protocol", Core),
            ("server", Core),
            // The server side of an Agent's protocol state, with no I/O.
            ("server::protocol", Core),
        ],
    ),
    (
        "hivevm-opamp-connect",
        &[
            ("", Root),
            // The drivers of the protocol, on `tokio`, `reqwest`, `tokio-tungstenite`, `axum` and
            // `hivevm-transport` (DEV-communication-libraries-count-senders §12).
            ("client", Adapter),
            ("client::connection", Adapter),
            ("client::http", Adapter),
            ("client::ws", Adapter),
            ("server", Adapter),
        ],
    ),
    (
        "hivevm-pki",
        &[
            // The rule of a certificate's name and serial, with `sha2` and `hex` alone.
            ("", Core),
            // The strict decode of a request and the URIs it asks for, with `x509-parser`.
            ("csr", Adapter),
            // When a certificate counts as ending, and its end read with `x509-parser` and `time`,
            // behind `ending` (OPS-operator-program-fleetctl §21).
            ("ending", Adapter),
            // The crate's error, which carries the errors of `x509-parser`, `rcgen` and `hex`
            // (DEV-client-server-own-repositories §11).
            ("error", Adapter),
            // What every issued certificate gets, with `ring`, `rcgen` and `time`, behind `issue`.
            ("issue", Adapter),
            // A host or CA key of either kind, with `rcgen` and, with `post-quantum`, `ml-dsa`.
            ("key", Adapter),
            // Whether the build carries ML-DSA-65, its public key, requests and CA, in every
            // build; with `post-quantum`, `ml-dsa` (SEC-post-quantum-hybrid §4).
            ("ml_dsa", Adapter),
            // A key on a PKCS#11 token, with `cryptoki`, only with `pkcs11`
            // (SEC-admission-bootstrap-ca-optional).
            ("pkcs11", Adapter),
            // A certificate and its key sealed in and opened from a PKCS#12 file, and DER framed as
            // PEM, with `p12-keystore`, only with `pkcs12`.
            ("pkcs12", Adapter),
            // The subject and the subject alternative names an ML-DSA-65 request and CA take, in
            // every build and with no dependency (SEC-post-quantum-hybrid §4).
            ("ml_dsa::names", Adapter),
            // ML-DSA-65 keys, requests and certificates, with `ml-dsa`, `x509-cert` and `ring`,
            // only with `post-quantum` (SEC-post-quantum-hybrid).
            ("ml_dsa::linked", Adapter),
            // A certificate read and verified, with `x509-parser` and `ring`.
            ("read", Adapter),
        ],
    ),
    (
        "hivevm-tls",
        &[
            // The provider, the TLS 1.3 builders and the PEM readers, with `rustls` and `ring`.
            ("", Adapter),
            // `ClientTls` and every HTTPS client, with `rustls`, `reqwest` and `webpki-roots`,
            // behind `client`.
            ("client", Adapter),
            // Whether the provider verifies and loads ML-DSA-65, and the issuer of a certificate
            // read from DER, in every build (SEC-post-quantum-hybrid §4).
            ("ml_dsa", Adapter),
            // ML-DSA-65 in the TLS provider, with rustls' traits and `hivevm-pki`'s key, only with
            // `post-quantum` (SEC-post-quantum-hybrid).
            ("ml_dsa::linked", Adapter),
            // The hybrid key exchange, with `libcrux-ml-kem` and `ring`
            // (SEC-post-quantum-hybrid).
            ("x25519_mlkem768", Adapter),
        ],
    ),
    (
        "hivevm-transport",
        &[
            ("", Root),
            // The token buckets a sender is counted in, on the standard library alone
            // (DEV-communication-libraries-count-senders §11).
            ("rate", Core),
            // The backoff, the opening of a WebSocket within its bounds and the watch on a silent
            // one, with `tokio` and `tungstenite`, behind `client`
            // (DEV-communication-libraries-count-senders §11).
            ("client", Adapter),
            // The backoff draws its jitter from `random`.
            ("client::backoff", Adapter),
            // The recording `CONNECT` proxy the tests of every crate share, on `tokio`; built for
            // the crate's tests alone, and included by `#[path]` from other crates' tests.
            ("client::connect_proxy", Adapter),
            // Every HTTPS client of a client, `hivevm-tls`'s `reqwest` builder with the one proxy
            // decision set on it (CLT-proxy-tunnel-in-fleet-transport §8, §9).
            ("client::https", Adapter),
            // The `CONNECT` exchange a WebSocket opens its tunnel through the proxy with, on
            // `tokio` (CLT-proxy-tunnel-in-fleet-transport §5, §6).
            ("client::tunnel", Adapter),
            ("client::ws", Adapter),
            // The rule that plaintext goes to the loopback literals alone, on the standard
            // library's address types (DEV-communication-libraries-count-senders §11).
            ("loopback", Core),
            // The one proxy, its no-proxy list and the decision which connection goes through it,
            // on the standard library and `zeroize` (CLT-proxy-tunnel-in-fleet-transport §1, §3).
            ("proxy", Core),
            // The system's randomness, with `ring`, for the listener's spread and the backoff's
            // jitter.
            ("random", Adapter),
            // The read of a body within a limit and the reading of a `Retry-After`, with `reqwest`,
            // behind `response` (DEV-communication-libraries-count-senders §11).
            ("response", Adapter),
            // The listener and its pace floors, with `axum`, `axum-server`, `hyper`, `socket2`,
            // `rustls` and `hivevm-tls`, behind `server` (DEV-communication-libraries-count-senders
            // §5,
            // DEV-communication-libraries-count-senders §11).
            ("server", Adapter),
            ("server::listen", Adapter),
            ("server::pace", Adapter),
            // The paced WebSocket upgrade, with `axum`, `hyper` and `tungstenite`
            // (DEV-communication-libraries-count-senders §11).
            ("server::upgrade", Adapter),
            // The WebSocket configuration both sides share, with `tungstenite`.
            ("websocket", Adapter),
        ],
    ),
    (
        "hivevm-nofollow",
        &[
            // The file operations that follow no link, with `libc` on Unix and the standard
            // library's Windows extensions (CLT-service-accounts-sysusers-network).
            ("", Adapter),
            // The first line of a password file, read by a reader the program hands in, which
            // fails with the crate's `Error`.
            ("password", Adapter),
        ],
    ),
    (
        "hivevm-archive",
        &[
            // The unpackers, with `tar`, `flate2`, `zip` and `sevenz-rust2`, writing to disk.
            ("", Adapter),
            // The packers of the same formats, behind `pack`.
            ("pack", Adapter),
            // The links a tree keeps: a value and its match.
            ("tree", Core),
        ],
    ),
    (
        "hivevm-release",
        &[
            ("", Root),
            // The version grammar, its ordering and a release's identity.
            ("version", Core),
            // The spellings of an operating system and an architecture.
            ("platform", Core),
            // The stamp of a build, behind `build`: reads the repository through git2 and the
            // override from the environment.
            ("build", Adapter),
        ],
    ),
    (
        "fleet-protocol",
        &[
            ("", Core),
            // This project's own attribute keys, the `supervisor.*` namespace, and the Client's
            // Agent type.
            ("attributes", Core),
            // The proof of an enrolment by a bootstrap certificate: its prefix and statement.
            ("bootstrap_proof", Core),
            // The proofs a CSR carries, read through `hivevm_pki::csr`.
            ("csr", Adapter),
            // The download route, its offered path and its byte ranges.
            ("download", Core),
            // The enrolment token's form: its prefix and its two parts.
            ("enrolment_token", Core),
            // The two formats of the signing file and their fields.
            ("signing_file", Core),
            // The two paths of the package floors and their bodies.
            ("floors", Core),
            // The URI that names a host, and the host one that names none is taken for.
            ("host", Core),
            // A bootstrap identity as PEM: a value a core module of the Client names.
            ("identity", Core),
            // A bootstrap identity opened through `pkcs12::file`. Spelled in two pieces, as
            // `host::read` is.
            (concat!("identity", "::pkcs12"), Adapter),
            // What a certificate is called.
            ("naming", Core),
            // What `pki status` says of a certificate's end, which `hivevm_pki::ending` reads and
            // `time` dates.
            ("pki_status", Adapter),
            // Test-only: how the tests read a fixed certificate and a request's proof.
            ("test_support", Adapter),
            // The host a certificate names, read with `x509-parser`. Spelled in two pieces, so that
            // the moved-paths check does not take this row of `fleet-protocol` for fleet-core's
            // old `host::read`.
            (concat!("host", "::read"), Adapter),
            // What a package signature and a floor signature cover, and the pair's sizes.
            ("package", Core),
            // The check of a package signature pair, through `hivevm-pki`
            // (SEC-post-quantum-hybrid). Spelled in two pieces, as `host::read` is.
            (concat!("package", "::pair"), Adapter),
            // The bootstrap PKCS#12 file (SEC-enrolment-bootstrap-or-token): its rule, and its
            // sealing and opening through `hivevm-pki`'s codec, spelled in two pieces.
            ("pkcs12", Core),
            (concat!("pkcs12", "::file"), Adapter),
            // The proof of a renewal: its prefix, statement and content.
            ("renewal", Core),
            // The path of the Gateways' revocation list and its body, which the Server writes and
            // a Gateway reads.
            ("revocation_list", Core),
        ],
    ),
    (
        "fleet-core",
        &[
            ("", Root),
            // What the Client and the operator tool say of an archive they cannot open.
            ("archive", Core),
            // The link of an audit record's hash chain, which the Server and the Client share.
            ("audit_chain", Core),
            // A library's error with the causes it leaves to `source()`, as the programs print it,
            // which names `hivevm-pki`'s error types.
            ("error", Adapter),
        ],
    ),
    (
        "fleet-server",
        &[
            ("", Root),
            ("main", Root),
            // The calls on the operating system that `main.rs` makes, and that of `server-ha` with
            // it: in no library.
            ("os", Adapter),
            // The start and the commands every program of the Server shares, and the stores a
            // program hands it (SRV-ha-server-own-crate §4).
            ("program", Root),
            // The stores `server` hands it: those on files (SRV-ha-server-own-crate §2).
            ("files", Root),
            // The root of a group (SRV-groups-ranked-stores-behind-ports §2): it declares the
            // group's modules.
            ("domain", Core),
            ("trust", Core),
            ("stores", Core),
            ("listeners", Core),
            ("agent_plane", Core),
            ("operator_plane", Core),
            // How both programs serve: the planes, gated by a lease where there is one, and the
            // instance id the log names.
            ("instance", Root),
            // The Agent plane's use cases (SRV-groups-ranked-stores-behind-ports §4). It reads
            // certificates and CSRs through `ca` and `tls` and waits on timers, as the code it took
            // from `transport` did, so it is no core module; what it may not name is
            // `PLANE_REACH`'s.
            ("agent_plane::agent_cases", Adapter),
            // The Operator plane's use cases (SRV-groups-ranked-stores-behind-ports §4). It checks
            // the plane's credential through `credentials` and reads the request's headers, as the
            // guard it took from `api` did, so it is no core module either.
            ("operator_plane::operator_cases", Adapter),
            ("operator_plane::sections", Adapter),
            ("trust::agent_rate", Core),
            ("domain::agent_store", Core),
            // The HTTP answers and the peer's address both planes' endpoints share, with `axum`.
            ("listeners::answers", Adapter),
            ("domain::audit", Core),
            // The audit record's ports and rules behind `domain::audit`
            // (SRV-groups-ranked-stores-behind-ports §15, §16): which chain a line goes into, the
            // check of the checkpoints, the checkpoint's entry, the line and its hash, the refusals
            // counted, the store's port, and what a chain holds.
            ("domain::audit::chains", Core),
            ("domain::audit::check", Core),
            ("domain::audit::checkpoint", Core),
            ("domain::audit::line", Core),
            ("domain::audit::refusals", Core),
            ("domain::audit::store", Core),
            ("domain::audit::walk", Core),
            ("domain::blobs", Core),
            ("trust::bootstrap", Core),
            ("domain::changed", Core),
            ("domain::commands", Core),
            ("domain::configs", Core),
            ("domain::deployments", Core),
            ("trust::enrolment", Core),
            ("trust::enrolment_token", Core),
            // A library's error with the causes it leaves to `source()`, as the Server prints it:
            // it names the libraries' error types, so it is no core module.
            ("trust::error", Adapter),
            ("fleet", Core),
            ("fleet::approval", Core),
            ("fleet::delivery", Core),
            // Test-only: it wires the filesystem adapters the tests of the core run on, as
            // `test_support` does.
            ("fleet::fixtures", Adapter),
            ("fleet::ownership", Core),
            ("fleet::placement", Core),
            ("fleet::rollout", Core),
            ("fleet::session", Core),
            ("fleet::views", Core),
            ("domain::floors", Core),
            ("domain::labels", Core),
            ("domain::lease", Core),
            ("domain::listing", Core),
            ("domain::time", Core),
            ("domain::packages", Core),
            ("trust::revocation", Core),
            ("trust::sections", Adapter),
            ("trust::signing", Core),
            ("trust::throttle", Core),
            ("operator_plane::api", Adapter),
            ("operator_plane::api::agents", Adapter),
            ("operator_plane::api::configurations", Adapter),
            ("operator_plane::api::deployments", Adapter),
            ("operator_plane::api::enrolment", Adapter),
            ("operator_plane::api::hosts", Adapter),
            ("operator_plane::api::packages", Adapter),
            ("operator_plane::api::paging", Adapter),
            // Test-only: reads the colours of the stylesheet `api` serves.
            ("operator_plane::api::ui_contrast", Adapter),
            ("stores::audit_export", Adapter),
            ("stores::audit_log", Adapter),
            ("trust::ca", Adapter),
            ("stores::checkpoint", Adapter),
            ("clock", Adapter),
            ("config", Adapter),
            ("operator_plane::credentials", Adapter),
            ("stores::fs", Adapter),
            ("stores::fs::agents", Adapter),
            ("stores::fs::audit", Adapter),
            ("stores::fs::blobs", Adapter),
            ("stores::fs::bootstrap", Adapter),
            ("stores::fs::configs", Adapter),
            ("stores::fs::deployments", Adapter),
            ("stores::fs::enrolment", Adapter),
            ("stores::fs::enrolment_token", Adapter),
            ("stores::fs::floors", Adapter),
            ("stores::fs::lock", Adapter),
            ("stores::fs::packages", Adapter),
            ("stores::fs::revocation", Adapter),
            ("listeners::listen", Adapter),
            ("listeners::sections", Adapter),
            ("migrate", Adapter),
            ("trust::pki", Adapter),
            ("trust::pkcs11", Adapter),
            ("stores::sections", Adapter),
            // Test-only: the log capture the unit tests share, bound to `tracing_subscriber`.
            ("test_support", Adapter),
            ("listeners::tls", Adapter),
            // The system's randomness and a constant-time comparison, with `ring` and
            // `constant_time_eq`, behind the enrolment tokens' `TokenSecrets`.
            ("trust::token_secrets", Adapter),
            ("agent_plane::transport", Adapter),
        ],
    ),
    (
        "fleet-agent",
        &[
            ("", Root),
            ("main", Root),
            // The version the program's build script baked in (OPS-each-program-stamps-its-version
            // §5).
            ("version", Core),
            ("bin::stub_agent", Root),
            ("bin::stub_crasher", Root),
            ("supervisor", Root),
            ("service::enrol", Root),
            ("service::runtime", Root),
            ("config", Core),
            ("engine", Core),
            // A library's error with the causes it leaves to `source()`, as the program prints it.
            ("error", Adapter),
            ("product", Core),
            ("shutdown", Core),
            ("observability::span", Core),
            ("supervisor::agent", Core),
            ("supervisor::agent::connection_settings", Core),
            ("supervisor::agent::description", Core),
            ("supervisor::agent::packages", Core),
            ("supervisor::agent::remote_config", Core),
            ("supervisor::block", Core),
            ("supervisor::delivered", Core),
            // The Plugin port of CLT-plugins-act-through-the-core: plain data and calls.
            ("supervisor::port", Core),
            ("supervisor::ports", Core),
            ("supervisor::restart", Core),
            ("packages::update", Core),
            // The Client's hash-chained record of its security decisions, in files of the state
            // directory (SEC-audit-records-chained).
            ("observability", Adapter),
            ("observability::audit", Adapter),
            ("cli", Adapter),
            ("config::file", Adapter),
            ("config::init", Adapter),
            ("connection", Adapter),
            ("connection::csr", Adapter),
            ("connection::settings", Adapter),
            ("connection::tls", Adapter),
            ("connection::transport", Adapter),
            ("packages::floors", Adapter),
            ("gateway", Adapter),
            ("gateway::cache", Adapter),
            ("gateway::floors", Adapter),
            ("gateway::policy", Core),
            ("gateway::pool", Adapter),
            // The downstream hosts' buckets, read against the Gateway's clock
            // (CLT-modes-and-gateway-bounds).
            ("gateway::rate", Adapter),
            ("gateway::registry", Adapter),
            ("gateway::revocations", Adapter),
            ("gateway::store", Adapter),
            ("platform", Adapter),
            ("platform::host", Adapter),
            ("packages::install", Adapter),
            // The locked buffer of the Client's long-lived secrets, with `mlock` through `libc` on
            // Unix and `VirtualLock` on Windows (SEC-client-secrets-kept-close).
            ("platform::locked", Adapter),
            ("observability::logging", Adapter),
            ("packages", Adapter),
            // The marks a process of the Client sets on itself at its start
            // (SEC-client-secrets-kept-close).
            ("platform::process_marks", Adapter),
            ("reconfigure", Adapter),
            ("service", Adapter),
            ("service::layout", Adapter),
            ("service::manager", Adapter),
            ("service::manager::launchd", Adapter),
            ("service::manager::scm", Adapter),
            ("service::manager::systemd", Adapter),
            ("service::run_as", Adapter),
            ("service::windows", Adapter),
            ("service::windows_config", Adapter),
            ("service::windows_rights", Adapter),
            ("service::withdrawal", Adapter),
            ("platform::storage", Adapter),
            ("supervisor::channel", Adapter),
            ("supervisor::channel::windows", Adapter),
            ("supervisor::collector", Plugin),
            ("supervisor::command", Plugin),
            ("supervisor::endpoint", Adapter),
            // The core's side of the Plugin port, over the process runner.
            ("supervisor::host", Adapter),
            // A Plugin's roots and the file operations in them, through the no-follow adapter.
            ("supervisor::host::files", Adapter),
            // The timers a Plugin sets.
            ("supervisor::host::timers", Adapter),
            ("supervisor::process", Adapter),
            // The tombstone an uninstall fills, through the no-follow adapter.
            ("supervisor::uninstall", Adapter),
            ("observability::telemetry", Adapter),
            // Test-only: the log capture the unit tests share, bound to `tracing_subscriber`.
            ("test_support", Adapter),
            ("packages::update::installer", Adapter),
            ("platform::win32", Adapter),
            ("platform::win32::acl", Adapter),
            ("platform::win32::files", Adapter),
        ],
    ),
    // The Server on shared stores and its program `server-ha` (SRV-ha-server-own-crate §2).
    (
        "fleet-server-ha",
        &[
            ("", Root),
            ("main", Root),
            // The version the program's build script baked in (OPS-each-program-stamps-its-version
            // §5).
            ("version", Core),
            // Every store the configuration can name, opened for `fleet_server::program`.
            ("shared", Root),
            // The lease of an instance, and what it takes up from the others.
            ("instance", Root),
            // It declares the adapters.
            ("stores", Core),
            ("stores::postgres", Adapter),
            ("stores::postgres::agent_page", Adapter),
            ("stores::postgres::agents", Adapter),
            ("stores::postgres::bootstrap", Adapter),
            ("stores::postgres::checkpoint", Adapter),
            ("stores::postgres::configs", Adapter),
            ("stores::postgres::deployments", Adapter),
            ("stores::postgres::enrolment", Adapter),
            ("stores::postgres::enrolment_token", Adapter),
            ("stores::postgres::floors", Adapter),
            ("stores::postgres::audit", Adapter),
            ("stores::postgres::audit_prune", Adapter),
            ("stores::postgres::import", Adapter),
            ("stores::postgres::lease", Adapter),
            ("stores::postgres::ledger", Adapter),
            ("stores::postgres::notify", Adapter),
            ("stores::postgres::packages", Adapter),
            ("stores::postgres::schema", Adapter),
            ("stores::bridge", Adapter),
            ("stores::s3", Adapter),
            // Test-only: the tests of the bucket that open a database or the Packages whole.
            ("stores::s3::wired", Adapter),
            // Test-only: the tests of the fleet that open a database
            // (SRV-ha-server-own-crate §9).
            ("fleet_tests", Adapter),
            ("fleet_tests::delivery", Adapter),
            ("fleet_tests::ownership", Adapter),
            ("fleet_tests::placement", Adapter),
            ("fleet_tests::rollout", Adapter),
            ("fleet_tests::session", Adapter),
            ("fleet_tests::views", Adapter),
        ],
    ),
    (
        "fleet-tools",
        &[
            // One command-line program and no library (OPS-operator-program-fleetctl): nothing here
            // is core, and a module added to the crate has to be given a role like anywhere else.
            ("main", Root),
            // The version the program's build script baked in (OPS-each-program-stamps-its-version
            // §5).
            ("version", Core),
            ("fetch", Adapter),
            // A library's error with the causes it leaves to `source()`, as the program prints it.
            ("error", Adapter),
            ("fetch::upstream", Adapter),
            ("gpgv", Adapter),
            ("package", Adapter),
            ("pki", Adapter),
            // The ML-DSA-65 CAs and server certificates, with `x509-cert` through
            // `hivevm_pki::ml_dsa`, only with `post-quantum` (SEC-post-quantum-hybrid).
            ("pki::ml_dsa", Adapter),
            ("signing", Adapter),
            ("token", Adapter),
        ],
    ),
];

/// The external crates the core may name: data formats, codecs, the logging facade, the buffer a
/// secret is wiped from on drop (SEC-client-secrets-kept-close), and the derive of a
/// library's error types (DEV-client-server-own-repositories §11) — none of them reaches a file, a
/// socket, a process, or a clock.
const CORE_CRATES: &[&str] = &[
    "prost",
    "serde",
    "sha2",
    "hex",
    "base64",
    "uuid",
    "flate2",
    "tracing",
    "zeroize",
    "thiserror",
    // A value as JSON text and back, as the audit record's line is
    // (SRV-groups-ranked-stores-behind-ports §18).
    "serde_json",
];

/// What the core may name of a technology, by path prefix. `tokio::sync` is channels, which need
/// no runtime and do no I/O — and CLT-plugins-act-through-the-core makes a Port a message pair over
/// them; `tokio::select` and `tokio::pin` are how the core waits on several of them, control flow
/// over futures that starts no task and touches nothing outside the process. `toml::Table` and
/// `toml::Value` are the configuration's values (SRV-configuration-toml-and-environment §1), which
/// CLT-plugins-act-through-the-core hands a Plugin as its block; reading and parsing the file stays
/// at the edge. An address is a value, and `env::consts` is fixed at compile time.
const CORE_PREFIXES: &[&[&str]] = &[
    &["tokio", "sync"],
    &["tokio", "select"],
    &["tokio", "pin"],
    &["toml", "Table"],
    &["toml", "Value"],
    &["std", "net", "IpAddr"],
    &["std", "net", "Ipv4Addr"],
    &["std", "net", "Ipv6Addr"],
    &["std", "net", "SocketAddr"],
    &["std", "env", "consts"],
    // An instant the core is handed, formatted or read from its text
    // (SRV-groups-ranked-stores-behind-ports §18); reading the current time is a clock.
    &["time", "OffsetDateTime"],
    &["time", "format_description"],
];

/// The parts of the standard library that are technology rather than language.
const STD_TECHNOLOGY: &[&str] = &["fs", "net", "process", "env", "thread", "os"];

/// The clocks: reading the time is a technology, holding a time is not.
const CLOCKS: &[&str] = &["SystemTime", "Instant", "OffsetDateTime"];

/// What reads a clock's time.
const CLOCK_READS: &[&str] = &["now", "now_utc", "now_local"];

/// The workspace crates a core module may reach into, by the name code uses for them.
const WORKSPACE_CRATES: &[(&str, &str)] = &[
    ("hivevm_opamp", "hivevm-opamp"),
    ("hivevm_opamp_connect", "hivevm-opamp-connect"),
    ("hivevm_pki", "hivevm-pki"),
    ("hivevm_tls", "hivevm-tls"),
    ("hivevm_transport", "hivevm-transport"),
    ("hivevm_nofollow", "hivevm-nofollow"),
    ("hivevm_archive", "hivevm-archive"),
    ("hivevm_release", "hivevm-release"),
    ("fleet_protocol", "fleet-protocol"),
    ("fleet_core", "fleet-core"),
];

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn roles_of(krate: &str) -> &'static [(&'static str, Role)] {
    ROLES
        .iter()
        .find(|(k, _)| *k == krate)
        .map(|(_, r)| *r)
        .unwrap_or_else(|| panic!("no roles for crate {krate}"))
}

/// The adapters the core may name, as it names `zeroize`. The locked buffer of the Client's
/// long-lived secrets is a buffer whose pages it locks (SEC-client-secrets-kept-close):
/// the lock reaches no file, socket, process or clock, but it calls `libc` and Windows, so its
/// module is an adapter.
const CORE_NAMEABLE_ADAPTERS: &[(&str, &str)] = &[("fleet-agent", "platform::locked")];

/// Whether a path into `krate` leaves the core: the longest module prefix decides, and a module
/// that is not core — an adapter, or a composition root — is outside it, unless
/// [`CORE_NAMEABLE_ADAPTERS`] names it. A path that matches no module names an item of the crate
/// root, which is the crate's own vocabulary, unless the root is itself an adapter, as the root of
/// `hivevm-tls` is (DEV-communication-libraries-count-senders §10).
fn leaves_the_core(krate: &str, segments: &[String]) -> bool {
    let (module, role) = module_of(krate, segments);
    if module.is_empty() {
        return roles_of(krate).contains(&("", Adapter));
    }
    role != Core && !CORE_NAMEABLE_ADAPTERS.contains(&(krate, module))
}

fn module_path(src: &Path, file: &Path) -> String {
    let rel = file.strip_prefix(src).unwrap().with_extension("");
    let mut parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    if matches!(parts.last().map(String::as_str), Some("mod" | "lib")) {
        parts.pop();
    }
    parts.join("::")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// The names of the external crates in the lockfile, as code spells them. The workspace's own
/// members are not technology: a path into hivevm-opamp or fleet-core is judged by their roles.
fn locked_crates() -> BTreeSet<String> {
    let lock = fs::read_to_string(crates_dir().join("../Cargo.lock")).unwrap();
    let members: Vec<String> = ROLES.iter().map(|(k, _)| k.replace('-', "_")).collect();
    lock.lines()
        .filter_map(|l| l.strip_prefix("name = \""))
        .map(|n| n.trim_end_matches('"').replace('-', "_"))
        .filter(|n| !members.contains(n))
        .collect()
}

#[derive(Clone, PartialEq, Debug)]
enum Token {
    Ident(String),
    PathSep,
    Punct(char),
}

/// The shipped code of Rust source `src`, as [`source::shipped`] cuts it, as identifiers, `::`,
/// and punctuation, each token with its line. Comments, literals and the quote of a lifetime are
/// no tokens; a doc comment leaves its attribute's `doc`, which names no path.
fn tokenize(src: &str) -> Vec<(Token, usize)> {
    let file = source::shipped(src).expect("the source parses");
    let mut out = Vec::new();
    push_tokens(file.to_token_stream(), &mut out);
    out
}

/// Appends the tokens of `stream` to `out`, as [`tokenize`] reads them. A group's delimiters
/// stand as tokens of their own.
fn push_tokens(stream: TokenStream, out: &mut Vec<(Token, usize)>) {
    let trees: Vec<TokenTree> = stream.into_iter().collect();
    let mut i = 0;
    while i < trees.len() {
        let line = trees[i].span().start().line;
        match &trees[i] {
            TokenTree::Ident(ident) => {
                let name = ident.to_string();
                let name = name.strip_prefix("r#").unwrap_or(&name);
                out.push((Token::Ident(name.to_owned()), line));
            }
            TokenTree::Punct(p)
                if p.as_char() == ':'
                    && p.spacing() == Spacing::Joint
                    && matches!(trees.get(i + 1), Some(TokenTree::Punct(next)) if next.as_char() == ':') =>
            {
                out.push((Token::PathSep, line));
                i += 1;
            }
            TokenTree::Punct(p) if p.as_char() == '\'' => {}
            TokenTree::Punct(p) => out.push((Token::Punct(p.as_char()), line)),
            TokenTree::Group(group) => {
                let delimiters = match group.delimiter() {
                    Delimiter::Parenthesis => Some(('(', ')')),
                    Delimiter::Brace => Some(('{', '}')),
                    Delimiter::Bracket => Some(('[', ']')),
                    Delimiter::None => None,
                };
                if let Some((open, _)) = delimiters {
                    out.push((Token::Punct(open), group.span_open().start().line));
                }
                push_tokens(group.stream(), out);
                if let Some((_, close)) = delimiters {
                    out.push((Token::Punct(close), group.span_close().start().line));
                }
            }
            TokenTree::Literal(_) => {}
        }
        i += 1;
    }
}

/// A path the source names, where, and — for `use … as` — the name it is known by.
struct Named {
    segments: Vec<String>,
    line: usize,
    alias: Option<String>,
}

impl Named {
    /// The name a `use` makes the path known by in the declaring module.
    fn name(&self) -> Option<&str> {
        self.alias
            .as_deref()
            .or(self.segments.last().map(String::as_str))
    }
}

/// A token and the line it is on.
type Located = (Token, usize);

/// The tokens split into the declarations `pub <keyword>` opens, each up to its `;`, and
/// everything else. A restricted visibility such as `pub(crate)` counts as `pub`.
fn split_pub(tokens: Vec<Located>, keyword: &str) -> (Vec<Located>, Vec<Located>) {
    let (mut rest, mut declared) = (Vec::new(), Vec::new());
    let mut i = 0;
    while i < tokens.len() {
        let mut j = i;
        if tokens[j].0 == Token::Ident("pub".into()) {
            j += 1;
            if tokens.get(j).is_some_and(|t| t.0 == Token::Punct('(')) {
                while tokens.get(j).is_some_and(|t| t.0 != Token::Punct(')')) {
                    j += 1;
                }
                j += 1;
            }
            if tokens
                .get(j)
                .is_some_and(|t| t.0 == Token::Ident(keyword.into()))
            {
                while j < tokens.len() && tokens[j].0 != Token::Punct(';') {
                    declared.push(tokens[j].clone());
                    j += 1;
                }
                declared.push((Token::Punct(';'), tokens.get(j).map_or(0, |t| t.1)));
                i = j + 1;
                continue;
            }
        }
        rest.push(tokens[i].clone());
        i += 1;
    }
    (rest, declared)
}

/// The tokens split into the `pub use` declarations — re-exports, a module's API rather than a
/// dependency of its own code — and everything else.
fn split_reexports(tokens: Vec<Located>) -> (Vec<Located>, Vec<Located>) {
    split_pub(tokens, "use")
}

/// Every path the tokens name, with `use` groups expanded: `use std::{fs, io::Read}` is
/// `std::fs` and `std::io::Read`.
fn paths(tokens: &[(Token, usize)]) -> Vec<Named> {
    fn path_at(
        tokens: &[(Token, usize)],
        mut i: usize,
        prefix: Vec<String>,
        out: &mut Vec<Named>,
    ) -> usize {
        let mut segments = prefix;
        let line = tokens[i].1;
        loop {
            match &tokens[i].0 {
                Token::Ident(name) => {
                    segments.push(name.clone());
                    i += 1;
                    // `use a::b as c`: the alias names nothing new, but a re-export is known by it.
                    if tokens
                        .get(i)
                        .is_some_and(|t| t.0 == Token::Ident("as".into()))
                    {
                        if segments.last().is_some_and(|s| s == "self") {
                            segments.pop();
                        }
                        let alias = match tokens.get(i + 1) {
                            Some((Token::Ident(alias), _)) => Some(alias.clone()),
                            _ => None,
                        };
                        out.push(Named {
                            segments,
                            line,
                            alias,
                        });
                        return i + 2;
                    }
                }
                Token::Punct('{') => {
                    i += 1;
                    while i < tokens.len() && tokens[i].0 != Token::Punct('}') {
                        if tokens[i].0 == Token::Punct(',') {
                            i += 1;
                        } else {
                            i = path_at(tokens, i, segments.clone(), out);
                        }
                    }
                    return i + 1;
                }
                _ => {
                    out.push(Named {
                        segments,
                        line,
                        alias: None,
                    });
                    return i;
                }
            }
            if i < tokens.len() && tokens[i].0 == Token::PathSep {
                i += 1;
            } else {
                if segments.last().is_some_and(|s| s == "self") {
                    segments.pop();
                }
                out.push(Named {
                    segments,
                    line,
                    alias: None,
                });
                return i;
            }
        }
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let starts_path = matches!(tokens[i].0, Token::Ident(_))
            && tokens.get(i + 1).is_some_and(|t| t.0 == Token::PathSep)
            && (i == 0 || !matches!(tokens[i - 1].0, Token::PathSep | Token::Punct('.')));
        if starts_path {
            i = path_at(tokens, i, Vec::new(), &mut out);
        } else {
            i += 1;
        }
    }
    out
}

/// Where a path leads: an item of one of the checked crates, by its module path there, or
/// anything else.
#[derive(Clone, Debug)]
enum Target {
    Internal(&'static str, Vec<String>),
    External(Vec<String>),
}

/// What the `pub use` declarations of every checked crate re-export: by crate, module and the name
/// the item is known by there, where it really is.
type Reexports = BTreeMap<(&'static str, String, String), Target>;

/// Where `path`, named in module `module` of `krate`, leads. `crate`, `self` and `super` are this
/// crate; a bare first segment that is a child module of `module` is too, as Rust 2018 resolves
/// it; a workspace crate is that crate.
fn resolve(krate: &'static str, module: &str, path: &[String]) -> Target {
    let segments = |m: &str| -> Vec<String> {
        m.split("::")
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let Some(root) = path.first().map(String::as_str) else {
        return Target::External(Vec::new());
    };
    match root {
        "crate" => Target::Internal(krate, path[1..].to_vec()),
        "self" | "super" => {
            let mut base = segments(module);
            let mut rest = path;
            if rest.first().is_some_and(|s| s == "self") {
                rest = &rest[1..];
            }
            while rest.first().is_some_and(|s| s == "super") {
                base.pop();
                rest = &rest[1..];
            }
            base.extend(rest.iter().cloned());
            Target::Internal(krate, base)
        }
        _ => {
            if let Some(&(_, dir)) = WORKSPACE_CRATES.iter().find(|(name, _)| *name == root) {
                return Target::Internal(dir, path[1..].to_vec());
            }
            let child = if module.is_empty() {
                root.to_owned()
            } else {
                format!("{module}::{root}")
            };
            if roles_of(krate).iter().any(|(m, _)| *m == child) {
                let mut base = segments(module);
                base.extend(path.iter().cloned());
                return Target::Internal(krate, base);
            }
            Target::External(path.to_vec())
        }
    }
}

/// Why `path`, named in module `module` of `krate`, breaks the rule for a core module — if it does.
fn violation(
    krate: &'static str,
    module: &str,
    path: &[String],
    locked: &BTreeSet<String>,
    reexports: &Reexports,
) -> Option<String> {
    let shown = path.join("::");
    if path
        .windows(2)
        .any(|w| CLOCKS.contains(&w[0].as_str()) && CLOCK_READS.contains(&w[1].as_str()))
    {
        return Some(format!("{shown}: reads a clock"));
    }
    judge(&resolve(krate, module, path), locked, reexports, 0).map(|why| format!("{shown}: {why}"))
}

/// Why a path that leads to `target` breaks the rule — following a re-export to where the item
/// really is, so a core module re-exporting an adapter's item does not launder it.
fn judge(
    target: &Target,
    locked: &BTreeSet<String>,
    reexports: &Reexports,
    depth: usize,
) -> Option<String> {
    match target {
        Target::External(path) => {
            if CORE_PREFIXES
                .iter()
                .any(|p| path.len() >= p.len() && p.iter().zip(path).all(|(a, b)| a == b))
            {
                return None;
            }
            let root = path.first()?.as_str();
            match root {
                "std" | "core" | "alloc" => path
                    .get(1)
                    .filter(|m| STD_TECHNOLOGY.contains(&m.as_str()))
                    .map(|_| "a technology of the standard library".to_owned()),
                _ => (locked.contains(root) && !CORE_CRATES.contains(&root))
                    .then(|| format!("the technology crate {root}")),
            }
        }
        Target::Internal(krate, segments) => {
            if leaves_the_core(krate, segments) {
                return Some(format!("outside the core of {krate}"));
            }
            if depth > 8 {
                return None;
            }
            // The item the path names, in the deepest module it passes through.
            let module_len = (0..=segments.len())
                .rev()
                .find(|&n| {
                    let module = segments[..n].join("::");
                    roles_of(krate).iter().any(|(m, _)| *m == module)
                })
                .unwrap_or(0);
            let name = segments.get(module_len)?;
            let key = (*krate, segments[..module_len].join("::"), name.clone());
            let reexported = reexports.get(&key)?;
            let mut through = reexported.clone();
            let rest = &segments[module_len + 1..];
            match &mut through {
                Target::Internal(_, s) | Target::External(s) => s.extend(rest.iter().cloned()),
            }
            judge(&through, locked, reexports, depth + 1).map(|why| format!("{why}, re-exported"))
        }
    }
}

/// The `pub use` declarations of every checked crate, test code aside.
fn reexports() -> Reexports {
    let mut found = Reexports::new();
    for &(krate, _) in ROLES {
        let src = crates_dir().join(krate).join("src");
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        for file in files {
            let module = module_path(&src, &file);
            let tokens = tokenize(&fs::read_to_string(&file).unwrap());
            let (_, declared) = split_reexports(tokens);
            for named in paths(&declared) {
                if let Some(name) = named.name() {
                    let target = resolve(krate, &module, &named.segments);
                    found.insert((krate, module.clone(), name.to_owned()), target);
                }
            }
        }
    }
    found
}

/// Verifies: DEV-ports-and-adapters, G-8
#[test]
fn the_core_depends_on_no_adapter_and_no_technology() {
    let locked = locked_crates();
    let reexports = reexports();
    let (mut broken, mut unclassified, mut stale) = (Vec::new(), Vec::new(), Vec::new());
    for &(krate, roles) in ROLES {
        let src = crates_dir().join(krate).join("src");
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        files.sort();
        let mut modules = Vec::new();
        for file in &files {
            let module = module_path(&src, file);
            let tokens = tokenize(&fs::read_to_string(file).unwrap());
            modules.extend(inline_modules(&module, &tokens));
            modules.push(module);
        }
        stale.extend(
            roles_without_module(roles, &modules)
                .into_iter()
                .map(|m| format!("{krate}: {m}")),
        );
        for file in files {
            let module = module_path(&src, &file);
            let Some(&(_, role)) = roles.iter().find(|(m, _)| *m == module) else {
                unclassified.push(format!("{krate}: {module}"));
                continue;
            };
            if role != Core {
                continue;
            }
            let tokens = tokenize(&fs::read_to_string(&file).unwrap());
            let (own, _) = split_reexports(tokens);
            let found: Vec<String> = paths(&own)
                .into_iter()
                .filter_map(|Named { segments, line, .. }| {
                    violation(krate, &module, &segments, &locked, &reexports).map(|why| {
                        format!(
                            "{}:{line}: {why}",
                            file.strip_prefix(crates_dir()).unwrap().display()
                        )
                    })
                })
                .collect();
            broken.extend(found);
        }
    }
    assert!(
        unclassified.is_empty(),
        "modules without a role in ROLES: {unclassified:#?}"
    );
    assert!(
        stale.is_empty(),
        "roles in ROLES without a source file: {stale:#?}"
    );
    assert!(
        broken.is_empty(),
        "a core module depends on an adapter or a technology: {broken:#?}"
    );
}

/// The module of its own crate a Plugin may name: the Plugin port, which holds the settings parse
/// and the kind's defaults too.
const PLUGIN_REACH: &[&str] = &["supervisor::port"];

/// The modules of the standard library a Plugin must not name beyond a core's: its I/O, since a
/// Plugin performs none (CLT-plugins-act-through-the-core §1).
const PLUGIN_STD_TECHNOLOGY: &[&str] = &["io"];

/// The crates a Plugin may name: the settings it parses are TOML through serde.
const PLUGIN_CRATES: &[&str] = &["serde", "toml"];

/// Why each path a Plugin module `module` of `krate` names breaks its rule, if it does: a module
/// of its crate beyond the port, a technology of the standard library or its I/O, a clock read,
/// or a crate beyond [`PLUGIN_CRATES`], `tokio`, `libc` and `nix` among them.
fn plugin_breaks(
    krate: &'static str,
    module: &str,
    tokens: &[(Token, usize)],
    locked: &BTreeSet<String>,
) -> Vec<String> {
    let mut found = Vec::new();
    for Named { segments, line, .. } in paths(tokens) {
        let shown = segments.join("::");
        let clock = segments
            .windows(2)
            .any(|w| CLOCKS.contains(&w[0].as_str()) && CLOCK_READS.contains(&w[1].as_str()));
        let why = if clock {
            Some("reads a clock".to_owned())
        } else {
            match resolve(krate, module, &segments) {
                Target::Internal(target, segments) => {
                    let named = segments.join("::");
                    let reached = target == krate
                        && (within(&named, module)
                            || PLUGIN_REACH.iter().any(|port| within(&named, port)));
                    (!reached).then(|| "beyond the Plugin port".to_owned())
                }
                Target::External(path) => {
                    let root = path.first().map(String::as_str).unwrap_or_default();
                    match root {
                        "std" | "core" | "alloc" => path
                            .get(1)
                            .filter(|m| {
                                STD_TECHNOLOGY.contains(&m.as_str())
                                    || PLUGIN_STD_TECHNOLOGY.contains(&m.as_str())
                            })
                            .map(|_| "a technology of the standard library".to_owned()),
                        "tokio" | "libc" | "nix" => Some(format!("the technology crate {root}")),
                        _ => (locked.contains(root) && !PLUGIN_CRATES.contains(&root))
                            .then(|| format!("the crate {root}")),
                    }
                }
            }
        };
        if let Some(why) = why {
            found.push(format!("{line}: {shown}: {why}"));
        }
    }
    found
}

/// A Plugin names the Plugin port and nothing of the host: no file, process, network or storage
/// module, no runtime, no system call (CLT-plugins-act-through-the-core §1).
/// Verifies: CLT-plugins-act-through-the-core, Q-5, DEV-ports-and-adapters
#[test]
fn a_plugin_names_only_the_port() {
    let locked = locked_crates();
    let mut found = Vec::new();
    let mut plugins = 0;
    for &(krate, roles) in ROLES {
        let src = crates_dir().join(krate).join("src");
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        files.sort();
        for file in files {
            let module = module_path(&src, &file);
            if !roles.iter().any(|&(m, role)| m == module && role == Plugin) {
                continue;
            }
            plugins += 1;
            let tokens = tokenize(&fs::read_to_string(&file).unwrap());
            found.extend(
                plugin_breaks(krate, &module, &tokens, &locked)
                    .into_iter()
                    .map(|why| {
                        format!(
                            "{}:{why}",
                            file.strip_prefix(crates_dir()).unwrap().display()
                        )
                    }),
            );
        }
    }
    assert!(plugins >= 2, "the Plugin modules are found");
    assert!(
        found.is_empty(),
        "a Plugin names more than the port: {found:#?}"
    );
}

/// The Plugin rule fails a Plugin that names a file, process or network module, the runtime, a
/// system call, the storage module or an item of another workspace crate, and passes one that
/// names the port and its settings.
#[test]
fn the_plugin_rule_finds_what_reaches_past_the_port() {
    let locked: BTreeSet<String> = ["tokio", "toml", "serde", "libc", "reqwest"]
        .map(String::from)
        .into();
    let src = r#"
        use std::collections::BTreeMap;
        use serde::Deserialize;
        use crate::supervisor::port::{parse_settings, Instance, Spec};
        fn f(t: toml::Table) {}
        use std::fs::read;
        use std::process::Command;
        use std::net::TcpStream;
        fn g() { tokio::spawn(async {}); libc::getpid(); nix::unistd::getpid(); }
        use crate::platform::storage::config_entries;
        use crate::supervisor::process::Runner;
        use crate::supervisor::ports::SupervisorContext;
        fn h() { std::time::Instant::now(); }
        use std::io::Write;
        use hivevm_archive::tree::KeptLink;
    "#;
    let found = plugin_breaks(
        "fleet-agent",
        "supervisor::command",
        &tokenize(src),
        &locked,
    );
    let lines: Vec<&str> = found
        .iter()
        .map(|f| f.split(':').next().unwrap_or_default())
        .collect();
    assert_eq!(
        lines,
        ["6", "7", "8", "9", "9", "9", "10", "11", "12", "13", "14", "15"],
        "{found:#?}"
    );
}

/// What the contract must not name beyond a core's rule: a runtime or a web framework, a file or
/// a socket, which the core rule lets pass as `tokio::sync` or as an address
/// (DEV-client-server-own-repositories §12).
const CONTRACT_TECHNOLOGY: &[&[&str]] = &[
    &["tokio"],
    &["axum"],
    &["std", "fs"],
    &["std", "net", "TcpStream"],
];

/// Why each path a module `module` of `krate` names breaks the contract's rule, if one does: a
/// path that begins with an entry of [`CONTRACT_TECHNOLOGY`].
fn contract_breaks(krate: &'static str, module: &str, tokens: &[(Token, usize)]) -> Vec<String> {
    let mut found = Vec::new();
    for Named { segments, line, .. } in paths(tokens) {
        let Target::External(path) = resolve(krate, module, &segments) else {
            continue;
        };
        if let Some(named) = CONTRACT_TECHNOLOGY.iter().find(|prefix| {
            path.len() >= prefix.len() && path.iter().zip(prefix.iter()).all(|(a, b)| a == b)
        }) {
            found.push(format!(
                "{line}: {}: names {}",
                segments.join("::"),
                named.join("::")
            ));
        }
    }
    found
}

/// `fleet-protocol` names no runtime, no web framework, no file and no socket, in its shipped code
/// and its tests: it opens no file and no connection and spawns no task
/// (DEV-client-server-own-repositories §12).
/// Verifies: DEV-client-server-own-repositories
#[test]
fn the_contract_names_no_runtime_file_or_socket() {
    let src = crates_dir().join("fleet-protocol/src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    assert!(!files.is_empty(), "fleet-protocol has code");
    let mut found = Vec::new();
    for file in files {
        let module = module_path(&src, &file);
        let tokens = tokenize(&fs::read_to_string(&file).unwrap());
        found.extend(
            contract_breaks("fleet-protocol", &module, &tokens)
                .into_iter()
                .map(|why| {
                    format!(
                        "{}:{why}",
                        file.strip_prefix(crates_dir()).unwrap().display()
                    )
                }),
        );
    }
    assert!(
        found.is_empty(),
        "the contract names a runtime, a file or a socket: {found:#?}"
    );
}

/// The contract's rule finds `tokio`, `axum`, `std::fs` and `std::net::TcpStream`, named by a
/// path or through a `use`, and passes an address and the crates the contract names.
#[test]
fn the_contract_rule_finds_a_runtime_a_file_and_a_socket() {
    let src = r#"
use std::collections::BTreeMap;
use std::net::IpAddr;
use serde::Serialize;
fn f() {
    tokio::spawn(async {});
    let _ = axum::Router::new();
    let _ = std::fs::read("x");
    let _ = std::net::TcpStream::connect("x");
}
use std::fs;
"#;
    let found = contract_breaks("fleet-protocol", "floors", &tokenize(src));
    let lines: Vec<&str> = found
        .iter()
        .map(|f| f.split(':').next().unwrap_or_default())
        .collect();
    assert_eq!(lines, ["6", "7", "8", "9", "11"], "{found:#?}");
}

/// Whether shipped code implements the Plugin port's `Plugin` trait (`impl Plugin for …`, by any
/// path to it).
fn implements_plugin(tokens: &[(Token, usize)]) -> bool {
    tokens.windows(2).any(|w| {
        matches!(
            (&w[0].0, &w[1].0),
            (Token::Ident(name), Token::Ident(keyword)) if name == "Plugin" && keyword == "for"
        )
    })
}

/// A module whose shipped code implements `Plugin` has the role `Plugin`, so a new kind cannot
/// escape [`a_plugin_names_only_the_port`] by a role that does not hold it to the port
/// (CLT-plugins-act-through-the-core §1).
/// Verifies: CLT-plugins-act-through-the-core
#[test]
fn a_module_that_implements_a_plugin_has_the_role_plugin() {
    let mut found = Vec::new();
    let mut plugins = 0;
    for &(krate, roles) in ROLES {
        let src = crates_dir().join(krate).join("src");
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        files.sort();
        for file in files {
            if !implements_plugin(&tokenize(&fs::read_to_string(&file).unwrap())) {
                continue;
            }
            plugins += 1;
            let module = module_path(&src, &file);
            if !roles.iter().any(|&(m, role)| m == module && role == Plugin) {
                found.push(format!("{krate}: {module}"));
            }
        }
    }
    assert!(plugins >= 2, "the Plugin implementations are found");
    assert!(
        found.is_empty(),
        "modules that implement Plugin without the role Plugin in ROLES: {found:#?}"
    );
}

/// The reader of an implementation finds `impl Plugin for` by any path to the trait, and not the
/// trait's own declaration, another trait implemented for a Plugin, or the word in a comment.
/// Verifies: CLT-plugins-act-through-the-core
#[test]
fn the_plugin_implementation_is_found_by_any_path() {
    for src in [
        "impl Plugin for Command {}",
        "impl crate::supervisor::port::Plugin for Collector {}",
    ] {
        assert!(implements_plugin(&tokenize(src)), "{src}");
    }
    for src in [
        "pub trait Plugin: Send + Sync {}",
        "impl Instance for Plugin {}",
        "// impl Plugin for Command\nfn f() {}",
    ] {
        assert!(!implements_plugin(&tokenize(src)), "{src}");
    }
}

/// The modules a file declares with a body of their own (`mod name { … }`), as module paths
/// under the file's own module. `hivevm_opamp::proto` is one: it has a role and no file of its own.
fn inline_modules(module: &str, tokens: &[(Token, usize)]) -> Vec<String> {
    tokens
        .windows(3)
        .filter_map(|w| match (&w[0].0, &w[1].0, &w[2].0) {
            (Token::Ident(m), Token::Ident(name), Token::Punct('{')) if m == "mod" => {
                Some(if module.is_empty() {
                    name.clone()
                } else {
                    format!("{module}::{name}")
                })
            }
            _ => None,
        })
        .collect()
}

/// The roles of a crate that name no module of its source files, nor one declared inline in
/// them: a module removed or moved without its entry.
fn roles_without_module(roles: &[(&'static str, Role)], modules: &[String]) -> Vec<&'static str> {
    roles
        .iter()
        .map(|&(m, _)| m)
        .filter(|m| !modules.iter().any(|f| f == m))
        .collect()
}

/// The reverse half of the table's check: a role is reported once its module has no file, and
/// not while it has one.
#[test]
fn a_role_without_a_source_file_is_reported() {
    let roles: &[(&str, Role)] = &[("", Root), ("fs", Adapter), ("fs::gone", Adapter)];
    let modules = vec![String::new(), "fs".to_owned()];
    assert_eq!(roles_without_module(roles, &modules), vec!["fs::gone"]);
    let modules = vec![String::new(), "fs".to_owned(), "fs::gone".to_owned()];
    assert!(roles_without_module(roles, &modules).is_empty());

    let src = "pub mod proto { include!(\"x.rs\"); }\nmod file;\n#[cfg(test)]\nmod tests {}";
    let tokens = tokenize(src);
    assert_eq!(inline_modules("", &tokens), vec!["proto"]);
    assert_eq!(inline_modules("fs", &tokens), vec!["fs::proto"]);
}

/// The modules with a role that `docs/ARCHITECTURE.md` leaves out on purpose, by crate directory
/// and module path, each with the reason. Every other module with a role is named there, so a new
/// module reaches the overview in the change that adds it (NUC-documents-are-fixed §4).
const OVERVIEW_EXEMPT: &[(&str, &str, &str)] = &[
    (
        "hivevm-transport",
        "client::connect_proxy",
        "the recording CONNECT proxy the tests of every crate share; built for tests alone",
    ),
    (
        "fleet-agent",
        "bin::stub_agent",
        "a stand-in agent the integration tests start; no part of the Client",
    ),
    (
        "fleet-agent",
        "bin::stub_crasher",
        "a stand-in agent that crashes, for the integration tests; no part of the Client",
    ),
    (
        "fleet-agent",
        "test_support",
        "fixtures the Client's tests share; built for tests alone",
    ),
    (
        "fleet-server",
        "test_support",
        "fixtures the Server's tests share; built for tests alone",
    ),
    (
        "fleet-protocol",
        "test_support",
        "what the tests of the contract read its fixed examples with; built for tests alone",
    ),
    (
        "fleet-server-ha",
        "stores::s3::wired",
        "the tests of the bucket that open a database; built for tests alone",
    ),
    (
        "fleet-server-ha",
        "fleet_tests",
        "the tests of the fleet on PostgreSQL; built for tests alone",
    ),
    (
        "fleet-server-ha",
        "fleet_tests::delivery",
        "as `fleet_tests`",
    ),
    (
        "fleet-server-ha",
        "fleet_tests::ownership",
        "as `fleet_tests`",
    ),
    (
        "fleet-server-ha",
        "fleet_tests::placement",
        "as `fleet_tests`",
    ),
    (
        "fleet-server-ha",
        "fleet_tests::rollout",
        "as `fleet_tests`",
    ),
    (
        "fleet-server-ha",
        "fleet_tests::session",
        "as `fleet_tests`",
    ),
    ("fleet-server-ha", "fleet_tests::views", "as `fleet_tests`"),
];

/// The spans of `text` that stand in backticks.
fn code_spans(text: &str) -> BTreeSet<&str> {
    text.split('`').skip(1).step_by(2).collect()
}

/// Whether the overview's code spans name `module`: its path, its path after a crate's name, its
/// last segment, or an item by its path in it (`module::Item`).
fn names_module(spans: &BTreeSet<&str>, module: &str) -> bool {
    let last = module.rsplit("::").next().unwrap_or(module);
    spans.iter().any(|span| {
        *span == module
            || *span == last
            || span.ends_with(&format!("::{module}"))
            || span.starts_with(&format!("{module}::"))
    })
}

/// The modules with a role, crate roots aside, that the overview names nowhere and `exempt` does
/// not hold; and the entries of `exempt` that name no module with a role.
fn overview_gaps(
    roles: &[(&str, &[(&str, Role)])],
    exempt: &[(&str, &str, &str)],
    overview: &str,
) -> (Vec<String>, Vec<String>) {
    let spans = code_spans(overview);
    let unnamed = roles
        .iter()
        .flat_map(|&(krate, modules)| modules.iter().map(move |&(m, _)| (krate, m)))
        .filter(|&(krate, m)| {
            !m.is_empty()
                && !names_module(&spans, m)
                && !exempt.iter().any(|&(k, e, _)| k == krate && e == m)
        })
        .map(|(krate, m)| format!("{krate}: {m}"))
        .collect();
    let stale = exempt
        .iter()
        .filter(|&&(krate, m, reason)| {
            reason.trim().is_empty()
                || !roles
                    .iter()
                    .any(|&(k, modules)| k == krate && modules.iter().any(|&(r, _)| r == m))
        })
        .map(|&(krate, m, _)| format!("{krate}: {m}"))
        .collect();
    (unnamed, stale)
}

/// Every module with a role is named in the architecture overview, or exempt from it with a reason
/// (NUC-documents-are-fixed §4).
/// Verifies: NUC-documents-are-fixed, DEV-ports-and-adapters
#[test]
fn the_overview_names_every_module_with_a_role() {
    let overview = fs::read_to_string(crates_dir().join("../docs/ARCHITECTURE.md")).unwrap();
    let (unnamed, stale) = overview_gaps(ROLES, OVERVIEW_EXEMPT, &overview);
    assert!(
        unnamed.is_empty(),
        "modules docs/ARCHITECTURE.md names nowhere; name each there, or exempt it in \
         OVERVIEW_EXEMPT with its reason: {unnamed:#?}"
    );
    assert!(
        stale.is_empty(),
        "OVERVIEW_EXEMPT entries without a reason or a module with a role: {stale:#?}"
    );
}

/// The overview check reports a module named nowhere and not exempt, takes a module as named by
/// its path, its crate-qualified path, its last segment or an item in it, and reports an exemption
/// whose module has no role or that gives no reason.
#[test]
fn the_overview_check_finds_an_unnamed_module_and_a_stale_exemption() {
    let roles: &[(&str, &[(&str, Role)])] = &[(
        "c",
        &[
            ("", Root),
            ("a::named", Core),
            ("qualified", Core),
            ("deep::last", Core),
            ("holds", Core),
            ("missing", Adapter),
            ("waived", Adapter),
        ],
    )];
    let overview =
        "`a::named` and `c::qualified` and `last` and `holds::Item`; missing in prose only.";
    let exempt = [
        ("c", "waived", "a reason"),
        ("c", "gone", "a reason"),
        ("d", "waived", "a reason"),
    ];
    let (unnamed, stale) = overview_gaps(roles, &exempt, overview);
    assert_eq!(unnamed, vec!["c: missing"]);
    assert_eq!(stale, vec!["c: gone", "d: waived"]);
    let (_, stale) = overview_gaps(roles, &[("c", "waived", " ")], overview);
    assert_eq!(stale, vec!["c: waived"]);
}

/// The reader the test stands on: a path in a string, a comment, or test code is not a
/// dependency, a `use` group names each of its members, and each path names its line.
#[test]
fn the_reader_finds_the_paths_code_names() {
    let src = r##"
        use std::{fs, io::Read};
        use crate::client::{self, ws::Driver as D};
        // tokio::spawn in a comment
        /* reqwest::get /* nested */ in a block */
        const S: &str = "axum::Router";
        const R: &str = r#"rustls::"#;
        fn f<'a>(c: char) -> &'a str { let _ = '"'; tracing::info!("x"); x.y::<u8>(); "" }
        #[cfg(test)]
        mod tests { use tokio::net::TcpStream; }
        #[cfg(test)]
        fn g() { libc::getpid(); }
        fn h() { std::time::Instant::now(); }
    "##;
    let named = paths(&tokenize(src));
    let found: Vec<String> = named
        .iter()
        .map(|named| named.segments.join("::"))
        .collect();
    // Each path carries the line of the source it stands on.
    let lines: Vec<usize> = named.iter().map(|named| named.line).collect();
    assert_eq!(lines, [2, 2, 3, 3, 8, 13]);
    assert_eq!(
        found,
        [
            "std::fs",
            "std::io::Read",
            "crate::client",
            "crate::client::ws::Driver",
            "tracing::info",
            "std::time::Instant::now",
        ]
    );
}

/// The rule's boundary between a value and a technology: a channel, a configuration value, and an
/// address are values; a socket, a file, a clock reading, and an adapter of the crate are not.
#[test]
fn the_rule_tells_a_value_from_a_technology() {
    let locked: BTreeSet<String> = ["tokio", "toml", "reqwest"].map(String::from).into();
    let judged = |path: &str| {
        let segments: Vec<String> = path.split("::").map(String::from).collect();
        violation(
            "fleet-agent",
            "supervisor::ports",
            &segments,
            &locked,
            &Reexports::new(),
        )
        .is_some()
    };
    for value in [
        "tokio::sync::mpsc",
        "toml::Table",
        "std::net::IpAddr",
        "std::env::consts::OS",
        "std::time::Duration",
        "crate::shutdown::Shutdown",
        "super::agent::PackageDownload",
        "hivevm_opamp::client::protocol::AgentProtocol",
    ] {
        assert!(!judged(value), "{value} is a value the core may name");
    }
    for technology in [
        "tokio::net::TcpStream",
        "toml::from_str",
        "reqwest::Client",
        "std::net::TcpStream",
        "std::fs::read",
        "std::env::var",
        "std::time::SystemTime::now",
        "crate::service::runtime::run",
        "super::process::Runner",
        "hivevm_opamp_connect::client::ws::run",
    ] {
        assert!(
            judged(technology),
            "{technology} is a technology the core may not name"
        );
    }
}

/// A re-export does not launder an adapter: a path through a core module's `pub use` is judged by
/// where the item really is — and a bare child module is the module it names, as Rust 2018 has it.
#[test]
fn a_reexport_is_judged_by_where_the_item_is() {
    let locked = locked_crates();
    let reexports = reexports();
    let judged = |krate: &'static str, module: &str, path: &str| {
        let segments: Vec<String> = path.split("::").map(String::from).collect();
        violation(krate, module, &segments, &locked, &reexports)
    };
    // `hivevm_opamp_connect::client` re-exports the connection description, which builds TLS and an
    // HTTP client.
    assert!(judged(
        "fleet-agent",
        "supervisor::restart",
        "hivevm_opamp_connect::client::Connection"
    )
    .is_some());
    assert!(judged("hivevm-opamp-connect", "client", "connection::Connection").is_some());
    // What `hivevm_opamp::client` defines itself is core.
    assert!(judged(
        "fleet-agent",
        "supervisor::restart",
        "hivevm_opamp::client::Session"
    )
    .is_none());
}

/// The workspace crates each crate below the ends names, in any dependency table of its manifest
/// (DEV-client-server-own-repositories §8). The Server, the Client and the operator tool are not
/// held
/// here; `depends_on_neither_end.rs` holds what the operator tool may name.
const CRATE_EDGES: &[(&str, &[&str])] = &[
    ("hivevm-pki", &[]),
    ("hivevm-tls", &["hivevm-pki"]),
    ("hivevm-transport", &["hivevm-tls"]),
    ("hivevm-opamp", &[]),
    (
        "hivevm-opamp-connect",
        &["hivevm-opamp", "hivevm-tls", "hivevm-transport"],
    ),
    ("hivevm-nofollow", &[]),
    ("hivevm-archive", &[]),
    ("hivevm-release", &[]),
    ("fleet-protocol", &["hivevm-pki", "hivevm-release"]),
    ("fleet-core", &["hivevm-pki", "hivevm-release"]),
];

/// The neutral crates, by the name code uses for them: no crate re-exports an item of one, and
/// their shipped code names nothing of this project (DEV-client-server-own-repositories §8,
/// DEV-client-server-own-repositories §9).
const NEUTRAL_CRATES: &[(&str, &str)] = &[
    ("hivevm_pki", "hivevm-pki"),
    ("hivevm_tls", "hivevm-tls"),
    ("hivevm_transport", "hivevm-transport"),
    ("hivevm_nofollow", "hivevm-nofollow"),
    ("hivevm_archive", "hivevm-archive"),
    ("hivevm_release", "hivevm-release"),
];

/// What names this project in a literal or a doc comment of a neutral crate, matched without case:
/// its URIs and its name (DEV-client-server-own-repositories §9).
const PROJECT_NAMES: &[&str] = &[
    "urn:opamp-fleet:",
    "opamp-fleet",
    "opamp fleet",
    "opamp_fleet",
];

/// The manifest at `path`, parsed.
fn read_manifest(path: PathBuf) -> toml::Table {
    fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
        .parse()
        .expect("the manifest parses")
}

/// The `[workspace.dependencies]` of the workspace's manifest, which a member names with
/// `workspace = true`.
fn workspace_dependencies() -> toml::Table {
    read_manifest(crates_dir().join("../Cargo.toml"))
        .get("workspace")
        .and_then(|w| w.get("dependencies"))
        .and_then(toml::Value::as_table)
        .cloned()
        .unwrap_or_default()
}

/// The package names of the workspace's members, read from the workspace's manifest.
fn workspace_packages() -> BTreeSet<String> {
    let root = read_manifest(crates_dir().join("../Cargo.toml"));
    root["workspace"]["members"]
        .as_array()
        .expect("members")
        .iter()
        .map(|member| {
            let manifest = read_manifest(
                crates_dir()
                    .join("..")
                    .join(member.as_str().expect("a path"))
                    .join("Cargo.toml"),
            );
            manifest["package"]["name"]
                .as_str()
                .expect("a name")
                .to_string()
        })
        .collect()
}

/// Each workspace crate of `workspace` that the manifest `manifest` of `krate` names and `allowed`
/// does not hold, with the table it is named in: normal, build and development dependencies, at
/// the top and for every target. A renamed dependency counts by its package name, and so does one
/// taken with `workspace = true` from `inherited`, the workspace's `[workspace.dependencies]`,
/// which may rename it there.
fn edges_breaking(
    krate: &str,
    manifest: &str,
    workspace: &BTreeSet<String>,
    inherited: &toml::Table,
    allowed: &[&str],
) -> Vec<String> {
    let manifest: toml::Table = manifest.parse().expect("the manifest parses");
    let mut tables = vec![(String::new(), &manifest)];
    if let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) {
        for (cfg, target) in targets {
            if let Some(target) = target.as_table() {
                tables.push((format!("target.{cfg}."), target));
            }
        }
    }
    let mut found = Vec::new();
    for (prefix, table) in tables {
        for kind in ["dependencies", "build-dependencies", "dev-dependencies"] {
            let Some(deps) = table.get(kind).and_then(toml::Value::as_table) else {
                continue;
            };
            for (key, value) in deps {
                let package = package_named(key, value, inherited);
                if package != krate && workspace.contains(package) && !allowed.contains(&package) {
                    found.push(format!(
                        "crates/{krate}/Cargo.toml: [{prefix}{kind}] names {package}"
                    ));
                }
            }
        }
    }
    found
}

/// Each `pub use` of the shipped code `src` that re-exports an item of a neutral crate, and each
/// `pub type` that hands one on under an alias, by its line.
fn neutral_reexports(src: &str) -> Vec<String> {
    let (rest, mut declared) = split_reexports(tokenize(src));
    declared.extend(split_pub(rest, "type").1);
    paths(&declared)
        .into_iter()
        .filter(|named| {
            named
                .segments
                .first()
                .is_some_and(|root| NEUTRAL_CRATES.iter().any(|(name, _)| name == root))
        })
        .map(|named| format!("{}: re-exports {}", named.line, named.segments.join("::")))
        .collect()
}

/// Each crate names in any dependency table only the workspace crates below it, and no crate
/// re-exports an item of a neutral crate (DEV-client-server-own-repositories §8).
/// Verifies: DEV-client-server-own-repositories, Q-8
#[test]
fn each_crate_names_only_the_workspace_crates_below_it() {
    let workspace = workspace_packages();
    let inherited = workspace_dependencies();
    let mut broken = Vec::new();
    for &(krate, allowed) in CRATE_EDGES {
        let path = crates_dir().join(krate).join("Cargo.toml");
        let manifest =
            fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        broken.extend(edges_breaking(
            krate, &manifest, &workspace, &inherited, allowed,
        ));
    }
    for &(krate, _) in ROLES {
        let src = crates_dir().join(krate).join("src");
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        files.sort();
        for file in files {
            let shown = file
                .strip_prefix(crates_dir())
                .unwrap()
                .display()
                .to_string();
            broken.extend(
                neutral_reexports(&fs::read_to_string(&file).unwrap())
                    .into_iter()
                    .map(|why| format!("{shown}:{why}")),
            );
        }
    }
    assert!(
        broken.is_empty(),
        "a crate names a workspace crate DEV-client-server-own-repositories §8 does not allow it, \
         or re-exports an item of a neutral crate: {broken:#?}"
    );
}

/// What the manifest `manifest` of `krate` names of `fleet-server-ha`, in any dependency table.
fn names_the_ha_server(krate: &str, manifest: &str, inherited: &toml::Table) -> Vec<String> {
    let ha = BTreeSet::from(["fleet-server-ha".to_owned()]);
    edges_breaking(krate, manifest, &ha, inherited, &[])
}

/// No crate names `fleet-server-ha` in any dependency table, the fuzz crate outside the workspace
/// included: the dependency points from it to `fleet-server` alone (SRV-ha-server-own-crate §3).
///
/// Verifies: SRV-ha-server-own-crate
#[test]
fn no_crate_names_the_ha_server() {
    let inherited = workspace_dependencies();
    let members = workspace_packages();
    assert!(members.contains("fleet-server-ha"), "{members:?}");
    let mut paths: Vec<PathBuf> = members.iter().map(|m| crates_dir().join(m)).collect();
    paths.push(crates_dir().join("../fuzz"));
    let mut broken = Vec::new();
    for dir in paths {
        let krate = dir.file_name().expect("a name").to_string_lossy();
        let manifest = fs::read_to_string(dir.join("Cargo.toml"))
            .unwrap_or_else(|e| panic!("read the manifest of {}: {e}", dir.display()));
        broken.extend(names_the_ha_server(&krate, &manifest, &inherited));
    }
    assert!(
        broken.is_empty(),
        "a crate depends on fleet-server-ha (SRV-ha-server-own-crate §3): {broken:#?}"
    );
}

/// The check the test above stands on finds `fleet-server-ha` in each dependency table, for a
/// target, under a rename and inherited, and does not find `fleet-server`.
#[test]
fn the_ha_server_rule_finds_it_in_each_dependency_table() {
    let inherited: toml::Table = "ha = { path = \"x\", package = \"fleet-server-ha\" }"
        .parse()
        .expect("the table parses");
    let manifest = "[dependencies]\nha.workspace = true\nfleet-server = { path = \"a\" }\n\
                    [build-dependencies]\nfleet-server-ha = { path = \"x\" }\n\
                    [dev-dependencies]\nother = { package = \"fleet-server-ha\", path = \"x\" }\n\
                    [target.'cfg(unix)'.dependencies]\nfleet-server-ha = { path = \"x\" }\n";
    assert_eq!(
        names_the_ha_server("fleet-agent", manifest, &inherited),
        [
            "crates/fleet-agent/Cargo.toml: [dependencies] names fleet-server-ha",
            "crates/fleet-agent/Cargo.toml: [build-dependencies] names fleet-server-ha",
            "crates/fleet-agent/Cargo.toml: [dev-dependencies] names fleet-server-ha",
            "crates/fleet-agent/Cargo.toml: [target.cfg(unix).dependencies] names fleet-server-ha",
        ]
    );
}

/// The crates that speak to a shared store, PostgreSQL or S3, which `fleet-server` takes through no
/// dependency (SRV-ha-server-own-crate §1).
const SHARED_STORE_CRATES: &[&str] = &[
    "deadpool-postgres",
    "object_store",
    "tokio-postgres",
    "tokio-postgres-rustls",
];

/// The package names of what a manifest takes outside its tests: its normal and build
/// dependencies, at the top and for every target. One renamed, here or in `inherited`, counts by
/// its package name.
fn shipped_dependencies(manifest: &toml::Table, inherited: &toml::Table) -> BTreeSet<String> {
    let targets = manifest
        .get("target")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flat_map(|targets| targets.values().filter_map(toml::Value::as_table));
    let package = |entry: &toml::Value| {
        entry
            .get("package")
            .and_then(toml::Value::as_str)
            .map(str::to_owned)
    };
    std::iter::once(manifest)
        .chain(targets)
        .flat_map(|table| ["dependencies", "build-dependencies"].map(|kind| table.get(kind)))
        .flatten()
        .filter_map(toml::Value::as_table)
        .flatten()
        .map(|(key, entry)| {
            package(entry)
                .or_else(|| inherited.get(key).and_then(package))
                .unwrap_or_else(|| key.clone())
        })
        .collect()
}

/// Every package `krate` builds on outside its tests, through every crate: a member of the
/// workspace by what its manifest in `members` takes, and any other package by what `lock` lists
/// for it, where development dependencies do not appear. The lockfile holds the dependencies of
/// every target and feature, so this finds at least what a build takes.
fn built_on(
    krate: &str,
    members: &BTreeMap<String, BTreeSet<String>>,
    lock: &toml::Table,
) -> BTreeSet<String> {
    let mut locked: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for package in lock["package"].as_array().expect("packages") {
        let names = package
            .get("dependencies")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            // `name`, or `name version` where the lockfile holds several.
            .filter_map(|d| d.as_str()?.split(' ').next().map(str::to_owned));
        locked
            .entry(package["name"].as_str().expect("a name"))
            .or_default()
            .extend(names);
    }
    let mut found = BTreeSet::new();
    let mut open = vec![krate.to_owned()];
    while let Some(name) = open.pop() {
        let next = members
            .get(&name)
            .or_else(|| locked.get(name.as_str()))
            .unwrap_or_else(|| panic!("the lockfile holds {name}"));
        open.extend(next.iter().filter(|n| found.insert((*n).clone())).cloned());
    }
    found
}

/// `fleet-server` builds on no crate that speaks to a shared store, through any crate, and
/// `fleet-server-ha` on each, so the names are the ones the lockfile holds.
///
/// Verifies: SRV-ha-server-own-crate
#[test]
fn the_server_builds_on_no_shared_store_crate() {
    let inherited = workspace_dependencies();
    let members = workspace_packages()
        .into_iter()
        .map(|name| {
            let manifest = read_manifest(crates_dir().join(&name).join("Cargo.toml"));
            let takes = shipped_dependencies(&manifest, &inherited);
            (name, takes)
        })
        .collect();
    let lock = read_manifest(crates_dir().join("../Cargo.lock"));
    let of = |krate: &str| {
        let on = built_on(krate, &members, &lock);
        SHARED_STORE_CRATES
            .iter()
            .copied()
            .filter(|name| on.contains(*name))
            .collect::<Vec<_>>()
    };
    assert_eq!(of("fleet-server"), Vec::<&str>::new());
    assert_eq!(of("fleet-server-ha"), SHARED_STORE_CRATES);
}

/// The check the test above stands on finds a package behind a member and a crate from outside,
/// for a target, as a build dependency, under a rename and inherited, and does not follow a
/// development dependency.
#[test]
fn the_shared_store_rule_follows_every_dependency_but_those_of_the_tests() {
    let table = |text: &str| text.parse::<toml::Table>().expect("the table parses");
    let inherited = table("renamed = { version = \"1\", package = \"inherited\" }");
    let takes = |manifest: &str| shipped_dependencies(&table(manifest), &inherited);
    let members = BTreeMap::from([
        (
            "server".to_owned(),
            takes(
                "[dependencies]\ncore = { path = \"x\" }\nrenamed.workspace = true\n\
                 [build-dependencies]\nbuilds = \"1\"\n\
                 [target.'cfg(unix)'.dependencies]\nown = { version = \"1\", package = \"unix\" }\n\
                 [dev-dependencies]\ntests = \"1\"\n",
            ),
        ),
        ("core".to_owned(), takes("[dependencies]\nouter = \"1\"\n")),
    ]);
    let lock = table(
        "[[package]]\nname = \"outer\"\ndependencies = [\"database 2.0.0\"]\n\
         [[package]]\nname = \"database\"\n[[package]]\nname = \"inherited\"\n\
         [[package]]\nname = \"builds\"\n[[package]]\nname = \"unix\"\n\
         [[package]]\nname = \"tests\"\n",
    );
    assert_eq!(
        built_on("server", &members, &lock),
        ["builds", "core", "database", "inherited", "outer", "unix"]
            .map(str::to_owned)
            .into()
    );
}

/// The feature of `fleet-server` that only tests turn on (SRV-ha-server-own-crate §9).
const TESTING: &str = "testing";

/// What turns the feature [`TESTING`] of `fleet-server` on in the manifest at `path` other than a
/// development dependency: a normal or build dependency, at the top or for a target, an entry of
/// the workspace, which a normal dependency inherits, or a feature that names it, `default` among
/// them.
fn turns_testing_on(path: &str, manifest: &toml::Table) -> Vec<String> {
    let asks = |entry: &toml::Value| {
        entry
            .get("features")
            .and_then(toml::Value::as_array)
            .is_some_and(|on| on.iter().any(|f| f.as_str() == Some(TESTING)))
    };
    let mut tables = vec![(String::new(), manifest)];
    if let Some(workspace) = manifest.get("workspace").and_then(toml::Value::as_table) {
        tables.push(("workspace.".to_owned(), workspace));
    }
    if let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) {
        for (cfg, target) in targets {
            if let Some(target) = target.as_table() {
                tables.push((format!("target.{cfg}."), target));
            }
        }
    }
    let mut found = Vec::new();
    for (prefix, table) in tables {
        // Cargo takes the older spelling with an underscore too.
        for kind in ["dependencies", "build-dependencies", "build_dependencies"] {
            for (name, entry) in table
                .get(kind)
                .and_then(toml::Value::as_table)
                .into_iter()
                .flatten()
            {
                if asks(entry) {
                    found.push(format!(
                        "{path}: [{prefix}{kind}] {name} turns on {TESTING}"
                    ));
                }
            }
        }
    }
    let features = manifest.get("features").and_then(toml::Value::as_table);
    for (feature, named) in features.into_iter().flatten() {
        for name in named.as_array().into_iter().flatten() {
            let name = name.as_str().unwrap_or_default();
            if name == TESTING || name.ends_with(&format!("/{TESTING}")) {
                found.push(format!("{path}: the feature {feature} turns on {name}"));
            }
        }
    }
    found
}

/// The feature that shows tests the fleet's fixtures is turned on by development dependencies
/// alone, and Cargo's resolver keeps those out of a release build, whose command line the test of
/// the release workflow reads. No other crate has a feature of the name, which the reader of
/// shipped code takes for test code ([`source::shipped`]).
///
/// Verifies: SRV-ha-server-own-crate
#[test]
fn only_development_dependencies_turn_the_testing_feature_on() {
    let root = read_manifest(crates_dir().join("../Cargo.toml"));
    // Resolver 1 gives a program the features of its development dependencies.
    assert_ne!(
        root["workspace"]["resolver"].as_str().expect("a resolver"),
        "1"
    );
    let mut found = turns_testing_on("Cargo.toml", &root);
    let mut members = workspace_packages();
    members.insert("../fuzz".to_owned());
    for member in members {
        let path = format!("crates/{member}/Cargo.toml");
        let manifest = read_manifest(crates_dir().join("..").join(&path));
        let has = manifest.get("features").and_then(|f| f.get(TESTING));
        assert_eq!(
            has.is_some(),
            member == "fleet-server",
            "{path}: fleet-server alone has the feature {TESTING}"
        );
        found.extend(turns_testing_on(&path, &manifest));
    }
    assert!(
        found.is_empty(),
        "the feature {TESTING} is for tests alone (SRV-ha-server-own-crate §9): {found:#?}"
    );
}

/// The check the test above stands on finds the feature in a normal and a build dependency, for a
/// target, in an entry of the workspace and in another feature, and not in a development
/// dependency.
#[test]
fn the_testing_rule_finds_what_turns_the_feature_on_in_a_program() {
    let manifest: toml::Table = "[features]\ntesting = []\ndefault = [\"testing\"]\n\
         all = [\"fleet-server/testing\"]\n\
         [dependencies]\nfleet-server = { path = \"x\", features = [\"testing\"] }\n\
         [build-dependencies]\nfleet-server = { path = \"x\", features = [\"testing\"] }\n\
         [dev-dependencies]\nfleet-server = { path = \"x\", features = [\"testing\"] }\n\
         [build_dependencies]\nolder = { path = \"x\", features = [\"testing\"] }\n\
         [target.'cfg(unix)'.dependencies]\ns = { path = \"x\", features = [\"testing\"] }\n\
         [workspace.dependencies]\nw = { path = \"x\", features = [\"testing\"] }\n"
        .parse()
        .expect("the manifest parses");
    let mut found = turns_testing_on("m", &manifest);
    found.sort();
    assert_eq!(
        found,
        [
            "m: [build-dependencies] fleet-server turns on testing",
            "m: [build_dependencies] older turns on testing",
            "m: [dependencies] fleet-server turns on testing",
            "m: [target.cfg(unix).dependencies] s turns on testing",
            "m: [workspace.dependencies] w turns on testing",
            "m: the feature all turns on fleet-server/testing",
            "m: the feature default turns on testing",
        ]
    );
}

/// What breaks the stamp's containment in the manifest at `path` of the crate `krate`: a table but
/// `[build-dependencies]` that turns on `build` of `hivevm-release`, at the top, for a target or in
/// the workspace's entry a member inherits, a feature that turns it on, and a crate but
/// `hivevm-release` that names `git2` in any table (OPS-each-program-stamps-its-version §4). The
/// workspace's own entry of `git2` is the one a member inherits, and stands.
fn breaks_the_stamp(path: &str, krate: &str, manifest: &toml::Table) -> Vec<String> {
    let names = |name: &str, entry: &toml::Value, crate_name: &str| {
        name == crate_name || entry.get("package").and_then(toml::Value::as_str) == Some(crate_name)
    };
    let turns_build_on = |entry: &toml::Value| {
        entry
            .get("features")
            .and_then(toml::Value::as_array)
            .is_some_and(|on| on.iter().any(|f| f.as_str() == Some("build")))
    };
    let mut tables = vec![(String::new(), manifest)];
    if let Some(workspace) = manifest.get("workspace").and_then(toml::Value::as_table) {
        tables.push(("workspace.".to_owned(), workspace));
    }
    if let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) {
        for (cfg, target) in targets {
            if let Some(target) = target.as_table() {
                tables.push((format!("target.{cfg}."), target));
            }
        }
    }
    let mut found = Vec::new();
    // The keys hivevm-release is named under, a rename included, which a feature names it by.
    let mut keys = vec!["hivevm-release".to_owned()];
    for (prefix, table) in tables {
        for kind in [
            "dependencies",
            "dev-dependencies",
            "dev_dependencies",
            "build-dependencies",
            "build_dependencies",
        ] {
            let build = kind.starts_with("build");
            for (name, entry) in table
                .get(kind)
                .and_then(toml::Value::as_table)
                .into_iter()
                .flatten()
            {
                if names(name, entry, "hivevm-release") {
                    keys.push(name.clone());
                }
                if !build && names(name, entry, "hivevm-release") && turns_build_on(entry) {
                    found.push(format!(
                        "{path}: [{prefix}{kind}] {name} turns on build of hivevm-release"
                    ));
                }
                if prefix != "workspace." && krate != "hivevm-release" && names(name, entry, "git2")
                {
                    found.push(format!("{path}: [{prefix}{kind}] names git2"));
                }
            }
        }
    }
    let features = manifest.get("features").and_then(toml::Value::as_table);
    for (feature, named) in features.into_iter().flatten() {
        for name in named.as_array().into_iter().flatten() {
            let name = name.as_str().unwrap_or_default();
            let key = name
                .strip_suffix("/build")
                .map(|key| key.strip_suffix('?').unwrap_or(key));
            if krate != "hivevm-release" && key.is_some_and(|key| keys.iter().any(|k| k == key)) {
                found.push(format!("{path}: the feature {feature} turns on {name}"));
            }
        }
    }
    found
}

/// The reader of the repository stays in build scripts: `build` of `hivevm-release` is turned on
/// only under `[build-dependencies]`, and no crate but `hivevm-release` names `git2`, so `git2`
/// reaches no shipped binary (OPS-each-program-stamps-its-version §4,
/// DEV-client-server-own-repositories §9).
/// Verifies: OPS-each-program-stamps-its-version, DEV-client-server-own-repositories
#[test]
fn the_stamp_reaches_only_build_scripts() {
    let root = read_manifest(crates_dir().join("../Cargo.toml"));
    let mut found = breaks_the_stamp("Cargo.toml", "", &root);
    let mut members = workspace_packages();
    members.insert("../fuzz".to_owned());
    for member in members {
        let path = format!("crates/{member}/Cargo.toml");
        let manifest = read_manifest(crates_dir().join("..").join(&path));
        found.extend(breaks_the_stamp(&path, &member, &manifest));
    }
    assert!(
        found.is_empty(),
        "the stamp reaches a program (OPS-each-program-stamps-its-version §4): {found:#?}"
    );
}

/// The rule the test above stands on finds `build` turned on in a normal and a development
/// dependency, for a target, under a rename, in the workspace's entry and by a feature, and `git2`
/// named by a crate in any table, and lets a build dependency turn `build` on and
/// `hivevm-release` and the workspace's entry name `git2`.
#[test]
fn the_stamp_rule_finds_build_outside_build_dependencies_and_git2_elsewhere() {
    let manifest: toml::Table = "[features]\nall = [\"hivevm-release/build\"]\n\
         renamed = [\"r?/build\"]\nother = [\"hivevm-release-extra/build\"]\n\
         [dependencies]\nhivevm-release = { path = \"x\", features = [\"build\"] }\n\
         [dev-dependencies]\nr = { package = \"hivevm-release\", path = \"x\", features = [\"build\"] }\n\
         [build-dependencies]\nhivevm-release = { path = \"x\", features = [\"build\"] }\n\
         git2 = \"0.22\"\n\
         [target.'cfg(unix)'.dependencies]\nhivevm-release = { path = \"x\", features = [\"build\"] }\n\
         [workspace.dependencies]\nhivevm-release = { path = \"x\", features = [\"build\"] }\n\
         git2 = \"0.22\"\n"
        .parse()
        .expect("the manifest parses");
    let mut found = breaks_the_stamp("m", "fleet-x", &manifest);
    found.sort();
    assert_eq!(
        found,
        [
            "m: [build-dependencies] names git2",
            "m: [dependencies] hivevm-release turns on build of hivevm-release",
            "m: [dev-dependencies] r turns on build of hivevm-release",
            "m: [target.cfg(unix).dependencies] hivevm-release turns on build of hivevm-release",
            "m: [workspace.dependencies] hivevm-release turns on build of hivevm-release",
            "m: the feature all turns on hivevm-release/build",
            "m: the feature renamed turns on r?/build",
        ]
    );
    let own: toml::Table = "[features]\nbuild = [\"dep:git2\"]\n[dependencies]\ngit2 = { version = \"0.22\", optional = true }\n"
        .parse()
        .expect("the manifest parses");
    assert!(breaks_the_stamp("m", "hivevm-release", &own).is_empty());
}

/// The edge rule finds a workspace crate in each dependency table, under a rename too, and lets a
/// crate name the crates it may and any crate outside the workspace, a rename in the workspace's
/// `[workspace.dependencies]` too; the re-export rule finds a `pub use` of a neutral crate's item
/// and a `pub type` alias of one, and not a private `use` or `type` of one or one in test code.
#[test]
fn the_edge_rule_finds_a_crate_it_does_not_allow_and_a_reexport() {
    let workspace: BTreeSet<String> = ["hivevm-pki", "fleet-core", "hivevm-opamp", "fleet-agent"]
        .map(String::from)
        .into();
    let manifest = "[dependencies]\nhivevm-pki = { path = \"a\" }\nring = \"0.17\"\n\
         [dev-dependencies]\nfleet-core = { path = \"b\" }\n\
         [target.'cfg(unix)'.build-dependencies]\nend = { package = \"fleet-agent\", path = \"c\" }\n";
    assert_eq!(
        edges_breaking("hivevm-pki", manifest, &workspace, &toml::Table::new(), &[]),
        [
            "crates/hivevm-pki/Cargo.toml: [dev-dependencies] names fleet-core",
            "crates/hivevm-pki/Cargo.toml: [target.cfg(unix).build-dependencies] names fleet-agent",
        ]
    );
    assert_eq!(
        edges_breaking(
            "fleet-core",
            manifest,
            &workspace,
            &toml::Table::new(),
            &["hivevm-pki"]
        ),
        ["crates/fleet-core/Cargo.toml: [target.cfg(unix).build-dependencies] names fleet-agent",]
    );
    let inherited: toml::Table = "end = { path = \"c\", package = \"fleet-agent\" }\n\
                                  hivevm-pki = { path = \"a\" }\nring = \"0.17\"\n"
        .parse()
        .expect("the table parses");
    let inheriting = "[dependencies]\nend.workspace = true\nhivevm-pki.workspace = true\n\
                      ring.workspace = true\n";
    assert_eq!(
        edges_breaking(
            "fleet-core",
            inheriting,
            &workspace,
            &inherited,
            &["hivevm-pki"]
        ),
        ["crates/fleet-core/Cargo.toml: [dependencies] names fleet-agent"]
    );
    let src = "use hivevm_pki::read::Ca;\npub use hivevm_pki::name_hash;\n\
               pub(crate) use hivevm_pki::{key::Key, read as reader};\n\
               pub use fleet_core::host::HOST_URI_PREFIX;\n\
               #[cfg(test)]\nmod tests { pub use hivevm_pki::csr; }\n\
               pub type Ca = hivevm_pki::read::Ca;\ntype Own = hivevm_pki::read::Ca;\n\
               pub(crate) type Read<T> = Result<T, hivevm_pki::read::Error>;\n";
    assert_eq!(
        neutral_reexports(src),
        [
            "2: re-exports hivevm_pki::name_hash",
            "3: re-exports hivevm_pki::key::Key",
            "3: re-exports hivevm_pki::read",
            "7: re-exports hivevm_pki::read::Ca",
            "9: re-exports hivevm_pki::read::Error",
        ]
    );
}

/// The features of chromiumoxide that turn on `fetcher`, the download of a browser
/// (DEV-tests-nextest-sensor-chromium §12): itself, its optional crate, and each feature that
/// names a feature of that crate.
const CHROMIUMOXIDE_FETCHING: &[&str] = &[
    "fetcher",
    "chromiumoxide_fetcher",
    "native-tls",
    "rustls",
    "zip0",
    "zip8",
];

/// What the manifest `manifest` of `krate` breaks of DEV-tests-nextest-sensor-chromium §12:
/// chromiumoxide named by another crate than `fleet-server` or in another table than its
/// `[dev-dependencies]`, at the top or for a target, with its default features, or with a feature
/// of [`CHROMIUMOXIDE_FETCHING`]. A dependency taken with `workspace = true` is read with its
/// entry in `inherited`, the workspace's `[workspace.dependencies]`.
fn chromiumoxide_breaks(krate: &str, manifest: &str, inherited: &toml::Table) -> Vec<String> {
    let manifest: toml::Table = manifest.parse().expect("the manifest parses");
    let mut tables = vec![(String::new(), &manifest)];
    if let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) {
        for (cfg, target) in targets {
            if let Some(target) = target.as_table() {
                tables.push((format!("target.{cfg}."), target));
            }
        }
    }
    let mut found = Vec::new();
    for (prefix, table) in tables {
        for kind in ["dependencies", "build-dependencies", "dev-dependencies"] {
            let Some(deps) = table.get(kind).and_then(toml::Value::as_table) else {
                continue;
            };
            for (key, value) in deps {
                if package_named(key, value, inherited) != "chromiumoxide" {
                    continue;
                }
                let at = format!("crates/{krate}/Cargo.toml: [{prefix}{kind}]");
                if krate != "fleet-server" || !prefix.is_empty() || kind != "dev-dependencies" {
                    found.push(format!("{at} names chromiumoxide"));
                }
                let entry = (value.get("workspace").and_then(toml::Value::as_bool) == Some(true))
                    .then(|| inherited.get(key))
                    .flatten();
                // A member that inherits its entry cannot turn the entry's default features off:
                // Cargo ignores its `default-features = false` then.
                let default = entry
                    .map_or(value, |entry| entry)
                    .get("default-features")
                    .and_then(toml::Value::as_bool)
                    .unwrap_or(true);
                if default {
                    found.push(format!(
                        "{at} takes chromiumoxide with its default features"
                    ));
                }
                for features in [Some(value), entry].into_iter().flatten() {
                    for feature in features
                        .get("features")
                        .and_then(toml::Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(toml::Value::as_str)
                    {
                        if CHROMIUMOXIDE_FETCHING.contains(&feature) {
                            found.push(format!("{at} turns on chromiumoxide's {feature}"));
                        }
                    }
                }
            }
        }
    }
    found
}

/// chromiumoxide is a dev-dependency of `fleet-server` alone, without its default features and
/// without `fetcher`, so no test downloads a browser and no product links the driver
/// (DEV-tests-nextest-sensor-chromium §12). The lockfile holds no `chromiumoxide_fetcher`,
/// whichever manifest would turn it on.
/// Verifies: DEV-tests-nextest-sensor-chromium
#[test]
fn chromiumoxide_is_a_dev_dependency_of_the_server_alone_without_fetcher() {
    let inherited = workspace_dependencies();
    let root = read_manifest(crates_dir().join("../Cargo.toml"));
    let mut broken = Vec::new();
    let mut named = false;
    for member in root["workspace"]["members"].as_array().expect("members") {
        let dir = crates_dir()
            .join("..")
            .join(member.as_str().expect("a path"));
        let text = fs::read_to_string(dir.join("Cargo.toml")).expect("read the manifest");
        let manifest: toml::Table = text.parse().expect("the manifest parses");
        let krate = manifest["package"]["name"].as_str().expect("a name");
        broken.extend(chromiumoxide_breaks(krate, &text, &inherited));
        named |= krate == "fleet-server"
            && manifest
                .get("dev-dependencies")
                .and_then(|deps| deps.get("chromiumoxide"))
                .is_some();
    }
    assert!(
        named,
        "fleet-server's [dev-dependencies] name no chromiumoxide"
    );
    assert!(
        broken.is_empty(),
        "chromiumoxide breaks DEV-tests-nextest-sensor-chromium §12: {broken:#?}"
    );
    assert!(
        !locked_crates().contains("chromiumoxide_fetcher"),
        "the lockfile holds chromiumoxide_fetcher: a manifest turns on chromiumoxide's fetcher"
    );
}

/// The chromiumoxide rule finds it in another crate, in the Server's normal or per-target
/// dependencies, with its default features, and with a feature that fetches, inherited from the
/// workspace's entry too, and the default features of an entry that a member's
/// `default-features = false` cannot turn off; the Server's dev-dependency without them passes.
#[test]
fn the_chromiumoxide_rule_finds_another_crate_default_features_and_fetcher() {
    let inherited: toml::Table =
        "chromiumoxide = { version = \"0.9.1\", default-features = false }\n\
         cdp = { package = \"chromiumoxide\", version = \"0.9.1\", features = [\"rustls\"] }\n"
            .parse()
            .expect("the table parses");
    assert_eq!(
        chromiumoxide_breaks(
            "fleet-server",
            "[dev-dependencies]\nchromiumoxide.workspace = true\n",
            &inherited
        ),
        Vec::<String>::new()
    );
    assert_eq!(
        chromiumoxide_breaks(
            "fleet-agent",
            "[dev-dependencies]\nchromiumoxide.workspace = true\n",
            &inherited
        ),
        ["crates/fleet-agent/Cargo.toml: [dev-dependencies] names chromiumoxide"]
    );
    assert_eq!(
        chromiumoxide_breaks(
            "fleet-server",
            "[dependencies]\nchromiumoxide = \"0.9.1\"\n\
             [target.'cfg(unix)'.dev-dependencies]\ncdp.workspace = true\n",
            &inherited
        ),
        [
            "crates/fleet-server/Cargo.toml: [dependencies] names chromiumoxide",
            "crates/fleet-server/Cargo.toml: [dependencies] takes chromiumoxide with its default \
             features",
            "crates/fleet-server/Cargo.toml: [target.cfg(unix).dev-dependencies] names chromiumoxide",
            "crates/fleet-server/Cargo.toml: [target.cfg(unix).dev-dependencies] takes \
             chromiumoxide with its default features",
            "crates/fleet-server/Cargo.toml: [target.cfg(unix).dev-dependencies] turns on \
             chromiumoxide's rustls",
        ]
    );
    assert_eq!(
        chromiumoxide_breaks(
            "fleet-server",
            "[dev-dependencies]\n\
             chromiumoxide = { workspace = true, features = [\"fetcher\"] }\n",
            &inherited
        ),
        ["crates/fleet-server/Cargo.toml: [dev-dependencies] turns on chromiumoxide's fetcher"]
    );
    let defaults: toml::Table = "chromiumoxide = \"0.9.1\"\n"
        .parse()
        .expect("the table parses");
    assert_eq!(
        chromiumoxide_breaks(
            "fleet-server",
            "[dev-dependencies]\n\
             chromiumoxide = { workspace = true, default-features = false }\n",
            &defaults
        ),
        [
            "crates/fleet-server/Cargo.toml: [dev-dependencies] takes chromiumoxide with its default \
             features"
        ]
    );
}

/// The rules take `hivevm-tls` as a neutral crate: a `pub use` or a `pub type` of one of its items
/// is a re-export, and its code may name `hivevm-pki` and no other workspace crate
/// (DEV-communication-libraries-count-senders §10, DEV-client-server-own-repositories §8). A path
/// into its
/// root
/// leaves the core, since that root is an adapter: the `provider` case alone decides that rule, as
/// `client::ClientTls` names the adapter `client` and left the core before it.
/// `hivevm_opamp::BASELINE` and `hivevm_pki::name_hash` show that a root of role Root or Core still
/// does not.
#[test]
fn hivevm_tls_is_held_as_a_neutral_crate_whose_root_is_an_adapter() {
    let src = "pub use hivevm_tls::client::ClientTls;\nuse hivevm_tls::Identity;\n\
               pub type Tls = hivevm_tls::client::ClientTls;\n";
    assert_eq!(
        neutral_reexports(src),
        [
            "1: re-exports hivevm_tls::client::ClientTls",
            "3: re-exports hivevm_tls::client::ClientTls",
        ]
    );
    let shipped = "pub fn f() { hivevm_pki::ml_dsa::verify(); fleet_protocol::package::pair(); }\n";
    assert_eq!(
        names_of_this_project(shipped, &["hivevm_pki"]),
        ["1: names fleet_protocol::package::pair"]
    );
    let path = |p: &str| p.split("::").map(str::to_owned).collect::<Vec<_>>();
    assert!(leaves_the_core("hivevm-tls", &path("provider")));
    assert!(leaves_the_core("hivevm-tls", &path("client::ClientTls")));
    assert!(!leaves_the_core("hivevm-opamp", &path("BASELINE")));
    assert!(!leaves_the_core("hivevm-pki", &path("name_hash")));
}

/// The rules take `hivevm-transport` as a neutral crate (DEV-client-server-own-repositories §8,
/// DEV-client-server-own-repositories §9): a `pub use` or a `pub type` of one of its items is a
/// re-export;
/// its manifest may name `hivevm-tls` and no other workspace crate, `hivevm-opamp` the two and no
/// other; and its shipped code may name no workspace crate but the other neutral ones, so a path
/// into `hivevm-opamp` is found. A path into its module `loopback` stays in the core, as a path
/// into `hivevm_opamp::endpoint` did.
#[test]
fn hivevm_transport_is_held_as_a_neutral_crate() {
    let src = "pub use hivevm_transport::loopback::check_url;\n\
               use hivevm_transport::loopback::is_plaintext;\n\
               pub type Rule = hivevm_transport::loopback::Rule;\n";
    assert_eq!(
        neutral_reexports(src),
        [
            "1: re-exports hivevm_transport::loopback::check_url",
            "3: re-exports hivevm_transport::loopback::Rule",
        ]
    );
    let workspace: BTreeSet<String> = [
        "hivevm-tls",
        "hivevm-transport",
        "hivevm-opamp",
        "fleet-core",
    ]
    .map(String::from)
    .into();
    let manifest =
        "[dependencies]\nhivevm-tls = { path = \"a\" }\nhivevm-opamp = { path = \"b\" }\n";
    assert_eq!(
        edges_breaking(
            "hivevm-transport",
            manifest,
            &workspace,
            &toml::Table::new(),
            &["hivevm-tls"]
        ),
        ["crates/hivevm-transport/Cargo.toml: [dependencies] names hivevm-opamp"]
    );
    let manifest = "[dependencies]\nhivevm-tls = { path = \"a\" }\n\
                    hivevm-transport = { path = \"b\" }\nfleet-core = { path = \"c\" }\n";
    assert_eq!(
        edges_breaking(
            "hivevm-opamp",
            manifest,
            &workspace,
            &toml::Table::new(),
            &["hivevm-tls", "hivevm-transport"]
        ),
        ["crates/hivevm-opamp/Cargo.toml: [dependencies] names fleet-core"]
    );
    let shipped = "pub fn f() { hivevm_tls::provider(); hivevm_opamp::endpoint::OPAMP_PATH; }\n";
    assert_eq!(
        names_of_this_project(shipped, &["hivevm_pki", "hivevm_tls"]),
        ["1: names hivevm_opamp::endpoint::OPAMP_PATH"]
    );
    let path = |p: &str| p.split("::").map(str::to_owned).collect::<Vec<_>>();
    assert!(!leaves_the_core(
        "hivevm-transport",
        &path("loopback::check_url")
    ));
}

/// Every literal and doc comment of the shipped code `src` that names this project, and every
/// path into a workspace crate that `may_name` does not hold, by its line.
fn names_of_this_project(src: &str, may_name: &[&str]) -> Vec<String> {
    fn literals(stream: TokenStream, out: &mut Vec<(String, usize)>) {
        for tree in stream {
            match tree {
                TokenTree::Literal(literal) => {
                    out.push((literal.to_string(), literal.span().start().line));
                }
                TokenTree::Group(group) => literals(group.stream(), out),
                _ => {}
            }
        }
    }
    let file = source::shipped(src).expect("the source parses");
    let mut texts = Vec::new();
    literals(file.to_token_stream(), &mut texts);
    let mut found: Vec<(usize, String)> = texts
        .into_iter()
        .filter_map(|(text, line)| {
            let lower = text.to_lowercase();
            PROJECT_NAMES
                .iter()
                .find(|name| lower.contains(*name))
                .map(|name| (line, format!("names {name}")))
        })
        .collect();
    let crates: Vec<String> = ROLES.iter().map(|(k, _)| k.replace('-', "_")).collect();
    for Named { segments, line, .. } in paths(&tokenize(src)) {
        let Some(root) = segments.first() else {
            continue;
        };
        if crates.contains(root) && !may_name.contains(&root.as_str()) {
            found.push((line, format!("names {}", segments.join("::"))));
        }
    }
    found.sort();
    found
        .into_iter()
        .map(|(line, why)| format!("{line}: {why}"))
        .collect()
}

/// The shipped code of the neutral crates names no URI of this project, not its name and no
/// workspace crate but each other (DEV-client-server-own-repositories §9).
/// Verifies: DEV-client-server-own-repositories, Q-8
#[test]
fn the_neutral_crates_name_nothing_of_this_project() {
    let mut found = Vec::new();
    for &(name, krate) in NEUTRAL_CRATES {
        let may_name: Vec<&str> = NEUTRAL_CRATES
            .iter()
            .map(|(other, _)| *other)
            .filter(|other| *other != name)
            .collect();
        let src = crates_dir().join(krate).join("src");
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        files.sort();
        assert!(!files.is_empty(), "{krate} has shipped code");
        for file in files {
            let shown = file
                .strip_prefix(crates_dir())
                .unwrap()
                .display()
                .to_string();
            found.extend(
                names_of_this_project(&fs::read_to_string(&file).unwrap(), &may_name)
                    .into_iter()
                    .map(|why| format!("{shown}:{why}")),
            );
        }
    }
    assert!(
        found.is_empty(),
        "a neutral crate names this project: {found:#?}"
    );
}

/// The version grammar and the platform names have left `fleet-core` for `hivevm-release`, and the
/// baked version for each program: it has no `version` and no `platform`, no build script stamps
/// it, and its root re-exports neither (DEV-client-server-own-repositories §10, §17;
/// OPS-each-program-stamps-its-version §15).
/// Verifies: DEV-client-server-own-repositories, OPS-each-program-stamps-its-version
#[test]
fn fleet_core_keeps_no_version_and_no_build_script() {
    let dir = crates_dir().join("fleet-core");
    let src = dir.join("src");
    for gone in ["platform.rs", "platform", "version.rs", "version"] {
        assert!(!src.join(gone).exists(), "fleet-core still has {gone}");
    }
    assert!(
        !dir.join("build.rs").exists(),
        "fleet-core still has a build script"
    );
    let root = fs::read_to_string(src.join("lib.rs")).unwrap();
    assert!(
        !root.contains("hivevm_release") && !root.contains("mod platform"),
        "fleet-core's root names hivevm_release or platform"
    );
}

/// The neutrality check finds this project's URI in a literal, its name in a doc comment, and a
/// path into a workspace crate, and passes a crate the caller may name, the protocol's own name and
/// test code.
#[test]
fn the_neutrality_check_finds_a_uri_a_name_and_a_path() {
    let src = r#"//! Reads a certificate of the OpAMP protocol.
use fleet_protocol::package;
pub const PREFIX: &str = "urn:opamp-fleet:host:";
/// Made for Opamp-Fleet.
pub fn f() { hivevm_opamp::tls::provider(); hivevm_tls::provider(); }
#[cfg(test)]
mod tests { const T: &str = "urn:opamp-fleet:x"; use fleet_core::csr; }
"#;
    assert_eq!(
        names_of_this_project(src, &["hivevm_tls"]),
        [
            "2: names fleet_protocol::package",
            "3: names urn:opamp-fleet:",
            "4: names opamp-fleet",
            "5: names hivevm_opamp::tls::provider",
        ]
    );
}

/// The crates of the workspace, by directory under `crates/`, with their manifests, as the
/// workspace's manifest lists them.
fn members() -> Vec<(String, toml::Table)> {
    let root = read_manifest(crates_dir().join("../Cargo.toml"));
    root["workspace"]["members"]
        .as_array()
        .expect("the workspace lists its members")
        .iter()
        .map(|member| {
            let dir = member
                .as_str()
                .and_then(|m| m.strip_prefix("crates/"))
                .unwrap_or_else(|| panic!("member {member} is not under crates/"))
                .to_owned();
            let manifest = read_manifest(crates_dir().join(&dir).join("Cargo.toml"));
            (dir, manifest)
        })
        .collect()
}

/// The libraries held to the neutral surface, by crate directory: every `hivevm-` crate of the
/// workspace (DEV-client-server-own-repositories §8, DEV-client-server-own-repositories §9).
fn libraries() -> Vec<String> {
    let libraries: Vec<String> = members()
        .into_iter()
        .map(|(dir, _)| dir)
        .filter(|dir| dir.starts_with("hivevm-"))
        .collect();
    assert!(!libraries.is_empty(), "the workspace has libraries");
    libraries
}

/// The libraries of this project, which publish and have a version of their own
/// (DEV-client-server-own-repositories §1). They may name this project, and clause 11 binds them
/// as it binds the `hivevm-` crates.
const PROJECT_LIBRARIES: &[&str] = &["fleet-protocol"];

/// The libraries held to the error types and the re-exports, by crate directory: the `hivevm-`
/// crates and [`PROJECT_LIBRARIES`] (DEV-client-server-own-repositories §8,
/// DEV-client-server-own-repositories §11).
fn typed_libraries() -> Vec<String> {
    let mut libraries = libraries();
    libraries.extend(PROJECT_LIBRARIES.iter().map(|name| (*name).to_owned()));
    libraries
}

/// The programs and this project's shared crate, which publish nothing
/// (DEV-client-server-own-repositories §1, DEV-client-server-own-repositories §3).
const APPLICATION_CRATES: &[&str] = &[
    "fleet-core",
    "fleet-server",
    "fleet-server-ha",
    "fleet-agent",
    "fleet-tools",
];

/// The library that keeps its own version, the Baseline's (DEV-client-server-own-repositories §1).
const OWN_VERSION: &str = "hivevm-opamp";

/// What breaks the list of libraries and their versions among `members`, by crate: a crate that
/// is neither a `hivevm-` library, one of [`PROJECT_LIBRARIES`] nor one of [`APPLICATION_CRATES`],
/// a library that does not publish, a `hivevm-` library that does not take the workspace's version
/// (but [`OWN_VERSION`]), one of [`PROJECT_LIBRARIES`] that takes it, and an application crate
/// that publishes. `workspace_publish` is what `publish.workspace = true` resolves to.
fn crate_list_faults(members: &[(String, toml::Table)], workspace_publish: bool) -> Vec<String> {
    let mut faults = Vec::new();
    for (dir, manifest) in members {
        let package = manifest["package"].as_table().expect("a [package] table");
        let name = package["name"].as_str().expect("a name");
        let inherits = |key: &str| {
            package
                .get(key)
                .and_then(toml::Value::as_table)
                .and_then(|t| t.get("workspace"))
                .and_then(toml::Value::as_bool)
                == Some(true)
        };
        let publishes = match package.get("publish") {
            Some(toml::Value::Boolean(publish)) => *publish,
            _ if inherits("publish") => workspace_publish,
            _ => true,
        };
        if name != dir {
            faults.push(format!("crates/{dir}: is named {name}"));
        }
        if name.starts_with("hivevm-") {
            if !publishes {
                faults.push(format!("{name}: a library that does not publish"));
            }
            if name != OWN_VERSION && !inherits("version") {
                faults.push(format!("{name}: a library without the workspace's version"));
            }
        } else if PROJECT_LIBRARIES.contains(&name) {
            if !publishes {
                faults.push(format!("{name}: a library that does not publish"));
            }
            if inherits("version") || !package.contains_key("version") {
                faults.push(format!("{name}: a library without a version of its own"));
            }
        } else if APPLICATION_CRATES.contains(&name) {
            if publishes {
                faults.push(format!("{name}: an application crate that publishes"));
            }
        } else {
            faults.push(format!(
                "{name}: neither a hivevm- library nor one of {PROJECT_LIBRARIES:?} or \
                 {APPLICATION_CRATES:?}"
            ));
        }
    }
    faults
}

/// Every crate of the workspace is a library named `hivevm-*` that publishes, `fleet-protocol`,
/// which publishes with a version of its own, or one of `fleet-core`, `fleet-server`,
/// `fleet-agent` and `fleet-tools`, which publish nothing; and every `hivevm-` library but
/// `hivevm-opamp` takes the workspace's version (DEV-client-server-own-repositories §1,
/// DEV-client-server-own-repositories §2, DEV-client-server-own-repositories §3).
/// Verifies: DEV-client-server-own-repositories, Q-8
#[test]
fn every_crate_is_a_library_or_an_application_crate() {
    let root = read_manifest(crates_dir().join("../Cargo.toml"));
    let workspace_publish = root["workspace"]["package"]
        .get("publish")
        .and_then(toml::Value::as_bool)
        .unwrap_or(true);
    let faults = crate_list_faults(&members(), workspace_publish);
    assert!(faults.is_empty(), "the list of crates breaks: {faults:#?}");
}

/// The check of the list finds a crate of no kind, a library that does not publish or has a
/// version of its own, this project's library that takes the workspace's, and an application
/// crate that publishes; it passes `hivevm-opamp`'s own version and `fleet-protocol`'s.
/// Verifies: DEV-client-server-own-repositories
#[test]
fn the_crate_list_check_finds_each_fault() {
    let manifest = |text: &str| -> (String, toml::Table) {
        let table: toml::Table = text.parse().expect("toml");
        let name = table["package"]["name"].as_str().unwrap().to_owned();
        (name, table)
    };
    let members = [
        manifest("[package]\nname = \"fleet-extra\"\npublish.workspace = true"),
        manifest("[package]\nname = \"hivevm-a\"\nversion.workspace = true\npublish = false"),
        manifest("[package]\nname = \"hivevm-b\"\nversion = \"1.0.0\"\npublish = true"),
        manifest("[package]\nname = \"hivevm-opamp\"\nversion = \"0.20.0\"\npublish = true"),
        manifest("[package]\nname = \"fleet-core\"\npublish = true"),
        manifest("[package]\nname = \"fleet-agent\"\npublish.workspace = true"),
        manifest("[package]\nname = \"fleet-protocol\"\nversion.workspace = true\npublish = false"),
        manifest("[package]\nname = \"fleet-protocol\"\nversion = \"0.1.0\"\npublish = true"),
    ];
    assert_eq!(
        crate_list_faults(&members, false),
        [
            "fleet-extra: neither a hivevm- library nor one of [\"fleet-protocol\"] or \
             [\"fleet-core\", \"fleet-server\", \"fleet-server-ha\", \"fleet-agent\", \
             \"fleet-tools\"]",
            "hivevm-a: a library that does not publish",
            "hivevm-b: a library without the workspace's version",
            "fleet-core: an application crate that publishes",
            "fleet-protocol: a library that does not publish",
            "fleet-protocol: a library without a version of its own",
        ]
    );
}

/// The categories of the record's identifiers, as the names of the files in `docs/adr/` spell
/// them: `DEV` of `DEV-client-server-own-repositories.md`.
fn adr_categories() -> BTreeSet<String> {
    let dir = crates_dir().join("../docs/adr");
    fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            let (category, _) = name.split_once('-')?;
            (!category.is_empty() && category.chars().all(|c| c.is_ascii_uppercase()))
                .then(|| category.to_owned())
        })
        .collect()
}

/// This project's roles as its documents write them: capitalised, after the article. In lower
/// case the words are generic, a server or a client of the protocol, and stand.
const PROJECT_ROLES: &[&str] = &["Server", "Client"];

/// The first of [`PROJECT_ROLES`] `text` names as this project writes it: `the Server`,
/// `The Client`, `the Servers`, `the Client's`, a whole word after the article. A code span or a
/// link, as `` the `Client` ``, names a type, not the role; a quotation,
/// `*"the Server MUST …"*`, is the protocol's words, not this project's.
fn role_in(text: &str) -> Option<String> {
    // Every other piece between straight double quotes is quoted.
    let unquoted: String = text.split('"').step_by(2).collect::<Vec<_>>().join(" ");
    let words: Vec<&str> = unquoted.split_whitespace().collect();
    words.windows(2).find_map(|pair| {
        let shown = pair[1].trim_end_matches(|c: char| ".,;:!?)*".contains(c));
        let word = shown
            .strip_suffix("'s")
            .or_else(|| shown.strip_suffix('s'))
            .unwrap_or(shown);
        (matches!(pair[0], "the" | "The") && PROJECT_ROLES.contains(&word))
            .then(|| format!("{} {shown}", pair[0]))
    })
}

/// What `text` names of this project that a library's documentation must not: an identifier of
/// the record, a link into `docs/`, this project's name, one of its configuration files or one of
/// its roles.
fn record_named_in(text: &str, categories: &BTreeSet<String>) -> Option<String> {
    let lower = text.to_lowercase();
    if let Some(name) = PROJECT_NAMES.iter().find(|name| lower.contains(*name)) {
        return Some(format!("names {name}"));
    }
    if let Some(role) = role_in(text) {
        return Some(format!("names the role {role:?}"));
    }
    for file in ["server.toml", "supervisor.toml", "docs/"] {
        if text.contains(file) {
            return Some(format!("names {file}"));
        }
    }
    if let Some(key) = configuration_key_in(text) {
        return Some(format!("names {key}"));
    }
    // An identifier is a category, a hyphen and a slug of at least two lowercase words.
    let words: Vec<&str> = text
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .collect();
    words.into_iter().find_map(|word| {
        let (category, slug) = word.split_once('-')?;
        let slug_words: Vec<&str> = slug.split('-').collect();
        (categories.contains(category)
            && slug_words.len() >= 2
            && slug_words.iter().all(|w| {
                !w.is_empty()
                    && w.chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            }))
        .then(|| format!("names {word}"))
    })
}

/// The first configuration key `text` names in the form a TOML file writes it, `[table] key`: a
/// table and a key of lowercase words. A link of rustdoc, `[`Item`]`, is no table.
fn configuration_key_in(text: &str) -> Option<String> {
    let word = |s: &str| {
        let end = s
            .find(|c: char| !(c.is_ascii_lowercase() || c == '_' || c == '.'))
            .unwrap_or(s.len());
        (end > 0 && s.starts_with(|c: char| c.is_ascii_lowercase())).then(|| s[..end].to_owned())
    };
    text.match_indices('[').find_map(|(at, _)| {
        let rest = &text[at + 1..];
        let table = word(rest)?;
        let after = rest[table.len()..].strip_prefix("] ")?;
        let key = word(after)?;
        Some(format!("[{table}] {key}"))
    })
}

/// Every doc comment of the shipped code `src` that names the record or this project, by its
/// line. A `//` comment is no doc comment, so a citation there stands.
fn record_in_docs(src: &str, categories: &BTreeSet<String>) -> Vec<String> {
    fn docs(stream: TokenStream, out: &mut Vec<(String, usize)>) {
        let trees: Vec<TokenTree> = stream.into_iter().collect();
        for (i, tree) in trees.iter().enumerate() {
            match tree {
                TokenTree::Ident(ident) if ident == "doc" => {
                    if let (Some(TokenTree::Punct(eq)), Some(TokenTree::Literal(text))) =
                        (trees.get(i + 1), trees.get(i + 2))
                    {
                        if eq.as_char() == '=' {
                            // The comment's own text, its quotes unescaped.
                            let shown = text.to_string();
                            let value = syn::parse_str::<syn::LitStr>(&shown)
                                .map_or(shown, |literal| literal.value());
                            out.push((value, text.span().start().line));
                        }
                    }
                }
                TokenTree::Group(group) => docs(group.stream(), out),
                _ => {}
            }
        }
    }
    let file = source::shipped(src).expect("the source parses");
    let mut texts = Vec::new();
    docs(file.to_token_stream(), &mut texts);
    // A quotation may run over the lines of one comment: a line that follows one that left it
    // open is read from inside it.
    let mut open: Option<usize> = None;
    texts
        .into_iter()
        .filter_map(|(text, line)| {
            let inside = open.is_some_and(|last| last + 1 == line);
            let quotes = text.matches('"').count() % 2 == 1;
            open = (inside != quotes).then_some(line);
            let text = if inside { format!("\"{text}") } else { text };
            record_named_in(&text, categories).map(|why| format!("{line}: {why}"))
        })
        .collect()
}

/// Every `pub fn` of the shipped code `src`, a method of a `pub trait` included, whose error is not
/// a type of its crate: a `String`, a `Box<dyn …>` or the standard library's `io::Error`,
/// `io::Result` included, by the line of its name. A `Result<T>` takes its error from the alias
/// `type Result<T> = …` the file declares.
fn foreign_errors(src: &str) -> Vec<String> {
    struct Fns {
        /// The error of the file's own `type Result<T> = …`, as tokens without spaces.
        alias: Option<String>,
        found: Vec<String>,
    }
    impl Fns {
        fn check(&mut self, vis: &syn::Visibility, sig: &syn::Signature) {
            if !matches!(vis, syn::Visibility::Public(_)) {
                return;
            }
            let syn::ReturnType::Type(_, ty) = &sig.output else {
                return;
            };
            let syn::Type::Path(path) = ty.as_ref() else {
                return;
            };
            let Some(last) = path.path.segments.last() else {
                return;
            };
            let syn::PathArguments::AngleBracketed(args) = &last.arguments else {
                return;
            };
            if last.ident != "Result" {
                return;
            }
            let module: Vec<String> = path
                .path
                .segments
                .iter()
                .rev()
                .skip(1)
                .map(|segment| segment.ident.to_string())
                .collect();
            let shown = if module.first().is_some_and(|m| m == "io") {
                "io::Result".to_owned()
            } else if let Some(syn::GenericArgument::Type(error)) = args.args.iter().nth(1) {
                spelled(error)
            } else if let (true, Some(alias)) = (module.is_empty(), &self.alias) {
                alias.clone()
            } else {
                return;
            };
            if shown == "String"
                || shown.starts_with("Box<dyn")
                || shown == "io::Result"
                || shown == "io::Error"
                || shown == "std::io::Error"
            {
                self.found.push(format!(
                    "{}: pub fn {} returns {shown} as its error",
                    sig.ident.span().start().line,
                    sig.ident
                ));
            }
        }
    }
    impl<'ast> syn::visit::Visit<'ast> for Fns {
        fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
            self.check(&item.vis, &item.sig);
            syn::visit::visit_item_fn(self, item);
        }
        fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
            self.check(&item.vis, &item.sig);
            syn::visit::visit_impl_item_fn(self, item);
        }
        fn visit_item_trait(&mut self, item: &'ast syn::ItemTrait) {
            for inner in &item.items {
                if let syn::TraitItem::Fn(method) = inner {
                    self.check(&item.vis, &method.sig);
                }
            }
            syn::visit::visit_item_trait(self, item);
        }
    }
    /// The type `ty` as tokens without spaces: `Box<dynstd::error::Error>`.
    fn spelled(ty: &syn::Type) -> String {
        let mut shown = String::new();
        source::spaced(ty.to_token_stream(), &mut shown);
        shown.split_whitespace().collect()
    }
    let file = source::shipped(src).expect("the source parses");
    // The error of `type Result<T> = …Result<T, E>`, where the file declares it.
    let alias = file.items.iter().find_map(|item| {
        let syn::Item::Type(alias) = item else {
            return None;
        };
        let syn::Type::Path(path) = alias.ty.as_ref() else {
            return None;
        };
        let last = path.path.segments.last()?;
        let syn::PathArguments::AngleBracketed(args) = &last.arguments else {
            return None;
        };
        match args.args.iter().nth(1) {
            Some(syn::GenericArgument::Type(error))
                if alias.ident == "Result" && last.ident == "Result" =>
            {
                Some(spelled(error))
            }
            _ => None,
        }
    });
    let mut found = Fns {
        alias,
        found: Vec::new(),
    };
    syn::visit::Visit::visit_file(&mut found, &file);
    found.found
}

/// The source files and the `README.md` of the library in `crates/<krate>`.
fn library_files(krate: &str) -> (Vec<PathBuf>, PathBuf) {
    let mut files = Vec::new();
    rust_files(&crates_dir().join(krate).join("src"), &mut files);
    files.sort();
    assert!(!files.is_empty(), "{krate} has shipped code");
    (files, crates_dir().join(krate).join("README.md"))
}

/// A library's rustdoc and `README.md` explain it without this project's record: no doc comment
/// of its shipped code and no line of its `README.md` names an identifier of the record, a link
/// into `docs/`, this project's name, `server.toml` or `supervisor.toml`, or a role of this
/// project, "the Server" or "the Client". Why the library chose
/// something stays in a `//` comment beside the item (DEV-client-server-own-repositories §9).
/// Verifies: DEV-client-server-own-repositories, Q-8
#[test]
fn a_library_documents_itself_without_this_project() {
    let categories = adr_categories();
    let mut found = Vec::new();
    for krate in &libraries() {
        let (files, readme) = library_files(krate);
        for file in files {
            let shown = file
                .strip_prefix(crates_dir())
                .unwrap()
                .display()
                .to_string();
            found.extend(
                record_in_docs(&fs::read_to_string(&file).unwrap(), &categories)
                    .into_iter()
                    .map(|why| format!("{shown}:{why}")),
            );
        }
        let text = fs::read_to_string(&readme)
            .unwrap_or_else(|e| panic!("read {}: {e}", readme.display()));
        for (n, line) in text.lines().enumerate() {
            if let Some(why) = record_named_in(line, &categories) {
                found.push(format!("{krate}/README.md:{}: {why}", n + 1));
            }
        }
    }
    assert!(
        found.is_empty(),
        "a library's documentation names this project: {found:#?}"
    );
}

/// No `pub fn` of a library returns a `String` or a `Box<dyn …>` as its error: each returns an
/// error type of its own crate, which a caller can match (DEV-client-server-own-repositories §11).
/// Verifies: DEV-client-server-own-repositories, Q-8
#[test]
fn a_library_returns_errors_of_its_own_types() {
    let mut found = Vec::new();
    for krate in &typed_libraries() {
        let (files, _) = library_files(krate);
        for file in files {
            let shown = file
                .strip_prefix(crates_dir())
                .unwrap()
                .display()
                .to_string();
            found.extend(
                foreign_errors(&fs::read_to_string(&file).unwrap())
                    .into_iter()
                    .map(|why| format!("{shown}:{why}")),
            );
        }
    }
    assert!(
        found.is_empty(),
        "a library returns an untyped error: {found:#?}"
    );
}

/// Every message of an error type of the shipped code `src`, a `thiserror` `#[error("…")]` on a
/// variant or on a struct, that prints a field holding the error's cause, by the line of the
/// attribute: a field marked `#[source]` or `#[from]`, or one named `source`. A message that is
/// `transparent` prints nothing of its own.
fn printed_sources(src: &str) -> Vec<String> {
    /// The names a message gives the sources among `fields`: `0`, `1`, … or the field's name.
    fn sources(fields: &syn::Fields) -> BTreeSet<String> {
        fields
            .iter()
            .enumerate()
            .filter(|(_, field)| {
                field
                    .attrs
                    .iter()
                    .any(|attr| attr.path().is_ident("source") || attr.path().is_ident("from"))
                    || field.ident.as_ref().is_some_and(|name| name == "source")
            })
            .map(|(n, field)| {
                field
                    .ident
                    .as_ref()
                    .map_or_else(|| n.to_string(), ToString::to_string)
            })
            .collect()
    }
    /// The names `{name}`, `{0:?}` and `.name` of `attr`'s format string and arguments.
    fn printed(attr: &syn::Attribute) -> Option<(usize, BTreeSet<String>)> {
        let syn::Meta::List(list) = &attr.meta else {
            return None;
        };
        let mut tokens = list.tokens.clone().into_iter().peekable();
        let first = tokens.next()?;
        let TokenTree::Literal(literal) = &first else {
            return None;
        };
        let line = literal.span().start().line;
        let Ok(syn::Lit::Str(format)) = syn::parse_str::<syn::Lit>(&literal.to_string()) else {
            return None;
        };
        let mut names = BTreeSet::new();
        let format = format.value().replace("{{", "").replace("}}", "");
        for piece in format.split('{').skip(1) {
            let inner = piece.split('}').next().unwrap_or_default();
            let name = inner.split(':').next().unwrap_or_default().trim();
            names.insert(name.to_owned());
        }
        // `.0` or `.source` among the arguments after the string.
        let mut previous_dot = false;
        let mut rest = TokenStream::new();
        rest.extend(tokens);
        let mut flat = Vec::new();
        fn flatten(stream: TokenStream, out: &mut Vec<TokenTree>) {
            for tree in stream {
                match tree {
                    TokenTree::Group(group) => flatten(group.stream(), out),
                    other => out.push(other),
                }
            }
        }
        flatten(rest, &mut flat);
        for tree in flat {
            match &tree {
                TokenTree::Punct(punct) if punct.as_char() == '.' => {
                    previous_dot = true;
                    continue;
                }
                TokenTree::Ident(ident) if previous_dot => {
                    names.insert(ident.to_string());
                }
                TokenTree::Literal(literal) if previous_dot => {
                    names.insert(literal.to_string());
                }
                _ => {}
            }
            previous_dot = false;
        }
        Some((line, names))
    }
    fn check(attrs: &[syn::Attribute], fields: &syn::Fields, found: &mut Vec<String>) {
        let sources = sources(fields);
        for attr in attrs.iter().filter(|attr| attr.path().is_ident("error")) {
            if let Some((line, names)) = printed(attr) {
                for source in names.intersection(&sources) {
                    found.push(format!("{line}: the message prints its source {source}"));
                }
            }
        }
    }
    let file = source::shipped(src).expect("the source parses");
    let mut found = Vec::new();
    struct Errors<'f>(&'f mut Vec<String>);
    impl<'ast> syn::visit::Visit<'ast> for Errors<'_> {
        fn visit_item_enum(&mut self, item: &'ast syn::ItemEnum) {
            for variant in &item.variants {
                check(&variant.attrs, &variant.fields, self.0);
            }
            syn::visit::visit_item_enum(self, item);
        }
        fn visit_item_struct(&mut self, item: &'ast syn::ItemStruct) {
            check(&item.attrs, &item.fields, self.0);
            syn::visit::visit_item_struct(self, item);
        }
    }
    syn::visit::Visit::visit_file(&mut Errors(&mut found), &file);
    found
}

/// No message of a library's error prints the cause it carries as its source: the cause stands
/// once in the chain, where `source()` gives it, and a caller that prints the chain shows it once.
/// A variant with no words of its own is `#[error(transparent)]`.
/// Verifies: DEV-client-server-own-repositories
#[test]
fn a_library_error_leaves_its_cause_to_the_source() {
    let mut found = Vec::new();
    for krate in &typed_libraries() {
        let (files, _) = library_files(krate);
        for file in files {
            let shown = file
                .strip_prefix(crates_dir())
                .unwrap()
                .display()
                .to_string();
            found.extend(
                printed_sources(&fs::read_to_string(&file).unwrap())
                    .into_iter()
                    .map(|why| format!("{shown}:{why}")),
            );
        }
    }
    assert!(
        found.is_empty(),
        "a library's error prints its cause twice: {found:#?}"
    );
}

/// The check of the messages finds a source printed by position, by name, with a format spec and
/// as an argument, on a variant and on a struct; it passes a message that leaves the source out,
/// a transparent one, a field that is no source, and an escaped brace.
/// Verifies: DEV-client-server-own-repositories
#[test]
fn the_message_check_finds_a_printed_source() {
    let src = r#"#[derive(Debug, thiserror::Error)]
pub enum E {
    #[error("cannot read: {0}")]
    A(#[source] std::io::Error),
    #[error("cannot read {path}: {error:?}")]
    B { path: String, #[source] error: std::io::Error },
    #[error("cannot read {}", .source)]
    C { source: std::io::Error },
    #[error("cannot read {0}")]
    D(String, #[from] std::io::Error),
    #[error("cannot read {0}")]
    F(String, #[source] std::io::Error),
    #[error(transparent)]
    G(#[from] std::fmt::Error),
    #[error("{{0}} is {0}")]
    H(usize),
}
#[derive(Debug, thiserror::Error)]
#[error("cannot parse: {0}")]
pub struct S(#[source] std::num::ParseIntError);
"#;
    assert_eq!(
        printed_sources(src),
        [
            "3: the message prints its source 0",
            "5: the message prints its source error",
            "7: the message prints its source source",
            "19: the message prints its source 0",
        ]
    );
}

/// The crates that print a library's error with its causes, each with the file of its
/// `leaves_cause`: `fleet-core`, which prints `hivevm-pki`'s, and the programs, whose lists
/// take `fleet-core`'s in too (DEV-client-server-own-repositories §11).
const CAUSE_PRINTERS: &[(&str, &str)] = &[
    ("fleet-core", "fleet-core/src/error.rs"),
    ("fleet-agent", "fleet-agent/src/error.rs"),
    ("fleet-server", "fleet-server/src/trust/error.rs"),
    ("fleet-tools", "fleet-tools/src/error.rs"),
];

/// Whether the `#[cfg]` among `attrs` holds for a build with `features` on: a feature holds when
/// it is on, `test` never in shipped code, and a platform always, since a type of either
/// platform reaches a program built for it.
fn cfg_holds(attrs: &[syn::Attribute], features: &BTreeSet<String>) -> bool {
    fn holds(meta: &syn::Meta, features: &BTreeSet<String>) -> bool {
        match meta {
            syn::Meta::NameValue(pair) if pair.path.is_ident("feature") => match &pair.value {
                syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(name),
                    ..
                }) => features.contains(&name.value()),
                _ => true,
            },
            syn::Meta::List(list) => {
                let nested = list
                    .parse_args_with(
                        syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
                    )
                    .unwrap_or_default();
                if list.path.is_ident("all") {
                    nested.iter().all(|meta| holds(meta, features))
                } else if list.path.is_ident("any") {
                    nested.iter().any(|meta| holds(meta, features))
                } else if list.path.is_ident("not") {
                    // `not` of a platform holds on the other platforms, so only a feature flips.
                    !nested.iter().any(names_feature)
                        || !nested.iter().all(|meta| holds(meta, features))
                } else {
                    true
                }
            }
            syn::Meta::Path(path) => !path.is_ident("test"),
            syn::Meta::NameValue(_) => true,
        }
    }
    fn names_feature(meta: &syn::Meta) -> bool {
        match meta {
            syn::Meta::NameValue(pair) => pair.path.is_ident("feature"),
            syn::Meta::List(list) => list
                .parse_args_with(
                    syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
                )
                .is_ok_and(|nested| nested.iter().any(names_feature)),
            syn::Meta::Path(_) => false,
        }
    }
    attrs
        .iter()
        .filter(|attr| attr.path().is_ident("cfg"))
        .all(|attr| {
            attr.parse_args::<syn::Meta>()
                .is_ok_and(|meta| holds(&meta, features))
        })
}

/// The modules the shipped code `src` of module `module` declares under a `#[cfg]` that does not
/// hold for `features`, by their paths in the crate.
fn modules_left_out(src: &str, module: &str, features: &BTreeSet<String>) -> Vec<String> {
    struct Out<'f> {
        features: &'f BTreeSet<String>,
        path: Vec<String>,
        found: Vec<String>,
    }
    impl<'ast> syn::visit::Visit<'ast> for Out<'_> {
        fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
            self.path.push(item.ident.to_string());
            if cfg_holds(&item.attrs, self.features) {
                syn::visit::visit_item_mod(self, item);
            } else {
                self.found.push(self.path.join("::"));
            }
            self.path.pop();
        }
    }
    let file = source::shipped(src).expect("the source parses");
    let mut out = Out {
        features,
        path: module
            .split("::")
            .filter(|part| !part.is_empty())
            .map(ToOwned::to_owned)
            .collect(),
        found: Vec::new(),
    };
    syn::visit::Visit::visit_file(&mut out, &file);
    out.found
}

/// The public error types of the shipped code `src`, built with `features` on, that leave a
/// cause to `source()`: a `thiserror` type with a variant or a struct that has a source and is
/// not `#[error(transparent)]`, and a type whose hand-written `Error` impl has a `source`.
fn errors_leaving_causes(src: &str, features: &BTreeSet<String>) -> BTreeSet<String> {
    fn leaves(attrs: &[syn::Attribute], fields: &syn::Fields) -> bool {
        let transparent = attrs.iter().any(|attr| {
            attr.path().is_ident("error")
                && attr
                    .parse_args::<syn::Ident>()
                    .is_ok_and(|ident| ident == "transparent")
        });
        let source = fields.iter().any(|field| {
            field
                .attrs
                .iter()
                .any(|attr| attr.path().is_ident("source") || attr.path().is_ident("from"))
                || field.ident.as_ref().is_some_and(|name| name == "source")
        });
        source && !transparent
    }
    struct Types<'f> {
        features: &'f BTreeSet<String>,
        public: BTreeSet<String>,
        leaving: BTreeSet<String>,
    }
    impl<'ast> syn::visit::Visit<'ast> for Types<'_> {
        fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
            if cfg_holds(&item.attrs, self.features) {
                syn::visit::visit_item_mod(self, item);
            }
        }
        fn visit_item_enum(&mut self, item: &'ast syn::ItemEnum) {
            if matches!(item.vis, syn::Visibility::Public(_))
                && cfg_holds(&item.attrs, self.features)
            {
                self.public.insert(item.ident.to_string());
                if item
                    .variants
                    .iter()
                    .any(|variant| leaves(&variant.attrs, &variant.fields))
                {
                    self.leaving.insert(item.ident.to_string());
                }
            }
        }
        fn visit_item_struct(&mut self, item: &'ast syn::ItemStruct) {
            if matches!(item.vis, syn::Visibility::Public(_))
                && cfg_holds(&item.attrs, self.features)
            {
                self.public.insert(item.ident.to_string());
                if leaves(&item.attrs, &item.fields) {
                    self.leaving.insert(item.ident.to_string());
                }
            }
        }
        fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
            let is_error = item
                .trait_
                .as_ref()
                .and_then(|(path, _)| path.segments.last())
                .is_some_and(|segment| segment.ident == "Error");
            let has_source = item
                .items
                .iter()
                .any(|member| matches!(member, syn::ImplItem::Fn(f) if f.sig.ident == "source"));
            if let (true, true, syn::Type::Path(ty)) = (is_error, has_source, &*item.self_ty) {
                if let Some(segment) = ty.path.segments.last() {
                    self.leaving.insert(segment.ident.to_string());
                }
            }
        }
    }
    let file = source::shipped(src).expect("the source parses");
    let mut types = Types {
        features,
        public: BTreeSet::new(),
        leaving: BTreeSet::new(),
    };
    syn::visit::Visit::visit_file(&mut types, &file);
    types.leaving.intersection(&types.public).cloned().collect()
}

/// The libraries a build of `krate` alone compiles, by crate directory, each with the features it
/// has on: those `krate` and `fleet-core` ask for, with each of their own features on, and those
/// each library asks of another, to the end. Cargo unifies features over what one build
/// compiles, so a program's list compiles only against these.
fn libraries_built_with(krate: &str) -> BTreeMap<String, BTreeSet<String>> {
    fn dependency_tables(manifest: &toml::Table) -> Vec<&toml::Table> {
        let mut tables: Vec<&toml::Table> = manifest
            .get("dependencies")
            .and_then(toml::Value::as_table)
            .into_iter()
            .collect();
        if let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) {
            tables.extend(
                targets
                    .values()
                    .filter_map(|target| target.get("dependencies"))
                    .filter_map(toml::Value::as_table),
            );
        }
        tables
    }
    /// The libraries `manifest` depends on, with the features it asks of each; an optional one
    /// only once a feature asks for it.
    fn asked(manifest: &toml::Table, inherited: &toml::Table) -> Vec<(String, bool, Vec<String>)> {
        let mut found = Vec::new();
        for table in dependency_tables(manifest) {
            for (name, entry) in table.iter().filter(|(name, _)| {
                name.starts_with("hivevm-") || PROJECT_LIBRARIES.contains(&name.as_str())
            }) {
                let features = |entry: Option<&toml::Value>| -> Vec<String> {
                    entry
                        .and_then(|e| e.get("features"))
                        .and_then(toml::Value::as_array)
                        .map(|list| {
                            list.iter()
                                .filter_map(|f| f.as_str().map(ToOwned::to_owned))
                                .collect()
                        })
                        .unwrap_or_default()
                };
                let mut asked = features(Some(entry));
                asked.extend(features(inherited.get(name)));
                let optional = entry
                    .get("optional")
                    .and_then(toml::Value::as_bool)
                    .unwrap_or(false);
                found.push((name.clone(), optional, asked));
            }
        }
        found
    }
    let inherited = workspace_dependencies();
    let manifests: BTreeMap<String, toml::Table> = members().into_iter().collect();
    let mut built: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut seeds = vec![krate];
    if krate != "fleet-core" {
        seeds.push("fleet-core");
    }
    for seed in seeds {
        for (library, _, features) in asked(&manifests[seed], &inherited) {
            built.entry(library).or_default().extend(features);
        }
        // Each feature of the printing crate, on, as a release artifact builds it: what a feature
        // asks of a library is compiled into that artifact.
        let own = manifests[seed]
            .get("features")
            .and_then(toml::Value::as_table);
        for item in own
            .into_iter()
            .flat_map(|table| table.values())
            .filter_map(toml::Value::as_array)
            .flatten()
            .filter_map(toml::Value::as_str)
        {
            let (dep, feature) = match item.strip_prefix("dep:") {
                Some(dep) => (dep, None),
                None => match item.split_once('/') {
                    Some((dep, feature)) => (dep.trim_end_matches('?'), Some(feature)),
                    None => continue,
                },
            };
            if dep.starts_with("hivevm-") {
                built
                    .entry(dep.to_owned())
                    .or_default()
                    .extend(feature.map(ToOwned::to_owned));
            }
        }
    }
    loop {
        let before = built.clone();
        for (library, features) in &before {
            let manifest = &manifests[library];
            let table = manifest.get("features").and_then(toml::Value::as_table);
            let mut on: BTreeSet<String> = features.clone();
            if let Some(defaults) = table.and_then(|t| t.get("default")) {
                on.extend(
                    defaults
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|f| f.as_str().map(ToOwned::to_owned)),
                );
            }
            let mut asked_on: Vec<(String, Option<String>)> = Vec::new();
            for feature in on.clone() {
                let items = table
                    .and_then(|t| t.get(&feature))
                    .and_then(toml::Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                for item in items.iter().filter_map(toml::Value::as_str) {
                    if let Some(dep) = item.strip_prefix("dep:") {
                        asked_on.push((dep.to_owned(), None));
                    } else if let Some((dep, feature)) = item.split_once('/') {
                        let optional = dep.ends_with('?');
                        let dep = dep.trim_end_matches('?').to_owned();
                        if !optional || before.contains_key(&dep) {
                            asked_on.push((dep, Some(feature.to_owned())));
                        }
                    } else {
                        on.insert(item.to_owned());
                    }
                }
            }
            let dependencies = asked(manifest, &inherited);
            for (dep, optional, features) in &dependencies {
                let pulled = !optional || asked_on.iter().any(|(name, _)| name == dep);
                if pulled {
                    built
                        .entry(dep.clone())
                        .or_default()
                        .extend(features.clone());
                }
            }
            for (dep, feature) in asked_on {
                if dep.starts_with("hivevm-") {
                    built.entry(dep).or_default().extend(feature);
                }
            }
            built.entry(library.clone()).or_default().extend(on);
        }
        if built == before {
            return built;
        }
    }
}

/// The library types the `leaves_cause` functions of the shipped code `src` claim, as
/// `(crate, type)`: a path in one of them that starts at a `hivevm_` crate gives its first
/// segment and its last, and one that starts at a name a `use` of the file brings in from such a
/// crate gives what that `use` names. A call of `fleet_core`'s `pki_leaves_cause` in one of them
/// stands as the claim `("fleet_core", "pki_leaves_cause")`.
fn claimed_errors(src: &str) -> BTreeSet<(String, String)> {
    fn uses(
        tree: &syn::UseTree,
        krate: Option<&str>,
        out: &mut BTreeMap<String, (String, String)>,
    ) {
        match tree {
            syn::UseTree::Path(path) => {
                let name = path.ident.to_string();
                uses(&path.tree, Some(krate.unwrap_or(&name)), out);
            }
            syn::UseTree::Name(name) => {
                if let Some(krate) = krate {
                    let ty = name.ident.to_string();
                    out.insert(ty.clone(), (krate.to_owned(), ty));
                }
            }
            syn::UseTree::Rename(rename) => {
                if let Some(krate) = krate {
                    out.insert(
                        rename.rename.to_string(),
                        (krate.to_owned(), rename.ident.to_string()),
                    );
                }
            }
            syn::UseTree::Glob(_) => {}
            syn::UseTree::Group(group) => {
                for item in &group.items {
                    uses(item, krate, out);
                }
            }
        }
    }
    struct Uses(BTreeMap<String, (String, String)>);
    impl<'ast> syn::visit::Visit<'ast> for Uses {
        fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
            uses(&item.tree, None, &mut self.0);
        }
    }
    struct Claims<'u> {
        uses: &'u BTreeMap<String, (String, String)>,
        inside: bool,
        found: BTreeSet<(String, String)>,
    }
    impl<'ast> syn::visit::Visit<'ast> for Claims<'_> {
        fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
            let outer = self.inside;
            self.inside = item.sig.ident.to_string().ends_with("leaves_cause");
            syn::visit::visit_item_fn(self, item);
            self.inside = outer;
        }
        fn visit_path(&mut self, path: &'ast syn::Path) {
            if let (true, Some(first), Some(last)) =
                (self.inside, path.segments.first(), path.segments.last())
            {
                let head = first.ident.to_string();
                if last.ident == "pki_leaves_cause" {
                    self.found
                        .insert(("fleet_core".to_owned(), last.ident.to_string()));
                } else if path.segments.len() > 1 && head.starts_with("hivevm_") {
                    self.found.insert((head, last.ident.to_string()));
                } else if let Some(claim) = self.uses.get(&head) {
                    self.found.insert(claim.clone());
                }
            }
            syn::visit::visit_path(self, path);
        }
    }
    let file = source::shipped(src).expect("the source parses");
    let mut imported = Uses(BTreeMap::new());
    syn::visit::Visit::visit_file(&mut imported, &file);
    let mut claims = Claims {
        uses: &imported.0,
        inside: false,
        found: BTreeSet::new(),
    };
    syn::visit::Visit::visit_file(&mut claims, &file);
    claims
        .found
        .into_iter()
        .filter(|(krate, _)| {
            krate.starts_with("hivevm_") || krate == "fleet_core" || krate == "fleet_protocol"
        })
        .collect()
}

/// Each library error leaving a cause, `(crate, type)` in `leaving`, that `claimed` lacks, as
/// `"<printer> does not claim <crate>::<type>"`.
fn unclaimed_errors(
    printer: &str,
    leaving: &BTreeSet<(String, String)>,
    claimed: &BTreeSet<(String, String)>,
) -> Vec<String> {
    leaving
        .difference(claimed)
        .map(|(krate, ty)| format!("{printer} does not claim {krate}::{ty}"))
        .collect()
}

/// Every public error of a library that leaves its cause to `source()` and is compiled into a
/// crate that prints library errors is claimed by that crate's `leaves_cause`, or the crate
/// would print the message without the cause.
/// Verifies: DEV-client-server-own-repositories
#[test]
fn a_crate_claims_every_library_error_that_leaves_a_cause() {
    let core = fs::read_to_string(crates_dir().join("fleet-core/src/error.rs")).unwrap();
    let mut found = Vec::new();
    for (printer, list) in CAUSE_PRINTERS {
        let mut claimed = claimed_errors(&fs::read_to_string(crates_dir().join(list)).unwrap());
        if claimed.contains(&("fleet_core".to_owned(), "pki_leaves_cause".to_owned())) {
            claimed.extend(claimed_errors(&core));
        }
        let mut leaving = BTreeSet::new();
        for (library, features) in libraries_built_with(printer) {
            let src = crates_dir().join(&library).join("src");
            let files: Vec<(String, String)> = library_files(&library)
                .0
                .iter()
                .map(|file| (module_path(&src, file), fs::read_to_string(file).unwrap()))
                .collect();
            let left_out: Vec<String> = files
                .iter()
                .flat_map(|(module, text)| modules_left_out(text, module, &features))
                .collect();
            let krate = library.replace('-', "_");
            for (module, text) in &files {
                let built = !left_out
                    .iter()
                    .any(|out| module == out || module.starts_with(&format!("{out}::")));
                if built {
                    for ty in errors_leaving_causes(text, &features) {
                        leaving.insert((krate.clone(), ty));
                    }
                }
            }
        }
        found.extend(unclaimed_errors(printer, &leaving, &claimed));
    }
    assert!(
        found.is_empty(),
        "a library's error would be printed without its cause: {found:#?}"
    );
}

/// The claim check finds a public error with a source by `#[source]`, `#[from]`, a field named
/// `source` and a hand-written `source()`; it passes one only transparent, a private one, one
/// without a source, and one or a module a feature that is off leaves out, but not one a platform
/// leaves out; it reads a claim from a `use`, a renamed `use` and a path in a `leaves_cause`, and
/// none from another function.
/// Verifies: DEV-client-server-own-repositories
#[test]
fn the_claim_check_finds_an_unclaimed_library_error() {
    let library = r#"#[derive(Debug, thiserror::Error)]
pub enum Wraps {
    #[error("cannot read")]
    Read(#[source] std::io::Error),
    #[error("no such thing")]
    Missing,
}
#[derive(Debug, thiserror::Error)]
pub enum From {
    #[error("cannot parse")]
    Parse(#[from] std::num::ParseIntError),
}
#[derive(Debug, thiserror::Error)]
#[error("cannot open")]
pub struct Named { source: std::io::Error }
#[derive(Debug, thiserror::Error)]
pub enum Through {
    #[error(transparent)]
    Io(#[from] std::io::Error),
}
#[derive(Debug, thiserror::Error)]
enum Private {
    #[error("cannot read")]
    Read(#[source] std::io::Error),
}
#[derive(Debug, thiserror::Error)]
pub enum Plain {
    #[error("refused")]
    Refused(String),
}
#[derive(Debug)]
pub struct ByHand(std::io::Error);
impl std::fmt::Display for ByHand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("by hand") }
}
impl std::error::Error for ByHand {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> { Some(&self.0) }
}
#[cfg(feature = "client")]
#[derive(Debug, thiserror::Error)]
#[error("cannot connect")]
pub struct Gated(#[source] std::io::Error);
#[cfg(all(feature = "client", unix))]
pub mod client {
    #[derive(Debug, thiserror::Error)]
    #[error("cannot connect")]
    pub struct Inside(#[source] std::io::Error);
}
#[cfg(feature = "server")]
pub mod server;
#[cfg(not(unix))]
#[derive(Debug, thiserror::Error)]
#[error("cannot lock")]
pub struct Elsewhere(#[source] std::io::Error);
"#;
    let none = BTreeSet::new();
    let client: BTreeSet<String> = ["client".to_owned()].into();
    let all = |names: &[&str]| -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    };
    assert_eq!(
        errors_leaving_causes(library, &none),
        all(&["ByHand", "Elsewhere", "From", "Named", "Wraps"])
    );
    assert_eq!(
        errors_leaving_causes(library, &client),
        all(&[
            "ByHand",
            "Elsewhere",
            "From",
            "Gated",
            "Inside",
            "Named",
            "Wraps"
        ])
    );
    assert_eq!(modules_left_out(library, "", &client), ["server"]);
    assert_eq!(
        modules_left_out(library, "a", &none),
        ["a::client", "a::server"]
    );
    let leaving: BTreeSet<(String, String)> = ["ByHand", "From", "Named", "Wraps"]
        .map(|ty| ("hivevm_x".to_owned(), ty.to_owned()))
        .into();
    let list = r#"use hivevm_x::Wraps;
use hivevm_x::{From as Parsed};
use hivevm_x::ByHand;
fn leaves_cause(error: &(dyn std::error::Error + 'static)) -> bool {
    error.is::<Wraps>() || error.is::<Parsed>() || error.is::<hivevm_x::module::Named>()
}
fn with_causes(error: &ByHand) -> String {
    format!("{error}: {}", hivevm_x::ByHand::detail())
}
"#;
    assert_eq!(
        unclaimed_errors("p", &leaving, &claimed_errors(list)),
        ["p does not claim hivevm_x::ByHand"]
    );
}

/// Every `pub use` of the shipped code `src` whose path starts at the crate of a dependency, one
/// of `dependencies`, by the line of that crate's name. A path that starts at a module the file
/// declares is the crate's own, as Rust resolves it.
fn reexported_dependencies(src: &str, dependencies: &BTreeSet<String>) -> Vec<String> {
    fn first(tree: &syn::UseTree) -> Vec<&syn::Ident> {
        match tree {
            syn::UseTree::Path(path) => vec![&path.ident],
            syn::UseTree::Name(name) => vec![&name.ident],
            syn::UseTree::Rename(rename) => vec![&rename.ident],
            syn::UseTree::Glob(_) => Vec::new(),
            syn::UseTree::Group(group) => group.items.iter().flat_map(first).collect(),
        }
    }
    struct Uses<'d> {
        dependencies: &'d BTreeSet<String>,
        modules: BTreeSet<String>,
        found: Vec<String>,
    }
    impl<'ast> syn::visit::Visit<'ast> for Uses<'_> {
        fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
            if !matches!(item.vis, syn::Visibility::Public(_)) {
                return;
            }
            for ident in first(&item.tree) {
                let name = ident.to_string();
                let local = item.leading_colon.is_none() && self.modules.contains(&name);
                if self.dependencies.contains(&name) && !local {
                    self.found.push(format!(
                        "{}: pub use of the dependency {name}",
                        ident.span().start().line
                    ));
                }
            }
        }
    }
    let file = source::shipped(src).expect("the source parses");
    let modules = file
        .items
        .iter()
        .filter_map(|item| match item {
            syn::Item::Mod(module) => Some(module.ident.to_string()),
            _ => None,
        })
        .collect();
    let mut uses = Uses {
        dependencies,
        modules,
        found: Vec::new(),
    };
    syn::visit::Visit::visit_file(&mut uses, &file);
    uses.found
}

/// The names the shipped code of `crates/<krate>` knows its dependencies by: the keys of its
/// `[dependencies]` and of each target's, a renamed one (`name = { package = … }`) by its key, as
/// code spells them.
fn dependency_names(krate: &str) -> BTreeSet<String> {
    let manifest = read_manifest(crates_dir().join(krate).join("Cargo.toml"));
    let mut tables: Vec<&toml::Table> = manifest
        .get("dependencies")
        .and_then(toml::Value::as_table)
        .into_iter()
        .collect();
    if let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) {
        tables.extend(
            targets
                .values()
                .filter_map(|target| target.get("dependencies")?.as_table()),
        );
    }
    tables
        .into_iter()
        .flat_map(|table| table.keys().map(|key| key.replace('-', "_")))
        .collect()
}

/// No library re-exports a dependency's crate: a dependency's type in a signature is part of the
/// interface, but a `pub use` of it would move the library's surface with each release of that
/// dependency. A re-export of the library's own module stands
/// (DEV-client-server-own-repositories §8).
/// Verifies: DEV-client-server-own-repositories
#[test]
fn a_library_reexports_no_dependency() {
    let locked = locked_crates();
    let mut found = Vec::new();
    for krate in &typed_libraries() {
        let mut dependencies = locked.clone();
        dependencies.extend(dependency_names(krate));
        let (files, _) = library_files(krate);
        for file in files {
            let shown = file
                .strip_prefix(crates_dir())
                .unwrap()
                .display()
                .to_string();
            found.extend(
                reexported_dependencies(&fs::read_to_string(&file).unwrap(), &dependencies)
                    .into_iter()
                    .map(|why| format!("{shown}:{why}")),
            );
        }
    }
    assert!(
        found.is_empty(),
        "a library re-exports a dependency: {found:#?}"
    );
}

/// The check of re-exports finds a `pub use` of a dependency, alone, in a group and with a leading
/// `::`, and passes a re-export of the file's own module, a private `use` and test code.
/// Verifies: DEV-client-server-own-repositories
#[test]
fn the_reexport_check_finds_a_dependency() {
    let dependencies: BTreeSet<String> = ["zeroize", "tokio_tungstenite", "backoff"]
        .map(str::to_owned)
        .into();
    let src = r#"mod backoff;
pub use backoff::Backoff;
pub use zeroize::Zeroizing;
use tokio_tungstenite::Connector;
pub use ::backoff::Other;
pub use {tokio_tungstenite::Connector as C, self::backoff::B};
#[cfg(test)]
mod tests { pub use zeroize::Zeroizing; }
"#;
    assert_eq!(
        reexported_dependencies(src, &dependencies),
        [
            "3: pub use of the dependency zeroize",
            "5: pub use of the dependency backoff",
            "6: pub use of the dependency tokio_tungstenite",
        ]
    );
}

/// The checks of a library's surface find a record identifier, a `docs/` link, a configuration
/// file, a configuration key and a role of this project in doc comments, and a `String`, a boxed
/// error and an `io::Error` of a `pub fn`, of a method of a `pub trait` and through the file's
/// `Result` alias; they pass a citation in a `//` comment, the protocol's name, a link of rustdoc,
/// a role's word in lower case, in code or in a quotation, also one over two lines, a restricted
/// `fn`, a private trait, an error type of the crate and test code.
/// Verifies: DEV-client-server-own-repositories
#[test]
fn the_surface_checks_find_a_citation_and_a_foreign_error() {
    let categories: BTreeSet<String> = ["DEV", "SEC"].map(str::to_owned).into();
    let src = r#"//! Reads OpAMP frames (DEV-client-server-own-repositories §9).
// SEC-tls13-transports-bounded §4: why the bound is what it is.
/// See [the record](../../docs/adr/README.md) and `server.toml`.
pub fn f() -> Result<(), String> { Ok(()) }
pub struct S;
impl S {
    /// Bounded as SEC-x says, a word that is no identifier.
    pub fn g(&self) -> Result<(), Box<dyn std::error::Error>> { Ok(()) }
    pub(crate) fn h() -> Result<(), String> { Ok(()) }
    pub fn i() -> std::io::Result<()> { Ok(()) }
    pub fn j() -> Result<(), io::Error> { Ok(()) }
    pub fn k() -> Result<(), Error> { Ok(()) }
}
#[cfg(test)]
mod tests {
    /// Verifies: DEV-client-server-own-repositories
    pub fn t() -> Result<(), String> { Ok(()) }
}
pub trait T { fn m(&self) -> Result<(), String>; }
trait U { fn n(&self) -> Result<(), String>; }
/// As the protocol asks, *"back off to spare the
/// Server"* — and then the Client waits.
pub fn w() {}
"#;
    assert_eq!(
        record_in_docs(src, &categories),
        [
            "1: names DEV-client-server-own-repositories",
            "3: names server.toml",
            "22: names the role \"the Client\"",
        ]
    );
    assert_eq!(
        record_named_in("see docs/adr/", &categories).as_deref(),
        Some("names docs/")
    );
    assert_eq!(
        record_named_in("Its URL, as `[proxy] url` writes it.", &categories).as_deref(),
        Some("names [proxy] url")
    );
    assert_eq!(
        record_named_in("[`S`], [the guide] and [`Self::f`] are links.", &categories),
        None
    );
    // A role of this project, capitalised after the article, plural and possessive too; the
    // generic words in lower case, or without the article, stand.
    for (text, role) in [
        ("Sends what the Server asks for.", Some("the Server")),
        ("The Client reconnects.", Some("The Client")),
        ("Every connection of the Clients.", Some("the Clients")),
        ("the Server's certificate", Some("the Server's")),
        ("The Baseline: *\"the Server MUST respond\"*.", None),
        (
            "As quoted, *\"the Client SHOULD\"*, the Server answers.",
            Some("the Server"),
        ),
        ("Connects to the server; a client of OpAMP.", None),
        ("A Server and a Client of the protocol.", None),
        ("See [`Server`] and the `Client` trait.", None),
        ("the Serverless mode", None),
    ] {
        assert_eq!(role_in(text).as_deref(), role, "{text}");
    }
    assert_eq!(
        record_named_in("Answers the Server.", &categories).as_deref(),
        Some("names the role \"the Server\"")
    );
    assert_eq!(
        foreign_errors(src),
        [
            "4: pub fn f returns String as its error",
            "8: pub fn g returns Box<dynstd::error::Error> as its error",
            "10: pub fn i returns io::Result as its error",
            "11: pub fn j returns io::Error as its error",
            "19: pub fn m returns String as its error",
        ]
    );
    let aliased = "type Result<T> = std::result::Result<T, String>;\n\
                   pub fn a() -> Result<()> { Ok(()) }\n\
                   pub fn b() -> std::result::Result<(), Error> { Ok(()) }\n";
    assert_eq!(
        foreign_errors(aliased),
        ["2: pub fn a returns String as its error"]
    );
}

/// The crates the core of `hivevm-opamp` depends on, and nothing else
/// (DEV-communication-libraries-count-senders §1).
const OPAMP_CORE_DEPENDENCIES: &[&str] = &["flate2", "prost", "uuid"];

/// The core of `hivevm-opamp` depends on `prost`, `uuid` and `flate2` alone and declares no
/// feature: the drivers and every dependency they bring are `hivevm-opamp-connect`'s
/// (DEV-communication-libraries-count-senders §1, DEV-communication-libraries-count-senders §2,
/// DEV-communication-libraries-count-senders §12).
/// Verifies: DEV-communication-libraries-count-senders
#[test]
fn the_opamp_core_depends_on_prost_uuid_and_flate2_alone() {
    let manifest = read_manifest(crates_dir().join("hivevm-opamp/Cargo.toml"));
    let named: Vec<&str> = manifest
        .get("dependencies")
        .and_then(toml::Value::as_table)
        .map(|deps| deps.keys().map(String::as_str).collect())
        .unwrap_or_default();
    assert_eq!(
        named, OPAMP_CORE_DEPENDENCIES,
        "crates/hivevm-opamp/Cargo.toml: [dependencies] names other crates than prost, uuid and flate2"
    );
    assert!(
        manifest.get("target").is_none(),
        "crates/hivevm-opamp/Cargo.toml: a target-specific table adds dependencies to the core"
    );
    let features = manifest
        .get("features")
        .and_then(toml::Value::as_table)
        .map(|f| f.keys().cloned().collect::<Vec<_>>())
        .unwrap_or_default();
    assert!(
        features.is_empty(),
        "crates/hivevm-opamp/Cargo.toml declares features, which are hivevm-opamp-connect's: {features:?}"
    );
}

/// What in the shipped code `src` reads a clock, logs, runs on `tokio`, sleeps or spawns a thread
/// with `std::thread`, or reaches the network, by its line
/// (DEV-communication-libraries-count-senders §12).
fn opamp_core_breaks(src: &str) -> Vec<String> {
    paths(&tokenize(src))
        .into_iter()
        .filter_map(|Named { segments, line, .. }| {
            let clock = segments
                .windows(2)
                .any(|w| CLOCKS.contains(&w[0].as_str()) && CLOCK_READS.contains(&w[1].as_str()));
            let root = segments.first().map(String::as_str);
            let std_module =
                |module: &str| segments.len() > 1 && segments[0] == "std" && segments[1] == module;
            let technology = matches!(root, Some("tokio" | "tracing"))
                || std_module("net")
                || std_module("thread");
            (clock || technology).then(|| format!("{line}: names {}", segments.join("::")))
        })
        .collect()
}

/// The shipped code of `hivevm-opamp` reads no clock, sets no timer, logs nothing and opens no
/// socket: it names neither `Instant::now` nor `SystemTime::now`, nor `tokio`, `tracing`,
/// `std::thread` or `std::net` (DEV-communication-libraries-count-senders §12).
/// Verifies: DEV-communication-libraries-count-senders
#[test]
fn the_opamp_core_reads_no_clock_and_logs_nothing() {
    let src = crates_dir().join("hivevm-opamp/src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    files.sort();
    assert!(!files.is_empty(), "hivevm-opamp has shipped code");
    let mut found = Vec::new();
    for file in files {
        let shown = file
            .strip_prefix(crates_dir())
            .unwrap()
            .display()
            .to_string();
        found.extend(
            opamp_core_breaks(&fs::read_to_string(&file).unwrap())
                .into_iter()
                .map(|why| format!("{shown}:{why}")),
        );
    }
    assert!(
        found.is_empty(),
        "the core of hivevm-opamp reads a clock, logs, or does input or output: {found:#?}"
    );
}

/// The scan of the core finds a clock read, a log, `tokio`, `std::net` and `std::thread`, and
/// passes a held
/// `Duration` and test code.
#[test]
fn the_opamp_core_check_finds_a_clock_a_log_and_a_socket() {
    let src = r#"use std::time::{Duration, Instant};
pub fn f(d: Duration) { let _ = Instant::now(); }
pub fn g() { tracing::info!("x"); }
pub async fn h() { tokio::time::sleep(std::time::Duration::ZERO).await; } // timed: text the scan reads, never run
pub fn i() { let _ = std::net::TcpStream::connect("x"); }
pub fn j() { std::thread::sleep(std::time::Duration::ZERO); } // timed: text the scan reads, never run
#[cfg(test)]
mod tests { fn t() { let _ = std::time::SystemTime::now(); } }
"#;
    assert_eq!(
        opamp_core_breaks(src),
        [
            "2: names Instant::now",
            "3: names tracing::info",
            "4: names tokio::time::sleep",
            "5: names std::net::TcpStream::connect",
            "6: names std::thread::sleep",
        ]
    );
}

/// Composition roots no adapter may name, by crate and module, and why: an adapter that calls one
/// runs what the root wires, and the root is no longer the outermost ring.
const ROOTS_NO_ADAPTER_NAMES: &[(&str, &str, &str)] = &[(
    "fleet-agent",
    "service::enrol",
    "the privileged enrolment; the walk a privileged read takes lives in the adapter `nofollow`",
)];

/// The longest module of `krate` that `segments` lies in, and its role.
fn module_of(krate: &str, segments: &[String]) -> (&'static str, Role) {
    let depth = |module: &str| module.split("::").filter(|s| !s.is_empty()).count();
    let mut best = ("", Root);
    for &(module, role) in roles_of(krate) {
        let parts: Vec<&str> = module.split("::").filter(|s| !s.is_empty()).collect();
        if parts.len() > depth(best.0)
            && segments.len() >= parts.len()
            && parts.iter().zip(segments).all(|(a, b)| a == b)
        {
            best = (module, role);
        }
    }
    best
}

/// Verifies: DEV-ports-and-adapters
#[test]
fn no_adapter_names_the_composition_roots_kept_from_adapters() {
    let mut found = Vec::new();
    for &(krate, roles) in ROLES {
        let src = crates_dir().join(krate).join("src");
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        files.sort();
        for file in files {
            let module = module_path(&src, &file);
            if !roles
                .iter()
                .any(|&(m, role)| m == module && role == Adapter)
            {
                continue;
            }
            let tokens = tokenize(&fs::read_to_string(&file).unwrap());
            let (own, _) = split_reexports(tokens);
            for Named { segments, line, .. } in paths(&own) {
                let Target::Internal(target, segments) = resolve(krate, &module, &segments) else {
                    continue;
                };
                let (root, _) = module_of(target, &segments);
                if let Some((_, _, why)) = ROOTS_NO_ADAPTER_NAMES
                    .iter()
                    .find(|(k, m, _)| *k == target && *m == root)
                {
                    found.push(format!(
                        "{}:{line}: names {target}::{root} ({why})",
                        file.strip_prefix(crates_dir()).unwrap().display()
                    ));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "an adapter names a composition root: {found:#?}"
    );
}

/// What each module of a plane may not name in the Server
/// (SRV-groups-ranked-stores-behind-ports §4), by module, with its submodules: an endpoint module
/// names neither the other plane's use cases nor the other plane's endpoints, a use-case module
/// names neither the other plane's use cases nor an endpoint, and `answers`, which both endpoints
/// use, names neither plane.
const PLANE_REACH: &[(&str, &[&str])] = &[
    (
        "agent_plane::transport",
        &["operator_plane::operator_cases", "operator_plane::api"],
    ),
    (
        "operator_plane::api",
        &["agent_plane::agent_cases", "agent_plane::transport"],
    ),
    (
        "agent_plane::agent_cases",
        &[
            "operator_plane::operator_cases",
            "operator_plane::api",
            "agent_plane::transport",
        ],
    ),
    (
        "operator_plane::operator_cases",
        &[
            "agent_plane::agent_cases",
            "operator_plane::api",
            "agent_plane::transport",
        ],
    ),
    (
        "listeners::answers",
        &[
            "agent_plane::agent_cases",
            "operator_plane::operator_cases",
            "operator_plane::api",
            "agent_plane::transport",
        ],
    ),
];

/// The modules that reach no state, with their submodules: the endpoint modules, which reach it
/// only through their own plane's use-case module (SRV-groups-ranked-stores-behind-ports §4), and
/// `answers`, which both endpoints use.
const STATELESS: &[&str] = &[
    "agent_plane::transport",
    "operator_plane::api",
    "listeners::answers",
];

/// The Server's types that hold state, and its ports, which no endpoint module names
/// (SRV-groups-ranked-stores-behind-ports §4). The list is kept by hand: a new type that holds
/// state, or a new port, is added here when it is written.
const STATE_HOLDERS: &[&str] = &[
    "AppState",
    "ConfigStore",
    "DeploymentStore",
    "PackageStore",
    "PackageOffering",
    "Enrolment",
    "Revocations",
    "BootstrapCertificates",
    "Throttle",
    "AgentRate",
    "Audit",
    "CertificateSigner",
];

/// Whether `module` is `parent` or lies beneath it.
fn within(module: &str, parent: &str) -> bool {
    module == parent || module.starts_with(&format!("{parent}::"))
}

/// What the shipped code `src` of the Server's module `module` reaches that its plane may not:
/// a module of [`PLANE_REACH`], through any path or a re-export of the crate, and for an endpoint
/// a type of [`STATE_HOLDERS`], by name.
fn plane_reach(module: &str, src: &str, reexports: &Reexports) -> Vec<String> {
    let krate = "fleet-server";
    let tokens = tokenize(src);
    let mut found = Vec::new();
    let forbidden: Vec<&str> = PLANE_REACH
        .iter()
        .filter(|(m, _)| within(module, m))
        .flat_map(|(_, names)| names.iter().copied())
        .collect();
    for Named { segments, line, .. } in paths(&tokens) {
        let mut target = resolve(krate, module, &segments);
        // A path through a re-export is judged by where the item really is.
        for _ in 0..4 {
            let Target::Internal(k, ref s) = target else {
                break;
            };
            let Some((name, at)) = s.split_last() else {
                break;
            };
            match reexports.get(&(k, at.join("::"), name.clone())) {
                Some(next) => target = next.clone(),
                None => break,
            }
        }
        let Target::Internal(k, segments) = target else {
            continue;
        };
        if k != krate {
            continue;
        }
        let (reached, _) = module_of(k, &segments);
        if let Some(name) = forbidden.iter().find(|name| within(reached, name)) {
            found.push(format!(
                "{module}:{line}: names {name} ({})",
                segments.join("::")
            ));
        }
    }
    if STATELESS.iter().any(|stateless| within(module, stateless)) {
        for (token, line) in &tokens {
            if let Token::Ident(name) = token {
                if STATE_HOLDERS.contains(&name.as_str()) {
                    found.push(format!("{module}:{line}: names {name}, which holds state"));
                }
            }
        }
    }
    found
}

/// Each plane reaches the core through its own use-case module alone: `transport` through
/// `agent_cases`, `api` through `operator_cases`, neither names the other plane's modules nor a
/// type that holds state, and the use-case modules do not name each other.
///
/// Verifies: SRV-groups-ranked-stores-behind-ports
#[test]
fn each_plane_reaches_the_core_through_its_own_use_cases() {
    let reexports = reexports();
    let src = crates_dir().join("fleet-server").join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    files.sort();
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();
    for file in files {
        let module = module_path(&src, &file);
        if !PLANE_REACH.iter().any(|(m, _)| within(&module, m)) {
            continue;
        }
        for (m, _) in PLANE_REACH {
            if within(&module, m) {
                seen.insert(*m);
            }
        }
        found.extend(plane_reach(
            &module,
            &fs::read_to_string(&file).unwrap(),
            &reexports,
        ));
    }
    // A module of the table that is gone fails, so the table never names a module the tree lacks.
    let missing: Vec<&str> = PLANE_REACH
        .iter()
        .map(|(m, _)| *m)
        .filter(|m| !seen.contains(m))
        .collect();
    assert!(
        missing.is_empty(),
        "modules of PLANE_REACH without a source file: {missing:?}"
    );
    assert!(
        found.is_empty(),
        "a plane reaches past its own use-case module: {found:#?}"
    );
}

/// The groups of the Server and their ranks, from the bottom
/// (SRV-groups-ranked-stores-behind-ports §1). The two planes share a rank and never name each
/// other.
const SERVER_GROUPS: &[(&str, u8)] = &[
    ("domain", 1),
    ("trust", 2),
    ("fleet", 3),
    ("stores", 4),
    ("listeners", 5),
    ("agent_plane", 6),
    ("operator_plane", 6),
];

/// The modules of the Server's crate root, which composes the groups and may name every one
/// (SRV-groups-ranked-stores-behind-ports §1 and §3).
const SERVER_ROOT: &[&str] = &[
    "",
    "main",
    "os",
    "program",
    "files",
    "instance",
    "config",
    "migrate",
    "clock",
    "test_support",
];

/// The Server's modules built for its tests alone, which the group rule does not read: they wire
/// what a test needs from any group.
const SERVER_TEST_ONLY: &[&str] = &["fleet::fixtures", "operator_plane::api::ui_contrast"];

/// The group of a module of the Server, or `None` for the crate root's.
fn server_group(module: &str) -> Option<(&'static str, u8)> {
    let first = module.split("::").next().unwrap_or("");
    SERVER_GROUPS.iter().copied().find(|(g, _)| *g == first)
}

/// What the shipped code `src` of the Server's module `module` names of another group that
/// SRV-groups-ranked-stores-behind-ports refuses: a module below a group's interface, from a group
/// or the crate root (§2); a group of the same or a higher rank, or the crate root's modules and
/// items, from a group (§3). Each finding is the module reached and the reason.
fn group_reach(module: &str, src: &str) -> Vec<(&'static str, String)> {
    let krate = "fleet-server";
    let own = server_group(module);
    let mut found = Vec::new();
    for Named { segments, line, .. } in paths(&tokenize(src)) {
        let Target::Internal(k, segments) = resolve(krate, module, &segments) else {
            continue;
        };
        if k != krate || segments.is_empty() {
            continue;
        }
        let (reached, _) = module_of(k, &segments);
        let path = segments.join("::");
        match (own, server_group(reached)) {
            (Some((mine, _)), Some((group, _))) if group == mine => {}
            (own, Some((group, other))) => {
                if let Some((mine, rank)) = own {
                    if other >= rank {
                        found.push((
                            reached,
                            format!(
                                "{module}:{line}: names {path} of {group}, not ranked below {mine}"
                            ),
                        ));
                    }
                }
                if reached.split("::").count() > 2 {
                    found.push((
                        reached,
                        format!("{module}:{line}: names {path}, below the interface of {group}"),
                    ));
                }
            }
            (Some(_), None) => found.push((
                reached,
                format!("{module}:{line}: names {path} of the crate root"),
            )),
            (None, None) => {}
        }
    }
    found
}

/// Every module of the Server belongs to a group or to the crate root; outside the tests, a group
/// names of another group only its root and the modules the root declares, and only a group ranked
/// below it, with no exception.
///
/// Verifies: SRV-groups-ranked-stores-behind-ports
#[test]
fn each_server_group_names_only_the_interfaces_of_the_groups_below_it() {
    let src = crates_dir().join("fleet-server").join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    files.sort();
    let mut homeless = Vec::new();
    let mut found = Vec::new();
    for file in files {
        let module = module_path(&src, &file);
        if SERVER_TEST_ONLY.contains(&module.as_str()) {
            continue;
        }
        if server_group(&module).is_none() && !SERVER_ROOT.contains(&module.as_str()) {
            homeless.push(module.clone());
        }
        // No edge is excepted (SRV-groups-ranked-stores-behind-ports §6).
        for (_, finding) in group_reach(&module, &fs::read_to_string(&file).unwrap()) {
            found.push(finding);
        }
    }
    assert!(
        homeless.is_empty(),
        "modules of the Server in no group and not of the crate root: {homeless:#?}"
    );
    assert!(
        found.is_empty(),
        "a group of the Server reaches past an interface or upwards: {found:#?}"
    );
}

/// What the shipped code `src` of the Server's module `module` names of `stores`, through any path
/// or a re-export of the crate (SRV-groups-ranked-stores-behind-ports §14): nothing, unless
/// `module` is of `stores` itself or of the crate root, which chooses the adapters.
fn stores_reach(module: &str, src: &str, reexports: &Reexports) -> Vec<String> {
    let krate = "fleet-server";
    if within(module, "stores") || SERVER_ROOT.contains(&module) {
        return Vec::new();
    }
    let mut found = Vec::new();
    for Named { segments, line, .. } in paths(&tokenize(src)) {
        let mut target = resolve(krate, module, &segments);
        // A path that goes through `stores` names it, wherever the item really is.
        if let Target::Internal(k, ref s) = target {
            if k == krate && within(module_of(k, s).0, "stores") {
                found.push(format!("{module}:{line}: names {}", s.join("::")));
                continue;
            }
        }
        // A path through a re-export elsewhere is judged by where the item really is.
        for _ in 0..4 {
            let Target::Internal(k, ref s) = target else {
                break;
            };
            let Some((name, at)) = s.split_last() else {
                break;
            };
            match reexports.get(&(k, at.join("::"), name.clone())) {
                Some(next) => target = next.clone(),
                None => break,
            }
        }
        let Target::Internal(k, segments) = target else {
            continue;
        };
        if k != krate {
            continue;
        }
        let (reached, _) = module_of(k, &segments);
        if within(reached, "stores") {
            found.push(format!("{module}:{line}: names {}", segments.join("::")));
        }
    }
    found
}

/// The public traits the shipped code `src` declares: a port, which is the core's
/// (SRV-groups-ranked-stores-behind-ports §15). A trait visible to its crate alone, or private, is
/// the adapter's own.
fn public_traits(src: &str) -> Vec<(String, usize)> {
    let tokens = tokenize(src);
    let mut found = Vec::new();
    for (i, (token, line)) in tokens.iter().enumerate() {
        if *token != Token::Ident("pub".to_owned()) {
            continue;
        }
        // `pub`, then `unsafe` or `auto` at most, then `trait` and its name.
        let mut rest = tokens[i + 1..].iter().map(|(t, _)| t);
        let mut next = rest.next();
        while let Some(Token::Ident(word)) = next {
            if word != "unsafe" && word != "auto" {
                break;
            }
            next = rest.next();
        }
        if let (Some(Token::Ident(t)), Some(Token::Ident(name))) = (next, rest.next()) {
            if t == "trait" {
                found.push((name.clone(), *line));
            }
        }
    }
    found
}

/// Outside the tests, only the crate root and `stores` itself name `stores`: every other group
/// reaches the Server's storage through the core's ports, with no exception.
///
/// Verifies: SRV-groups-ranked-stores-behind-ports
#[test]
fn only_the_crate_root_names_the_stores() {
    let reexports = reexports();
    let src = crates_dir().join("fleet-server").join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    files.sort();
    let mut found = Vec::new();
    for file in files {
        let module = module_path(&src, &file);
        if SERVER_TEST_ONLY.contains(&module.as_str()) {
            continue;
        }
        found.extend(stores_reach(
            &module,
            &fs::read_to_string(&file).unwrap(),
            &reexports,
        ));
    }
    assert!(
        found.is_empty(),
        "a group other than stores names the stores: {found:#?}"
    );
}

/// `stores` declares no public trait, in either crate of the Server: every storage port, the audit
/// record's included, is the core's. Every other crate is exempt by name: none holds the Server's
/// stores.
///
/// Verifies: SRV-groups-ranked-stores-behind-ports
#[test]
fn the_stores_declare_no_port() {
    const READ: [&str; 2] = ["fleet-server", "fleet-server-ha"];
    let left_out = source::crates_left_out(&crates_dir(), &READ, &source::NOT_THE_SERVER);
    assert!(left_out.is_empty(), "name each crate: {left_out:#?}");
    let mut found = Vec::new();
    for krate in READ {
        let src = crates_dir().join(krate).join("src");
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        files.retain(|file| within(&module_path(&src, file), "stores"));
        files.sort();
        assert!(!files.is_empty(), "{krate} has no stores");
        for file in files {
            let module = module_path(&src, &file);
            for (name, line) in public_traits(&fs::read_to_string(&file).unwrap()) {
                found.push(format!(
                    "{krate}: {module}:{line}: declares the port {name}"
                ));
            }
        }
    }
    assert!(found.is_empty(), "a port among the stores: {found:#?}");
}

/// A check that reads sources by path finds a crate it neither reads nor exempts, and a name it
/// exempts that is no crate.
#[test]
fn a_check_by_path_names_every_crate() {
    let crates = tempfile::tempdir().expect("tempdir");
    for name in ["read", "exempt", "new"] {
        fs::create_dir(crates.path().join(name)).unwrap();
        fs::write(crates.path().join(name).join("Cargo.toml"), "").unwrap();
    }
    fs::create_dir(crates.path().join("no-crate")).unwrap();
    assert_eq!(
        source::crates_left_out(crates.path(), &["read"], &["exempt", "gone"]),
        ["gone: exempt, and no crate", "new: neither read nor exempt"]
    );
    assert!(source::crates_left_out(crates.path(), &["read", "new"], &["exempt"]).is_empty());
}

/// The checks the two tests above stand on: a group that names `stores`, through a path or a
/// `use`, is found, the crate root and `stores` itself are not, and test code is not read; a
/// `pub trait` is a port, a trait visible to its crate alone is not.
#[test]
fn the_stores_checks_find_what_they_refuse() {
    let reexports = reexports();
    let reaching = r##"
        use crate::stores::fs::FsBlobStore;
        fn f() { crate::stores::audit_log::AuditLog::start(); }
        fn g() { crate::domain::audit::render(); }
        #[cfg(test)]
        mod tests { use crate::stores::fs::FsAgentStore; }
    "##;
    let found = stores_reach("agent_plane::agent_cases", reaching, &reexports);
    assert_eq!(found.len(), 2, "{found:#?}");
    // A path through a `pub use` of `stores` to an item that lives in the core still names
    // `stores`, though the re-export leads out of it.
    let mut leading_out = reexports.clone();
    leading_out.insert(
        (
            "fleet-server",
            "stores::fs".to_owned(),
            "AgentStore".to_owned(),
        ),
        Target::Internal(
            "fleet-server",
            ["domain", "agent_store", "AgentStore"]
                .map(str::to_owned)
                .to_vec(),
        ),
    );
    let through = "use crate::stores::fs::AgentStore;";
    assert_eq!(
        stores_reach("listeners::tls", through, &leading_out).len(),
        1,
        "a path through a re-export of stores"
    );
    assert!(stores_reach("main", reaching, &reexports).is_empty());
    assert!(stores_reach("stores::fs", reaching, &reexports).is_empty());
    let traits = public_traits(
        "pub trait Port {}\npub unsafe trait Unsafe {}\npub(crate) trait Own {}\n\
         trait Private {}\n#[cfg(test)]\nmod tests { pub trait Fake {} }",
    );
    assert_eq!(
        traits.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
        ["Port", "Unsafe"]
    );
}

/// The check the group test stands on: a module below another group's interface, a group of the
/// same or a higher rank, the other plane, the crate root's items, the crate root reaching below an
/// interface, and test code, each judged as it should be.
#[test]
fn the_group_check_finds_what_a_group_may_not_name() {
    let reaching = r##"
        use crate::domain::configs::ConfigStore;
        use crate::stores::fs::agents::FsAgentStore;
        fn f() { crate::operator_plane::api::router(); }
        fn g() { crate::FileRecords::in_dir(dir); }
        #[cfg(test)]
        mod tests { use crate::stores::fs::agents::FsAgentStore; }
    "##;
    let found: Vec<String> = group_reach("trust::ca", reaching)
        .into_iter()
        .map(|(_, f)| f)
        .collect();
    assert_eq!(found.len(), 4, "{found:#?}");
    for expected in [
        "of stores, not ranked below trust",
        "below the interface of stores",
        "of operator_plane, not ranked below trust",
        "FileRecords::in_dir of the crate root",
    ] {
        assert!(
            found.iter().any(|f| f.contains(expected)),
            "{expected}: {found:#?}"
        );
    }
    // The two planes share a rank: neither names the other.
    let plane = "fn f() { crate::operator_plane::operator_cases::OperatorCases::new(); }";
    let found = group_reach("agent_plane::transport", plane);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].1.contains("not ranked below agent_plane"));
    // The crate root may name every group, but only through its interface.
    let root = r##"
        use crate::stores::fs::FsAgentStore;
        use crate::stores::fs::agents::FsAgentStore;
    "##;
    let found = group_reach("main", root);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].1.contains("below the interface of stores"));
}

/// The check the plane test stands on: a path to the other plane's modules, a type that holds
/// state in an endpoint, and either one in test code or in a string, each judged as it should be.
#[test]
fn the_plane_check_finds_what_a_plane_may_not_name() {
    let reexports = Reexports::new();
    let endpoint = r##"
        use crate::agent_plane::agent_cases::AgentCases;
        fn f() -> Response { crate::agent_plane::transport::busy() }
        fn g(state: &crate::fleet::AppState) {}
        const S: &str = "Throttle";
        #[cfg(test)]
        mod tests { use crate::fleet::AppState; use crate::agent_plane::transport::busy; }
    "##;
    let found = plane_reach("operator_plane::api", endpoint, &reexports);
    assert_eq!(found.len(), 3, "{found:#?}");
    assert!(found[0].contains("names agent_plane::agent_cases"));
    assert!(found[1].contains("names agent_plane::transport"));
    assert!(found
        .iter()
        .any(|f| f.contains("names AppState, which holds state")));
    // A use-case module may name the core's state; it may not name the other plane.
    let cases = r##"
        use crate::fleet::AppState;
        use crate::operator_plane::operator_cases::OperatorCases;
    "##;
    let found = plane_reach("agent_plane::agent_cases", cases, &reexports);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains("names operator_plane::operator_cases"));
    // A submodule of an endpoint is held to its rule.
    let paging = "fn f() { let _ = crate::agent_plane::agent_cases::Proofs::default(); }";
    assert_eq!(
        plane_reach("operator_plane::api::paging", paging, &reexports).len(),
        1
    );
}

/// The contexts of the Server's fleet core, from the bottom
/// (SRV-groups-ranked-stores-behind-ports §7): the module root first, each context naming only
/// those before it. A submodule of a context takes the context's rank.
const FLEET_RANKS: &[&str] = &[
    "fleet",
    "fleet::placement",
    "fleet::ownership",
    "fleet::delivery",
    "fleet::rollout",
    "fleet::views",
    "fleet::approval",
    "fleet::session",
];

/// The submodules of `fleet` that only the tests build, and so have no rank (§12).
const FLEET_TEST_ONLY: &[&str] = &["fleet::fixtures"];

/// The context of `fleet` that `module` lies in: the root itself, or its submodule `module` is
/// or lies beneath. `None` outside `fleet`.
fn fleet_context(module: &str) -> Option<String> {
    let mut parts = module.split("::");
    if parts.next() != Some("fleet") {
        return None;
    }
    Some(match parts.next() {
        Some(context) => format!("fleet::{context}"),
        None => "fleet".to_owned(),
    })
}

/// The rank of a context of `fleet`, by [`FLEET_RANKS`].
fn fleet_rank(context: &str) -> Option<usize> {
    FLEET_RANKS.iter().position(|c| *c == context)
}

/// The bodies of the `impl AppState` and `impl … for AppState` blocks of `tokens`, each from its
/// `{` to its `}`. A `for AppState {` opens only an impl block: a `for` loop's pattern is followed
/// by `in`.
fn app_state_blocks(tokens: &[Located]) -> Vec<std::ops::Range<usize>> {
    let mut found = Vec::new();
    let mut i = 0;
    while i + 2 < tokens.len() {
        let opens = matches!(&tokens[i].0, Token::Ident(k) if k == "impl" || k == "for")
            && tokens[i + 1].0 == Token::Ident("AppState".into())
            && tokens[i + 2].0 == Token::Punct('{');
        if !opens {
            i += 1;
            continue;
        }
        let mut depth = 0;
        let mut j = i + 2;
        while j < tokens.len() {
            match tokens[j].0 {
                Token::Punct('{') => depth += 1,
                Token::Punct('}') => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            j += 1;
        }
        found.push(i + 2..j + 1);
        i = j;
    }
    found
}

/// The methods the `impl AppState` and `impl … for AppState` blocks of `tokens` define, by name.
fn app_state_methods(tokens: &[Located]) -> Vec<String> {
    let mut found = Vec::new();
    for block in app_state_blocks(tokens) {
        let mut depth = 0;
        for i in block {
            match &tokens[i].0 {
                Token::Punct('{') => depth += 1,
                Token::Punct('}') => depth -= 1,
                Token::Ident(fn_) if fn_ == "fn" && depth == 1 => {
                    if let Some((Token::Ident(name), _)) = tokens.get(i + 1) {
                        found.push(name.clone());
                    }
                }
                _ => {}
            }
        }
    }
    found
}

/// The ranges of `tokens` that are `use` declarations, `pub use` among them.
fn use_declarations(tokens: &[Located]) -> Vec<std::ops::Range<usize>> {
    let mut found = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        if tokens[i].0 == Token::Ident("use".into()) {
            let start = i;
            while i < tokens.len() && tokens[i].0 != Token::Punct(';') {
                i += 1;
            }
            found.push(start..i);
        }
        i += 1;
    }
    found
}

/// Where `target` really is, following the re-exports of the Server.
fn through_reexports(mut target: Target, reexports: &Reexports) -> Target {
    for _ in 0..8 {
        let Target::Internal(k, ref s) = target else {
            break;
        };
        let Some((name, at)) = s.split_last() else {
            break;
        };
        match reexports.get(&(k, at.join("::"), name.clone())) {
            Some(next) => target = next.clone(),
            None => break,
        }
    }
    target
}

/// The context of `fleet` that a path, named in `module`, really leads to.
fn fleet_context_reached(
    module: &str,
    segments: &[String],
    reexports: &Reexports,
) -> Option<String> {
    let krate = "fleet-server";
    let Target::Internal(k, segments) =
        through_reexports(resolve(krate, module, segments), reexports)
    else {
        return None;
    };
    if k != krate {
        return None;
    }
    let (reached, _) = module_of(k, &segments);
    fleet_context(reached)
}

/// What the module root's `use` declarations bring into scope from a context, by the name they
/// bring it in as: what a context's `use super::*`, and the root's own code, reach through them.
fn fleet_root_imports(root: &[Located], reexports: &Reexports) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    for range in use_declarations(root) {
        for named in paths(&root[range]) {
            let (Some(name), Some(context)) = (
                named.name(),
                fleet_context_reached("fleet", &named.segments, reexports),
            ) else {
                continue;
            };
            if context != "fleet" {
                found.insert(name.to_owned(), context);
            }
        }
    }
    found
}

/// What the shipped code `src` of `module`, a ranked module of `fleet`, names at or above its own
/// context's rank (SRV-groups-ranked-stores-behind-ports §8 and §9): a method of `methods`, by the
/// context that defines it on `AppState`, called on `self`, `Self::` or `AppState::`; a path or a
/// `use` that leads into such a context, through a re-export or not; and, in the root, a name its
/// `use` declarations bring in from one, in `imports`. The root's own `pub use` declarations are
/// not its code.
///
/// Its limits, which review covers (SRV-groups-ranked-stores-behind-ports, *Consequences*):
/// - it resolves `super::` from the file's module, so a `mod` with a body inside a context,
///   outside the tests, would have its paths resolved one level off; no context has one;
/// - it collects methods from blocks written `impl AppState` or `impl … for AppState` alone, not
///   from `impl super::AppState` or `impl crate::fleet::AppState`;
/// - it resolves calls on `self`, `Self::` and `AppState::` alone, so a call on another binding
///   of `AppState` (`state.place_all()`) is not seen;
/// - it resolves calls of `AppState`'s methods alone, so a method a context defines on another
///   type of the state, called through a field (`self.kept.forget(..)`), is not seen; matching
///   such calls by name would take every `lock` or `remove` of the standard library for one.
fn rank_breaches(
    module: &str,
    src: &str,
    methods: &BTreeMap<String, String>,
    imports: &BTreeMap<String, String>,
    reexports: &Reexports,
) -> Vec<String> {
    let Some(own) = fleet_context(module) else {
        return Vec::new();
    };
    let rank = fleet_rank(&own).expect("a ranked module");
    let above = |context: &str| context != own && fleet_rank(context).is_some_and(|r| r >= rank);
    let mut tokens = tokenize(src);
    if own == "fleet" {
        tokens = split_reexports(tokens).0;
    }
    let mut found = Vec::new();
    // Calls of a method a context above defines: on `self` and `Self::` within an
    // `impl AppState` block, where they are `AppState`, and on `AppState::` anywhere. A method
    // named as a function value (`Self::f`, `.map(AppState::f)`) counts; after `self.` only a
    // call does, which tells a method from a field.
    let blocks = app_state_blocks(&tokens);
    for (i, w) in tokens.windows(4).enumerate() {
        let in_impl = || blocks.iter().any(|b| b.contains(&i));
        let receiver = match (&w[0].0, &w[1].0) {
            (Token::Ident(r), Token::Punct('.')) if r == "self" => in_impl(),
            (Token::Ident(r), Token::PathSep) if r == "Self" => in_impl(),
            (Token::Ident(r), Token::PathSep) => r == "AppState",
            _ => false,
        };
        let called =
            w[1].0 != Token::Punct('.') || matches!(w[3].0, Token::Punct('(') | Token::PathSep);
        if let (true, true, Token::Ident(method)) = (receiver, called, &w[2].0) {
            if let Some(context) = methods.get(method).filter(|c| above(c)) {
                found.push(format!("{module}:{}: calls {method} of {context}", w[2].1));
            }
        }
    }
    // Paths and `use` declarations that lead into a context above.
    for Named { segments, line, .. } in paths(&tokens) {
        if let Some(context) =
            fleet_context_reached(module, &segments, reexports).filter(|c| above(c))
        {
            found.push(format!(
                "{module}:{line}: names {} of {context}",
                segments.join("::")
            ));
        }
    }
    // Names of a context the root's `use` declarations bring in, named by the root's own code. A
    // context could reach them only through `use super::*`, which `clippy::wildcard_imports`,
    // denied in `fleet`, refuses; its named imports are paths, judged above.
    if own == "fleet" {
        let declared = use_declarations(&tokens);
        for (i, (token, line)) in tokens.iter().enumerate() {
            let Token::Ident(name) = token else { continue };
            let qualified = i > 0 && matches!(tokens[i - 1].0, Token::PathSep | Token::Punct('.'));
            if qualified || declared.iter().any(|r| r.contains(&i)) {
                continue;
            }
            if let Some(context) = imports.get(name).filter(|c| above(c)) {
                found.push(format!(
                    "{module}:{line}: names {name} of {context}, through the root"
                ));
            }
        }
    }
    found
}

/// Each context of the Server's fleet core names only the contexts ranked below it, and the
/// module root names none: no call on `self`, `Self::` or `AppState::` to a method another context
/// defines at or above the caller's rank, and no path, `use` or name through the root that leads
/// into one. Every submodule of `fleet` outside the tests has a rank.
///
/// Verifies: SRV-groups-ranked-stores-behind-ports
#[test]
fn each_fleet_context_names_only_the_contexts_ranked_below_it() {
    let reexports = reexports();
    let src = crates_dir().join("fleet-server").join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    files.sort();
    let mut ranked = Vec::new();
    let mut unranked = Vec::new();
    for file in files {
        let module = module_path(&src, &file);
        let Some(context) = fleet_context(&module) else {
            continue;
        };
        if FLEET_TEST_ONLY.contains(&context.as_str()) {
            continue;
        }
        if fleet_rank(&context).is_none() {
            unranked.push(module);
            continue;
        }
        ranked.push((module, fs::read_to_string(&file).unwrap()));
    }
    assert!(
        unranked.is_empty(),
        "submodules of fleet without a rank in FLEET_RANKS: {unranked:#?}"
    );
    let gone: Vec<&str> = FLEET_RANKS
        .iter()
        .copied()
        .filter(|c| {
            !ranked
                .iter()
                .any(|(m, _)| fleet_context(m).as_deref() == Some(*c))
        })
        .collect();
    assert!(
        gone.is_empty(),
        "contexts of FLEET_RANKS without a source file: {gone:?}"
    );
    let mut methods = BTreeMap::new();
    let mut imports = BTreeMap::new();
    for (module, text) in &ranked {
        let tokens = tokenize(text);
        let context = fleet_context(module).unwrap();
        for method in app_state_methods(&tokens) {
            methods.insert(method, context.clone());
        }
        if module == "fleet" {
            imports = fleet_root_imports(&tokens, &reexports);
        }
    }
    let found: Vec<String> = ranked
        .iter()
        .flat_map(|(module, text)| rank_breaches(module, text, &methods, &imports, &reexports))
        .collect();
    assert!(
        found.is_empty(),
        "a context of fleet names one ranked at or above it: {found:#?}"
    );
}

/// The check the rank test stands on: a call on `self`, `Self::` and `AppState::`, a path, and a
/// name through the root, each judged by the rank of the context it reaches; and the same in test
/// code, in a string, and in the root's `pub use`, left alone.
#[test]
fn the_rank_check_finds_a_context_naming_one_above_it() {
    let reexports: Reexports = [(
        ("fleet-server", "fleet".to_owned(), "bad_request".to_owned()),
        Target::Internal(
            "fleet-server",
            vec!["fleet".into(), "approval".into(), "bad_request".into()],
        ),
    )]
    .into_iter()
    .collect();
    let methods: BTreeMap<String, String> = [
        ("issue", "fleet::approval"),
        ("place_all", "fleet::placement"),
        ("take_row", "fleet::ownership"),
    ]
    .into_iter()
    .map(|(m, c)| (m.to_owned(), c.to_owned()))
    .collect();
    let imports: BTreeMap<String, String> = [("Placement", "fleet::placement")]
        .into_iter()
        .map(|(m, c)| (m.to_owned(), c.to_owned()))
        .collect();
    let ownership = r##"
        impl AppState {
            fn f(&self) { self.take_row(); Self::issue(); AppState::place_all(); }
            fn g(&self) { let _ = super::session::bad_request(); let _ = "self.issue()"; }
            fn h(&self) { let _ = xs.map(AppState::issue); let _ = self.issue; }
            fn k(&self) { let _ = super::bad_request(""); }
        }
        #[cfg(test)]
        mod tests { fn t(s: &AppState) { s.issue(); super::session::bad_request(); } }
    "##;
    let found = rank_breaches(
        "fleet::ownership",
        ownership,
        &methods,
        &imports,
        &reexports,
    );
    assert_eq!(found.len(), 4, "{found:#?}");
    assert!(found[0].contains("calls issue of fleet::approval"));
    assert!(found[1].contains("calls issue of fleet::approval"));
    assert!(found[2].contains("names super::session::bad_request of fleet::session"));
    // A name the root re-exports is judged by where it really is.
    assert!(found[3].contains("names super::bad_request of fleet::approval"));
    // A trait's block for `AppState` defines methods too; a `for` loop opens none.
    let blocks = r##"
        impl std::fmt::Display for AppState {
            fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { Ok(()) }
        }
        impl AppState { fn g(&self) { for x in y { let _ = x; } } }
    "##;
    assert_eq!(app_state_methods(&tokenize(blocks)), ["fmt", "g"]);
    // The root names no context; its `pub use` of one keeps a public path.
    let root = r##"
        mod placement;
        pub use placement::Placement;
        use placement::Groups;
        struct AgentRecord { placement: Placement }
        impl AppState { fn new() { let _ = Self::place_all; } }
    "##;
    let found = rank_breaches("fleet", root, &methods, &imports, &reexports);
    assert_eq!(found.len(), 3, "{found:#?}");
    assert!(found[0].contains("calls place_all of fleet::placement"));
    assert!(found[1].contains("names placement::Groups of fleet::placement"));
    assert!(found[2].contains("names Placement of fleet::placement, through the root"));
}

// --- The post-quantum feature in hivevm-pki and hivevm-tls alone
// ----------------------------------

/// The products: every workspace crate but `hivevm-pki` and `hivevm-tls`, the two whose code
/// changes with `post-quantum` (SEC-post-quantum-hybrid §1, §2).
const PRODUCTS: &[&str] = &[
    "hivevm-opamp",
    "hivevm-opamp-connect",
    "hivevm-transport",
    "hivevm-nofollow",
    "hivevm-archive",
    "hivevm-release",
    "fleet-protocol",
    "fleet-core",
    "fleet-server",
    "fleet-server-ha",
    "fleet-agent",
    "fleet-tools",
];

/// The programs, each with a `post-quantum` feature that forwards to [`FORWARDING`] and gates no
/// code of its own (SEC-post-quantum-hybrid §3).
const PROGRAMS: &[&str] = &[
    "fleet-agent",
    "fleet-server",
    "fleet-server-ha",
    "fleet-tools",
];

/// What a program's `post-quantum` feature names, and nothing else
/// (SEC-post-quantum-hybrid §3).
const FORWARDING: &[&str] = &["hivevm-pki/post-quantum", "hivevm-tls/post-quantum"];

/// The crates only `hivevm-pki` and `hivevm-tls` take, behind the feature: no product names one as
/// a normal or build dependency (SEC-post-quantum-hybrid §2).
const POST_QUANTUM_CRATES: &[&str] = &["ml-dsa", "x509-cert", "libcrux-ml-kem"];

/// The line of each `feature = "post-quantum"` the Rust source `src` names, in a `cfg`, a `cfg!`, a
/// `cfg_attr` or anywhere else as tokens; a literal or a comment that quotes it is none.
fn names_the_feature(src: &str) -> Vec<usize> {
    fn walk(stream: TokenStream, out: &mut Vec<usize>) {
        let trees: Vec<TokenTree> = stream.into_iter().collect();
        for (i, tree) in trees.iter().enumerate() {
            if let TokenTree::Group(group) = tree {
                walk(group.stream(), out);
            }
            let named = matches!(tree, TokenTree::Ident(ident) if ident == "feature")
                && matches!(trees.get(i + 1), Some(TokenTree::Punct(p)) if p.as_char() == '=')
                && matches!(trees.get(i + 2), Some(TokenTree::Literal(l))
                    if l.to_string() == "\"post-quantum\"");
            if named {
                out.push(tree.span().start().line);
            }
        }
    }
    let stream: TokenStream = src.parse().expect("the source lexes");
    let mut out = Vec::new();
    walk(stream, &mut out);
    out
}

/// The package a dependency table's entry `key = value` names: its `package`, or that of the
/// workspace's entry it inherits from `inherited`, else its key.
fn package_named<'a>(key: &'a str, value: &'a toml::Value, inherited: &'a toml::Table) -> &'a str {
    let inherits = value.get("workspace").and_then(toml::Value::as_bool) == Some(true);
    value
        .get("package")
        .and_then(toml::Value::as_str)
        .or_else(|| {
            inherits
                .then(|| inherited.get(key)?.get("package")?.as_str())
                .flatten()
        })
        .unwrap_or(key)
}

/// What the manifest `manifest` of the product `krate` breaks of SEC-post-quantum-hybrid: a
/// `post-quantum` feature on a crate that is no program, a program's feature that is not
/// [`FORWARDING`], a crate of [`POST_QUANTUM_CRATES`] as a normal or build dependency, at the top
/// or for a target, and a test, example or bench target that requires the feature.
fn manifest_breaks(krate: &str, manifest: &str, inherited: &toml::Table) -> Vec<String> {
    let manifest: toml::Table = manifest.parse().expect("the manifest parses");
    let mut found = Vec::new();
    let feature = manifest
        .get("features")
        .and_then(|f| f.get("post-quantum"))
        .and_then(toml::Value::as_array);
    match (PROGRAMS.contains(&krate), feature) {
        (false, Some(_)) => found.push(format!(
            "crates/{krate}/Cargo.toml: declares a post-quantum feature, which only a program may"
        )),
        (true, None) => found.push(format!(
            "crates/{krate}/Cargo.toml: declares no post-quantum feature, which a program must"
        )),
        (true, Some(names)) => {
            let mut names: Vec<&str> = names.iter().filter_map(toml::Value::as_str).collect();
            names.sort_unstable();
            if names != FORWARDING {
                found.push(format!(
                    "crates/{krate}/Cargo.toml: its post-quantum feature names {names:?}, \
                     not {FORWARDING:?} alone"
                ));
            }
        }
        (false, None) => {}
    }
    let mut tables = vec![(String::new(), &manifest)];
    if let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) {
        for (cfg, target) in targets {
            if let Some(target) = target.as_table() {
                tables.push((format!("target.{cfg}."), target));
            }
        }
    }
    for (prefix, table) in tables {
        for kind in ["dependencies", "build-dependencies"] {
            let Some(deps) = table.get(kind).and_then(toml::Value::as_table) else {
                continue;
            };
            for (key, value) in deps {
                let package = package_named(key, value, inherited);
                if POST_QUANTUM_CRATES.contains(&package) {
                    found.push(format!(
                        "crates/{krate}/Cargo.toml: [{prefix}{kind}] names {package}"
                    ));
                }
            }
        }
    }
    for kind in ["test", "example", "bench"] {
        let targets = manifest.get(kind).and_then(toml::Value::as_array);
        for target in targets.into_iter().flatten() {
            let requires = target
                .get("required-features")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(toml::Value::as_str)
                .any(|f| f == "post-quantum" || f.ends_with("/post-quantum"));
            if requires {
                let name = target.get("name").and_then(toml::Value::as_str);
                found.push(format!(
                    "crates/{krate}/Cargo.toml: [[{kind}]] {} requires post-quantum",
                    name.unwrap_or("?")
                ));
            }
        }
    }
    found
}

/// No source, test, example or build script of a product names `feature = "post-quantum"`
/// (SEC-post-quantum-hybrid §2).
/// Verifies: SEC-post-quantum-hybrid
#[test]
fn no_product_names_the_post_quantum_feature_in_code() {
    let mut found = Vec::new();
    for krate in PRODUCTS {
        let mut files = Vec::new();
        rust_files(&crates_dir().join(krate), &mut files);
        files.sort();
        for file in files {
            let src = fs::read_to_string(&file).unwrap();
            let shown = file
                .strip_prefix(crates_dir())
                .unwrap()
                .display()
                .to_string();
            found.extend(
                names_the_feature(&src)
                    .into_iter()
                    .map(|line| format!("crates/{shown}:{line}")),
            );
        }
    }
    assert!(
        found.is_empty(),
        "a product names the post-quantum feature, which only hivevm-pki and hivevm-tls may \
         (SEC-post-quantum-hybrid §2): {found:#?}"
    );
}

/// The feature lives in `hivevm-pki` and `hivevm-tls`: every other workspace crate is a product;
/// only the programs declare the feature, as the forwarding alone; no product takes `ml-dsa`,
/// `x509-cert` or `libcrux-ml-kem` as a normal or build dependency; and no test target of one
/// requires the feature (SEC-post-quantum-hybrid §2, §3).
/// Verifies: SEC-post-quantum-hybrid
#[test]
fn the_products_declare_no_post_quantum_code_and_the_programs_only_forward() {
    let mut classified: BTreeSet<String> = PRODUCTS.iter().map(|p| p.to_string()).collect();
    classified.extend(["hivevm-pki".to_string(), "hivevm-tls".to_string()]);
    assert_eq!(
        workspace_packages(),
        classified,
        "each workspace crate is a product or one of hivevm-pki and hivevm-tls"
    );
    let inherited = workspace_dependencies();
    let mut found = Vec::new();
    for krate in PRODUCTS {
        let path = crates_dir().join(krate).join("Cargo.toml");
        let manifest =
            fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        found.extend(manifest_breaks(krate, &manifest, &inherited));
    }
    assert!(found.is_empty(), "{found:#?}");
}

/// Whose run-time answer a capability check is given: `hivevm-pki`'s, whether the build carries
/// ML-DSA-65, or `hivevm-tls`'s, whether it verifies and loads ML-DSA-65 in TLS.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Answer {
    Pki,
    Tls,
}

impl Answer {
    fn call(self) -> &'static str {
        match self {
            Answer::Pki => "hivevm_pki::ml_dsa::available()",
            Answer::Tls => "hivevm_tls::ml_dsa::available()",
        }
    }
}

/// The parameter a capability check takes the answer by.
const CAPABILITY: &str = "ml_dsa_65";

/// Every capability check of the products, by crate and function name, and the answer production
/// code must pass it (SEC-post-quantum-hybrid §5). A check is a function of shipped code with
/// the parameter `ml_dsa_65: bool`; a new one fails until it is given its answer here, and an entry
/// whose function is gone fails until it is removed. The checks of a package or floor signature
/// and of `opamp-fleetctl`'s options take `hivevm-pki`'s answer; those of the TLS material, the
/// client CA and the requests it signs take `hivevm-tls`'s, which the Server's start passes them.
const CAPABILITY_CHECKS: &[(&str, &str, Answer)] = &[
    ("hivevm-transport", "rustls_config", Answer::Tls),
    ("fleet-server", "check_ml_dsa_key", Answer::Pki),
    ("fleet-server", "check", Answer::Tls),
    ("fleet-server", "check_secure", Answer::Tls),
    ("fleet-server", "server_tls", Answer::Tls),
    ("fleet-server", "is_ml_dsa", Answer::Tls),
    ("fleet-server", "kind_of_ca", Answer::Tls),
    ("fleet-server", "from_config", Answer::Tls),
    ("fleet-server", "from_config_on", Answer::Tls),
    ("fleet-server", "for_server", Answer::Tls),
    ("fleet-server", "check_claims", Answer::Tls),
    ("fleet-server", "enrolment_request", Answer::Tls),
    ("fleet-server", "read_request", Answer::Tls),
    ("fleet-agent", "checked", Answer::Pki),
    ("fleet-agent", "in_dir", Answer::Pki),
    ("fleet-agent", "with_ml_dsa_key", Answer::Pki),
    ("fleet-tools", "run", Answer::Pki),
    ("fleet-tools", "refuse_ml_dsa", Answer::Pki),
];

/// A function as its definition shows it: the crate, the name, whether it takes `self`, how many
/// other parameters it takes, and, for a capability check, where among them the answer is.
#[derive(Clone, Debug, PartialEq)]
struct Check {
    krate: String,
    name: String,
    receiver: bool,
    params: usize,
    at: Option<usize>,
}

/// The functions the shipped code `file` of `krate` defines, each a capability check where its
/// signature takes the parameter [`CAPABILITY`].
fn signatures(krate: &str, file: &syn::File) -> Vec<Check> {
    struct Signatures<'a>(&'a str, Vec<Check>);
    impl<'ast> syn::visit::Visit<'ast> for Signatures<'_> {
        fn visit_signature(&mut self, sig: &'ast syn::Signature) {
            let receiver = sig
                .inputs
                .iter()
                .any(|arg| matches!(arg, syn::FnArg::Receiver(_)));
            let typed: Vec<&syn::PatType> = sig
                .inputs
                .iter()
                .filter_map(|arg| match arg {
                    syn::FnArg::Typed(typed) => Some(typed),
                    syn::FnArg::Receiver(_) => None,
                })
                .collect();
            self.1.push(Check {
                krate: self.0.to_string(),
                name: sig.ident.to_string(),
                receiver,
                params: typed.len(),
                at: typed.iter().position(|t| binds(&t.pat, CAPABILITY)),
            });
            syn::visit::visit_signature(self, sig);
        }
    }
    let mut found = Signatures(krate, Vec::new());
    syn::visit::Visit::visit_file(&mut found, file);
    found.1
}

/// Whether the pattern `pat` binds `name` alone.
fn binds(pat: &syn::Pat, name: &str) -> bool {
    match pat {
        syn::Pat::Ident(ident) => ident.ident == name,
        syn::Pat::Type(typed) => binds(&typed.pat, name),
        _ => false,
    }
}

/// The answer `expr` is, if it is the call of one: `hivevm_pki::ml_dsa::available()` or
/// `hivevm_tls::ml_dsa::available()`, by its whole path.
fn answer_called(expr: &syn::Expr) -> Option<Answer> {
    let syn::Expr::Call(call) = unparen(expr) else {
        return None;
    };
    let syn::Expr::Path(path) = unparen(&call.func) else {
        return None;
    };
    let segments: Vec<String> = path
        .path
        .segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect();
    if !call.args.is_empty() || path.qself.is_some() {
        return None;
    }
    match segments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["hivevm_pki", "ml_dsa", "available"] => Some(Answer::Pki),
        ["hivevm_tls", "ml_dsa", "available"] => Some(Answer::Tls),
        _ => None,
    }
}

/// `expr` without the parentheses and invisible groups around it.
fn unparen(expr: &syn::Expr) -> &syn::Expr {
    match expr {
        syn::Expr::Paren(inner) => unparen(&inner.expr),
        syn::Expr::Group(inner) => unparen(&inner.expr),
        other => other,
    }
}

/// The types whose own methods read `self.ml_dsa_65` in the shipped code `file`: the holders of
/// a capability answer. A field of that name on another type, as the ML-DSA-65 half of a
/// signature pair, is no answer.
fn holders(file: &syn::File) -> BTreeSet<String> {
    struct Holders(Option<String>, BTreeSet<String>);
    impl<'ast> syn::visit::Visit<'ast> for Holders {
        fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
            let outer = self.0.replace(type_name(&item.self_ty).unwrap_or_default());
            syn::visit::visit_item_impl(self, item);
            self.0 = outer;
        }
        fn visit_expr_field(&mut self, field: &'ast syn::ExprField) {
            if reads_held(field) {
                if let Some(name) = self.0.clone().filter(|n| !n.is_empty()) {
                    self.1.insert(name);
                }
            }
            syn::visit::visit_expr_field(self, field);
        }
    }
    let mut found = Holders(None, BTreeSet::new());
    syn::visit::Visit::visit_file(&mut found, file);
    found.1
}

/// The last segment of the path `ty` names, as an `impl` block names its type.
fn type_name(ty: &syn::Type) -> Option<String> {
    match ty {
        syn::Type::Path(path) => path.path.segments.last().map(|s| s.ident.to_string()),
        _ => None,
    }
}

/// Whether `field` is `self.ml_dsa_65`.
fn reads_held(field: &syn::ExprField) -> bool {
    matches!(unparen(&field.base), syn::Expr::Path(path) if path.path.is_ident("self"))
        && matches!(&field.member, syn::Member::Named(m) if m == CAPABILITY)
}

/// What the innermost function around a call knows of [`CAPABILITY`]: the answer it takes as a
/// check of its own, which it may pass on, and what a `let` of that name in its body binds.
#[derive(Clone, Default)]
struct Scope {
    forwards: Option<Answer>,
    bound: Vec<Option<Answer>>,
}

/// Each call in the shipped code `file` of `krate` of a capability check of `checks` whose
/// capability argument is not the answer the check is due, by its line in `shown`. An argument
/// passes when it is that answer's call; the parameter [`CAPABILITY`] of the function around it,
/// itself a check due the same answer; a `let` of that name bound to the call; or a value the type
/// holds as `self.ml_dsa_65`, which no struct literal of shipped code sets to `true` for a type of
/// `holders`; a field of that name on another type is no answer and is not read. A call
/// matches a function of `checks` by its name and its count of arguments, in `krate` or a crate of
/// `visible`. The reader knows no types: where a function that is no check matches the call too,
/// as `check` does, the call is judged only when its argument is a capability's, a `bool` literal,
/// an answer or that name.
fn capability_breaks(
    krate: &str,
    shown: &str,
    file: &syn::File,
    checks: &[Check],
    due: &dyn Fn(&str, &str) -> Option<Answer>,
    visible: &[String],
    holders: &BTreeSet<String>,
) -> Vec<String> {
    struct Calls<'a> {
        krate: &'a str,
        shown: &'a str,
        checks: &'a [Check],
        due: &'a dyn Fn(&str, &str) -> Option<Answer>,
        visible: &'a [String],
        holders: &'a BTreeSet<String>,
        within: Option<String>,
        scopes: Vec<Scope>,
        found: Vec<String>,
    }
    impl Calls<'_> {
        fn enter(&mut self, sig: &syn::Signature, block: &syn::Block) {
            struct Lets(Vec<Option<Answer>>);
            impl<'ast> syn::visit::Visit<'ast> for Lets {
                fn visit_local(&mut self, local: &'ast syn::Local) {
                    if binds(&local.pat, CAPABILITY) {
                        self.0
                            .push(local.init.as_ref().and_then(|i| answer_called(&i.expr)));
                    }
                    syn::visit::visit_local(self, local);
                }
            }
            let takes = sig.inputs.iter().any(
                |arg| matches!(arg, syn::FnArg::Typed(typed) if binds(&typed.pat, CAPABILITY)),
            );
            let mut lets = Lets(Vec::new());
            syn::visit::Visit::visit_block(&mut lets, block);
            self.scopes.push(Scope {
                forwards: takes
                    .then(|| (self.due)(self.krate, &sig.ident.to_string()))
                    .flatten(),
                bound: lets.0,
            });
        }

        fn judge(&mut self, name: &str, args: Vec<&syn::Expr>, method: bool, line: usize) {
            let mut matched: Vec<(usize, Answer)> = Vec::new();
            let mut other = false;
            for check in self.checks {
                let reachable = check.krate == self.krate || self.visible.contains(&check.krate);
                let shift = if method == check.receiver && check.params == args.len() {
                    Some(0)
                } else if !method && check.receiver && check.params + 1 == args.len() {
                    Some(1)
                } else {
                    None
                };
                if check.name != name || !reachable || shift.is_none() {
                    continue;
                }
                match (check.at, (self.due)(&check.krate, &check.name)) {
                    (Some(at), Some(answer)) => {
                        let at = at + shift.unwrap_or(0);
                        if !matched.contains(&(at, answer)) {
                            matched.push((at, answer));
                        }
                    }
                    _ => other = true,
                }
            }
            let (at, answer) = match matched[..] {
                [] => return,
                [one] => one,
                _ => {
                    self.found.push(format!(
                        "{}:{line}: `{name}` matches checks that differ in their answer or \
                         its place: {matched:?}",
                        self.shown
                    ));
                    return;
                }
            };
            let arg = unparen(args[at]);
            let scope = self.scopes.last().cloned().unwrap_or_default();
            let given = answer_called(arg).or_else(|| match arg {
                syn::Expr::Path(path) if path.path.is_ident(CAPABILITY) => {
                    scope.forwards.or_else(|| match scope.bound[..] {
                        [Some(bound)] => Some(bound),
                        _ => None,
                    })
                }
                _ => None,
            });
            let held = matches!(arg, syn::Expr::Field(field) if reads_held(field));
            let capability = matches!(
                arg,
                syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Bool(_),
                    ..
                })
            ) || answer_called(arg).is_some()
                || matches!(arg, syn::Expr::Path(path) if path.path.is_ident(CAPABILITY));
            if held || given == Some(answer) || (other && !capability) {
                return;
            }
            self.found.push(format!(
                "{}:{line}: `{name}` is passed `{}`, not {}",
                self.shown,
                arg.to_token_stream(),
                answer.call()
            ));
        }
    }
    impl<'ast> syn::visit::Visit<'ast> for Calls<'_> {
        fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
            let outer = std::mem::replace(&mut self.within, type_name(&item.self_ty));
            syn::visit::visit_item_impl(self, item);
            self.within = outer;
        }
        fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
            self.enter(&item.sig, &item.block);
            syn::visit::visit_item_fn(self, item);
            self.scopes.pop();
        }
        fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
            self.enter(&item.sig, &item.block);
            syn::visit::visit_impl_item_fn(self, item);
            self.scopes.pop();
        }
        fn visit_trait_item_fn(&mut self, item: &'ast syn::TraitItemFn) {
            if let Some(block) = &item.default {
                self.enter(&item.sig, block);
                syn::visit::visit_trait_item_fn(self, item);
                self.scopes.pop();
            } else {
                syn::visit::visit_trait_item_fn(self, item);
            }
        }
        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            if let syn::Expr::Path(path) = unparen(&call.func) {
                if let Some(last) = path.path.segments.last() {
                    let line = last.ident.span().start().line;
                    self.judge(
                        &last.ident.to_string(),
                        call.args.iter().collect(),
                        false,
                        line,
                    );
                }
            }
            syn::visit::visit_expr_call(self, call);
        }
        fn visit_expr_struct(&mut self, literal: &'ast syn::ExprStruct) {
            let named = literal.path.segments.last().map(|s| s.ident.to_string());
            let named = match named.as_deref() {
                Some("Self") => self.within.clone(),
                _ => named,
            };
            let holds = named.is_some_and(|n| self.holders.contains(&n));
            for field in literal.fields.iter().filter(|_| holds) {
                let syn::Member::Named(member) = &field.member else {
                    continue;
                };
                if member != CAPABILITY {
                    continue;
                }
                let value = unparen(&field.expr);
                let present = matches!(value,
                    syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Bool(b), .. }) if b.value);
                if present {
                    let line = member.span().start().line;
                    self.found.push(format!(
                        "{}:{line}: the field `{CAPABILITY}` is set to `true`, not a run-time \
                         answer",
                        self.shown
                    ));
                }
            }
            syn::visit::visit_expr_struct(self, literal);
        }
        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            let line = call.method.span().start().line;
            self.judge(
                &call.method.to_string(),
                call.args.iter().collect(),
                true,
                line,
            );
            syn::visit::visit_expr_method_call(self, call);
        }
    }
    let mut calls = Calls {
        krate,
        shown,
        checks,
        due,
        visible,
        holders,
        within: None,
        scopes: Vec::new(),
        found: Vec::new(),
    };
    syn::visit::Visit::visit_file(&mut calls, file);
    calls.found
}

/// The answer [`CAPABILITY_CHECKS`] gives the check `name` of `krate`.
fn due_answer(krate: &str, name: &str) -> Option<Answer> {
    CAPABILITY_CHECKS
        .iter()
        .find(|(k, n, _)| *k == krate && *n == name)
        .map(|(_, _, answer)| *answer)
}

/// The workspace crates the manifest of `krate` names as normal dependencies, at the top or for a
/// target, by package name.
fn workspace_dependencies_of(krate: &str, inherited: &toml::Table) -> Vec<String> {
    let manifest = read_manifest(crates_dir().join(krate).join("Cargo.toml"));
    let workspace = workspace_packages();
    let mut tables = vec![&manifest];
    if let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) {
        tables.extend(targets.values().filter_map(toml::Value::as_table));
    }
    let mut found = Vec::new();
    for table in tables {
        if let Some(deps) = table.get("dependencies").and_then(toml::Value::as_table) {
            for (key, value) in deps {
                let package = package_named(key, value, inherited);
                if workspace.contains(package) {
                    found.push(package.to_string());
                }
            }
        }
    }
    found
}

/// Production code passes each capability check the run-time answer of `hivevm-pki` or `hivevm-tls`
/// the check is due, never a literal, so a build without the feature refuses as today and one
/// with it does not (SEC-post-quantum-hybrid §5). Every check the products' shipped code
/// defines has its answer in [`CAPABILITY_CHECKS`], and every entry there names a check.
/// Verifies: SEC-post-quantum-hybrid
#[test]
fn production_passes_each_capability_check_its_run_time_answer() {
    let inherited = workspace_dependencies();
    let mut files = Vec::new();
    let mut checks = Vec::new();
    let mut held = BTreeSet::new();
    for krate in PRODUCTS {
        for (path, file) in source::production_files(&crates_dir().join(krate).join("src")) {
            checks.extend(signatures(krate, &file));
            held.extend(holders(&file));
            files.push((*krate, path, file));
        }
    }
    let defined: BTreeSet<(String, String)> = checks
        .iter()
        .filter(|c| c.at.is_some())
        .map(|c| (c.krate.clone(), c.name.clone()))
        .collect();
    let listed: BTreeSet<(String, String)> = CAPABILITY_CHECKS
        .iter()
        .map(|(k, n, _)| (k.to_string(), n.to_string()))
        .collect();
    assert_eq!(
        defined, listed,
        "each check that takes `ml_dsa_65: bool` has its answer in CAPABILITY_CHECKS, and each \
         entry there names one"
    );
    let mut found = Vec::new();
    for (krate, path, file) in &files {
        let shown = path
            .strip_prefix(crates_dir())
            .unwrap()
            .display()
            .to_string();
        let visible = workspace_dependencies_of(krate, &inherited);
        found.extend(capability_breaks(
            krate,
            &format!("crates/{shown}"),
            file,
            &checks,
            &due_answer,
            &visible,
            &held,
        ));
    }
    assert!(
        found.is_empty(),
        "production code passes a capability check something other than its run-time answer \
         (SEC-post-quantum-hybrid §5): {found:#?}"
    );
}

/// The feature reader finds `feature = "post-quantum"` in a `cfg`, a `cfg!` and a `cfg_attr`, by
/// line, and not in a literal, a comment or another feature.
#[test]
fn the_feature_reader_finds_a_cfg_a_cfg_macro_and_a_cfg_attr() {
    let src = r##"
#[cfg(feature = "post-quantum")]
fn a() {}
fn b() -> bool { cfg!(all(unix, feature = "post-quantum")) }
#[cfg_attr(feature = "post-quantum", allow(dead_code))]
fn c() {}
// #[cfg(feature = "post-quantum")]
/// feature = "post-quantum"
fn d() -> &'static str { "feature = \"post-quantum\"" }
#[cfg(feature = "issue")]
fn e() {}
"##;
    assert_eq!(names_the_feature(src), [2, 4, 5]);
}

/// The manifest reader finds a feature on a crate that is no program, a program's feature naming a
/// third crate, a program without the feature, each crate of the feature as a normal or build
/// dependency, under a rename and for a target too, and a test target that requires the feature;
/// it lets a development dependency name them.
#[test]
fn the_manifest_reader_finds_a_feature_a_dependency_and_a_test_target() {
    let inherited: toml::Table = "pq = { package = \"libcrux-ml-kem\", version = \"0.0.4\" }"
        .parse()
        .unwrap();
    let product = r#"
[features]
post-quantum = ["hivevm-pki/post-quantum"]

[dependencies]
ml-dsa = "0.1"
cert = { package = "x509-cert", version = "0.3" }

[target.'cfg(unix)'.build-dependencies]
pq = { workspace = true }

[dev-dependencies]
ml-dsa = "0.1"
x509-cert = "0.3"

[[test]]
name = "pq_e2e"
required-features = ["hivevm-tls/post-quantum"]

[[test]]
name = "plain"
required-features = ["server"]
"#;
    let found = manifest_breaks("fleet-core", product, &inherited);
    assert_eq!(found.len(), 5, "{found:#?}");
    assert!(found[0].contains("declares a post-quantum feature, which only a program may"));
    assert!(found[1].contains("[dependencies] names x509-cert"));
    assert!(found[2].contains("[dependencies] names ml-dsa"));
    assert!(found[3].contains("[target.cfg(unix).build-dependencies] names libcrux-ml-kem"));
    assert!(found[4].contains("[[test]] pq_e2e requires post-quantum"));
    let third = "[features]\npost-quantum = [\"hivevm-pki/post-quantum\", \
                 \"hivevm-tls/post-quantum\", \"fleet-core/post-quantum\"]\n";
    let found = manifest_breaks("fleet-server", third, &inherited);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].contains("its post-quantum feature names"),
        "{found:#?}"
    );
    let found = manifest_breaks("fleet-agent", "[features]\ndefault = []\n", &inherited);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains("declares no post-quantum feature, which a program must"));
    let forwarding = "[features]\npost-quantum = [\"hivevm-tls/post-quantum\", \
                      \"hivevm-pki/post-quantum\"]\n";
    assert!(manifest_breaks("fleet-tools", forwarding, &inherited).is_empty());
}

/// The capability reader finds a literal `true` passed to each of the Client's and the Server's
/// signature checks, a literal passed to a TLS check, and `hivevm-tls`'s answer where
/// `hivevm-pki`'s is due; it lets pass the answer due, a check forwarding its own parameter, a
/// `let` bound to the answer, a value the type holds, a call with another count of arguments, and
/// test code. It finds a struct literal that sets the field `ml_dsa_65` to `true`, not to `false`
/// or the parameter, on a type that holds the answer, by its name or as `Self`, and not on a type
/// whose field of that name is no answer, as a refusal of a signature pair. Where a function that
/// is no check shares a check's name and count, it still finds a literal; a function that takes
/// the parameter is a check, beside such a field.
#[test]
fn the_capability_reader_finds_a_literal_and_the_wrong_answer() {
    let src = r##"
fn main() {
    let config = config.checked(path, true);
    let packages = PackagesConfig::check_ml_dsa_key(&packages, true);
    let beside = Beside::in_dir(dir, true);
    let floors = floors.with_ml_dsa_key(key, hivevm_tls::ml_dsa::available());
    let tls = planes.agent.rustls_config(false);
    let fine = config.checked(path, hivevm_pki::ml_dsa::available());
    let ml_dsa_65 = hivevm_tls::ml_dsa::available();
    let tls = planes.agent.rustls_config(ml_dsa_65);
    let other = client.rustls_config();
    let named = attribute.check(value);
    let start = config.check(true);
}
impl Beside {
    fn in_dir(dir: &Path, ml_dsa_65: bool) -> Self { Self::in_dir(dir, ml_dsa_65) }
    fn held(&self) { let _ = self.rustls_config(self.ml_dsa_65); }
}
impl Attribute {
    fn check(&self, value: &str) -> Result<(), String> { Ok(()) }
}
fn held(ml_dsa_65: bool) {
    let _ = Floors { ml_dsa_65: false };
    let _ = Floors { ml_dsa_65 };
    let _ = Ca { ml_dsa_65: true };
}
#[cfg(test)]
mod tests {
    fn t() { config.checked(path, true); }
}
impl Ca {
    fn kinds(&self) -> bool { self.ml_dsa_65 }
    fn fresh() -> Self { Self { ml_dsa_65: true } }
}
enum PairRefusal { Invalid { ed25519: bool, ml_dsa_65: bool } }
fn refused(ed25519: bool) -> PairRefusal { PairRefusal::Invalid { ed25519, ml_dsa_65: true } }
fn verify(pair: &[u8], ml_dsa_65: bool) {}
fn pairs() { verify(&[], true); }
"##;
    let file = source::shipped(src).expect("parses");
    let held = holders(&file);
    assert_eq!(
        held,
        BTreeSet::from(["Beside".to_string(), "Ca".to_string()])
    );
    let checks: Vec<Check> = [
        ("checked", true, 2, Some(1)),
        ("check_ml_dsa_key", true, 1, Some(0)),
        ("in_dir", false, 2, Some(1)),
        ("with_ml_dsa_key", true, 2, Some(1)),
        ("rustls_config", true, 1, Some(0)),
        ("check", true, 1, Some(0)),
        ("check", true, 1, None),
        ("verify", false, 2, Some(1)),
    ]
    .into_iter()
    .map(|(name, receiver, params, at)| Check {
        krate: "fleet-agent".into(),
        name: name.into(),
        receiver,
        params,
        at,
    })
    .collect();
    let due = |_: &str, name: &str| {
        Some(if name == "rustls_config" {
            Answer::Tls
        } else {
            Answer::Pki
        })
    };
    let found = capability_breaks("fleet-agent", "f.rs", &file, &checks, &due, &[], &held);
    assert_eq!(found.len(), 9, "{found:#?}");
    assert!(found[0].starts_with("f.rs:3: `checked` is passed `true`"));
    assert!(found[1].starts_with("f.rs:4: `check_ml_dsa_key` is passed `true`"));
    assert!(found[2].starts_with("f.rs:5: `in_dir` is passed `true`"));
    assert!(found[3].contains("`with_ml_dsa_key` is passed `hivevm_tls :: ml_dsa :: available ()`"));
    assert!(found[3].ends_with("not hivevm_pki::ml_dsa::available()"));
    assert!(found[4].starts_with("f.rs:7: `rustls_config` is passed `false`"));
    assert!(found[5].starts_with("f.rs:13: `check` is passed `true`"));
    assert!(found[6].starts_with("f.rs:25: the field `ml_dsa_65` is set to `true`"));
    assert!(found[7].starts_with("f.rs:33: the field `ml_dsa_65` is set to `true`"));
    assert!(found[8].starts_with("f.rs:38: `verify` is passed `true`"));
    // A check of a crate the caller does not depend on is not the function it calls.
    let elsewhere: Vec<Check> = checks
        .iter()
        .map(|c| Check {
            krate: "fleet-server".into(),
            ..c.clone()
        })
        .collect();
    let found = capability_breaks("fleet-agent", "f.rs", &file, &elsewhere, &due, &[], &held);
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(found[0].starts_with("f.rs:25: the field `ml_dsa_65` is set to `true`"));
    assert!(found[1].starts_with("f.rs:33: the field `ml_dsa_65` is set to `true`"));
    // The functions the reader finds, and among them the checks by their parameter.
    let defined = signatures("fleet-agent", &file);
    let found: Vec<(&str, bool, usize, Option<usize>)> = defined
        .iter()
        .map(|c| (c.name.as_str(), c.receiver, c.params, c.at))
        .collect();
    assert_eq!(
        found,
        [
            ("main", false, 0, None),
            ("in_dir", false, 2, Some(1)),
            ("held", true, 0, None),
            ("check", true, 1, None),
            ("held", false, 1, Some(0)),
            ("kinds", true, 0, None),
            ("fresh", false, 0, None),
            ("refused", false, 1, None),
            ("verify", false, 2, Some(1)),
            ("pairs", false, 0, None)
        ]
    );
}
