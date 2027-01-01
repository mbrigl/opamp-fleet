//! `opamp-fleetctl pki` — the fleet's certificates, made on the operator's machine
//! (OPS-operator-program-fleetctl).
//!
//! `token-init`, run on the Server host, makes the client CA's, the bootstrap CA's and the audit
//! key on the Server's PKCS#11 token instead, and `init --ca-keys-on-token` leaves those CAs to it
//! (OPS-operator-program-fleetctl §7 and §8).
//!
//! `init` makes the three certificate authorities — the server CA, the client CA and the bootstrap
//! CA — the Server's certificate and the package signing key; `server-cert` makes another server
//! certificate, for the Server or a Gateway; `bootstrap-ca` makes a new bootstrap CA to replace the
//! Server's; `status` says when the server CA in the offline directory ends. None of them makes a
//! host certificate, which a host obtains through enrolment alone
//! (SEC-admission-bootstrap-ca-optional), nor a bootstrap certificate, which the Server issues
//! (OPS-operator-program-fleetctl). The Server binary makes no CA and no server certificate; it
//! reads its own certificates' ends with its own `pki status`, by the same rule,
//! `hivevm_pki::ending`, in the same words, `fleet_protocol::pki_status`.

use std::path::{Path, PathBuf};

use clap::Subcommand;
use fleet_protocol::naming;
// The serial and the start every certificate gets, as the client CA's
// (OPS-operator-program-fleetctl §5).
use hivevm_nofollow::{create_private_dir, Existing};
use hivevm_pki::issue::{self, random_serial, Role, CLOCK_SKEW};
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, IsCa, Issuer, KeyPair,
    KeyUsagePurpose, SanType,
};
use time::{Duration, OffsetDateTime};
use x509_parser::prelude::{FromDer, X509Certificate};
use zeroize::Zeroizing;

/// The ML-DSA-65 CAs and server certificate (SEC-post-quantum-hybrid §45 to §47).
mod ml_dsa;

/// How long the server CA and the client CA live unless told otherwise
/// (OPS-operator-program-fleetctl §13).
pub const CA_DAYS: u32 = 3650;
/// How long the bootstrap CA lives unless told otherwise: its key is on the Server, and replacing
/// it touches nothing but the Server (OPS-operator-program-fleetctl §13).
pub const BOOTSTRAP_CA_DAYS: u32 = 365;
/// How long a server certificate lives unless told otherwise: within every browser's limit.
pub const SERVER_DAYS: u32 = 397;
/// The product the certificates are named for unless told otherwise
/// (OPS-operator-program-fleetctl §17).
pub const DEFAULT_PRODUCT: &str = naming::DEFAULT_PRODUCT;

/// The commands of `opamp-fleetctl pki` (OPS-operator-program-fleetctl §6,
/// PKG-versions-high-water-mark-floor §22).
#[derive(Subcommand)]
pub enum Command {
    /// Make a fleet's certificates from nothing: what the Server host needs into --server-dir,
    /// what stays with the operator into --offline-dir.
    Init {
        /// Receives the Server host's files and server.toml.fragment.
        #[arg(long)]
        server_dir: PathBuf,
        /// Receives the server CA with its key and supervisor.toml.fragment. Keep it off the
        /// Server host.
        #[arg(long)]
        offline_dir: PathBuf,
        /// A DNS name or IP address the Server is dialled by. Repeatable; at least one.
        #[arg(long = "name", value_name = "DNS|IP", required = true)]
        names: Vec<String>,
        /// Where the Server host's files will live; server.toml.fragment names them there.
        /// Default: the absolute path of --server-dir.
        #[arg(long)]
        server_path: Option<PathBuf>,
        /// Where a host's files will live; supervisor.toml.fragment names them there. Default: the
        /// absolute path of --offline-dir.
        #[arg(long)]
        host_path: Option<PathBuf>,
        /// The product the certificates are named for: letters, digits, space, '.' and '-', at
        /// most 40 characters.
        #[arg(long, default_value = DEFAULT_PRODUCT)]
        product: String,
        #[command(flatten)]
        organization: Organization,
        /// How long the server CA and the client CA live.
        #[arg(long, default_value_t = CA_DAYS)]
        ca_days: u32,
        /// How long the bootstrap CA lives.
        #[arg(long, default_value_t = BOOTSTRAP_CA_DAYS)]
        bootstrap_ca_days: u32,
        /// How long the server certificate lives.
        #[arg(long, default_value_t = SERVER_DAYS)]
        server_days: u32,
        /// Make neither the client CA nor the bootstrap CA: `pki token-init` makes both on the
        /// Server host's PKCS#11 token.
        #[arg(long)]
        ca_keys_on_token: bool,
        /// Make the ML-DSA-65 set too: the ML-DSA server CA, the ML-DSA client CA and the
        /// ML-DSA server certificate, server-ca.pem holding both server CAs and client-cas.pem
        /// both client CAs, the fragments naming the _ml_dsa keys; and the second, ML-DSA-65
        /// package signing key, its seed as package-signing-key-ml-dsa.seed and its public key as
        /// package-signing-key-ml-dsa.pub into --offline-dir, named in supervisor.toml.fragment
        /// (SEC-post-quantum-hybrid §45, SEC-post-quantum-hybrid §20).
        #[arg(long)]
        ml_dsa: bool,
    },
    /// On the Server host: make the client CA's, the bootstrap CA's and the audit key on its
    /// PKCS#11 token, and the two CA certificates and token.toml.fragment into --out.
    TokenInit {
        #[command(flatten)]
        token: crate::token::TokenOptions,
        /// Receives client-ca.pem, bootstrap-ca.pem and token.toml.fragment.
        #[arg(long)]
        out: PathBuf,
        /// The product the certificates are named for, as `init` was given it.
        #[arg(long, default_value = DEFAULT_PRODUCT)]
        product: String,
        #[command(flatten)]
        organization: Organization,
        /// How long the client CA lives.
        #[arg(long, default_value_t = CA_DAYS)]
        ca_days: u32,
        /// How long the bootstrap CA lives.
        #[arg(long, default_value_t = BOOTSTRAP_CA_DAYS)]
        bootstrap_ca_days: u32,
        /// Make the ML-DSA-65 client CA too, as files: client-ca-ml-dsa.pem,
        /// client-ca-ml-dsa-key.pem and client-cas.pem, which holds both client CAs
        /// (SEC-post-quantum-hybrid §45).
        #[arg(long)]
        ml_dsa: bool,
    },
    /// Make a server certificate from the offline server CA, for the Server or a Gateway.
    ServerCert {
        /// The directory `init` wrote --offline-dir to.
        #[arg(long)]
        offline_dir: PathBuf,
        /// A DNS name or IP address the certificate is dialled by. Repeatable; at least one.
        #[arg(long = "name", value_name = "DNS|IP", required = true)]
        names: Vec<String>,
        /// Receives server.pem and server-key.pem.
        #[arg(long)]
        out: PathBuf,
        /// Each replaces the server CA's own, which the certificate carries otherwise.
        #[command(flatten)]
        organization: Organization,
        /// How long the certificate lives; never past the server CA.
        #[arg(long, default_value_t = SERVER_DAYS)]
        days: u32,
        /// Sign an ML-DSA-65 certificate with the ML-DSA server CA instead, as server-ml-dsa.pem
        /// and server-ml-dsa-key.pem (SEC-post-quantum-hybrid §46).
        #[arg(long)]
        ml_dsa: bool,
    },
    /// Add the ML-DSA-65 set to an existing fleet: the ML-DSA server CA and server-cas.pem into
    /// --offline-dir, the ML-DSA client CA, the ML-DSA server certificate and client-cas.pem into
    /// --server-dir, each with a fragment. Overwrites nothing.
    AddMlDsa {
        /// The directory `init` wrote --offline-dir to; its server-ca.pem is read.
        #[arg(long)]
        offline_dir: PathBuf,
        /// Receives the Server host's new files and server-ml-dsa.toml.fragment.
        #[arg(long)]
        server_dir: PathBuf,
        /// The Server's [tls] client_ca_file, every client CA it trusts today. Default:
        /// client-ca.pem in --server-dir.
        #[arg(long)]
        client_ca_file: Option<PathBuf>,
        /// A DNS name or IP address the Server is dialled by. Repeatable; at least one.
        #[arg(long = "name", value_name = "DNS|IP", required = true)]
        names: Vec<String>,
        /// Where the Server host's files will live; the fragment names them there. Default: the
        /// absolute path of --server-dir.
        #[arg(long)]
        server_path: Option<PathBuf>,
        /// Where a host's files will live; the fragment names them there. Default: the absolute
        /// path of --offline-dir.
        #[arg(long)]
        host_path: Option<PathBuf>,
        /// The product the certificates are named for, as `init` was given it.
        #[arg(long, default_value = DEFAULT_PRODUCT)]
        product: String,
        #[command(flatten)]
        organization: Organization,
        /// How long the ML-DSA server CA and the ML-DSA client CA live.
        #[arg(long, default_value_t = CA_DAYS)]
        ca_days: u32,
        /// How long the ML-DSA server certificate lives.
        #[arg(long, default_value_t = SERVER_DAYS)]
        server_days: u32,
    },
    /// Make a new bootstrap CA to replace the Server's [enrolment] files.
    BootstrapCa {
        /// The product the CA is named for, as `init` was given it.
        #[arg(long, default_value = DEFAULT_PRODUCT)]
        product: String,
        #[command(flatten)]
        organization: Organization,
        /// Receives bootstrap-ca.pem, and bootstrap-ca-key.pem unless the key is made on a token.
        #[arg(long)]
        out: PathBuf,
        /// How long the CA lives.
        #[arg(long, default_value_t = BOOTSTRAP_CA_DAYS)]
        days: u32,
        /// On the Server host: make the key on the PKCS#11 token of this module, under a new
        /// label, with --token-label and --pin-file.
        #[arg(long, requires_all = ["token_label", "pin_file"])]
        pkcs11_module: Option<PathBuf>,
        /// The label of the token.
        #[arg(long, requires = "pkcs11_module")]
        token_label: Option<String>,
        /// The file holding the token's user PIN.
        #[arg(long, requires = "pkcs11_module")]
        pin_file: Option<PathBuf>,
    },
    /// Say when the server CAs in the offline directory end. Exits 0 when it is not ending, 1
    /// when it is, 2 when it has ended.
    Status {
        /// The directory `init` wrote --offline-dir to.
        #[arg(long)]
        offline_dir: PathBuf,
    },
    /// Write a bootstrap.p12's certificate and key as bootstrap.pem and bootstrap-key.pem, the key
    /// unencrypted and owner-only. The password is asked for with input hidden.
    P12Extract {
        /// The bootstrap.p12 the Server issued.
        file: PathBuf,
        /// Receives bootstrap.pem and bootstrap-key.pem.
        #[arg(long)]
        out: PathBuf,
        /// A file whose first line is the password, for use without a terminal.
        #[arg(long)]
        password_file: Option<PathBuf>,
    },
}

/// The organization a certificate names for audit (OPS-operator-program-fleetctl §18).
#[derive(clap::Args, Clone, Debug, Default)]
pub struct Organization {
    /// The organization (O) the certificates name: 1 to 64 characters.
    #[arg(long)]
    pub organization: Option<String>,
    /// The organizational unit (OU) the certificates name: 1 to 64 characters.
    #[arg(long)]
    pub organizational_unit: Option<String>,
}

impl Organization {
    /// Refuses a value outside its grammar.
    fn check(&self) -> Result<(), String> {
        for (flag, value) in [
            ("--organization", &self.organization),
            ("--organizational-unit", &self.organizational_unit),
        ] {
            if let Some(value) = value {
                naming::check_organization(value).map_err(|e| format!("{flag} {e}"))?;
            }
        }
        Ok(())
    }

    /// Each value of `self`, or else `other`'s.
    fn or(&self, other: &Organization) -> Organization {
        Organization {
            organization: self
                .organization
                .clone()
                .or_else(|| other.organization.clone()),
            organizational_unit: self
                .organizational_unit
                .clone()
                .or_else(|| other.organizational_unit.clone()),
        }
    }
}

impl Command {
    /// The ML-DSA option this command was given, which a build without ML-DSA-65 refuses
    /// (SEC-post-quantum-hybrid §32, SEC-post-quantum-hybrid §29).
    fn ml_dsa_option(&self) -> Option<&'static str> {
        match self {
            Command::Init { ml_dsa: true, .. } => Some("pki init --ml-dsa"),
            Command::TokenInit { ml_dsa: true, .. } => Some("pki token-init --ml-dsa"),
            Command::ServerCert { ml_dsa: true, .. } => Some("pki server-cert --ml-dsa"),
            Command::AddMlDsa { .. } => Some("pki add-ml-dsa"),
            _ => None,
        }
    }
}

/// Runs one `pki` command and answers the exit code. `ml_dsa_65` is whether the build carries
/// ML-DSA-65, as `hivevm_pki::ml_dsa::available` answers it.
///
/// # Errors
/// Returns the message to print when an ML-DSA option is given to a build without ML-DSA-65, an
/// option is invalid, a file exists or cannot be read, or writing fails.
pub fn run(command: Command, ml_dsa_65: bool) -> Result<u8, String> {
    // Refused before anything is read or made (SEC-post-quantum-hybrid §29,
    // SEC-post-quantum-hybrid §32).
    crate::package::refuse_ml_dsa(command.ml_dsa_option(), ml_dsa_65)?;
    let lines = match command {
        Command::Init {
            server_dir,
            offline_dir,
            names,
            server_path,
            host_path,
            product,
            organization,
            ca_days,
            bootstrap_ca_days,
            server_days,
            ca_keys_on_token,
            ml_dsa,
        } => init_with(
            &InitOptions {
                server_dir,
                offline_dir,
                server_path,
                host_path,
                product,
                organization,
                names,
                ca_days,
                bootstrap_ca_days,
                server_days,
                ca_keys_on_token,
            },
            ml_dsa,
        )?,
        Command::TokenInit {
            token,
            out,
            product,
            organization,
            ca_days,
            bootstrap_ca_days,
            ml_dsa,
        } => token_init(&TokenInitOptions {
            token,
            out,
            product,
            organization,
            ca_days,
            bootstrap_ca_days,
            ml_dsa,
        })?,
        Command::ServerCert {
            offline_dir,
            names,
            out,
            organization,
            days,
            ml_dsa: false,
        } => server_cert(&offline_dir, &names, &organization, days, &out)?,
        Command::ServerCert {
            offline_dir,
            names,
            out,
            organization,
            days,
            ml_dsa: true,
        } => server_cert_ml_dsa(&offline_dir, &names, &organization, days, &out)?,
        Command::AddMlDsa {
            offline_dir,
            server_dir,
            client_ca_file,
            names,
            server_path,
            host_path,
            product,
            organization,
            ca_days,
            server_days,
        } => add_ml_dsa(&AddMlDsaOptions {
            offline_dir,
            server_dir,
            client_ca_file,
            names,
            server_path,
            host_path,
            product,
            organization,
            ca_days,
            server_days,
        })?,
        Command::BootstrapCa {
            product,
            organization,
            out,
            days,
            pkcs11_module,
            token_label,
            pin_file,
        } => match (pkcs11_module, token_label, pin_file) {
            (Some(pkcs11_module), Some(token_label), Some(pin_file)) => bootstrap_ca_on_token(
                &product,
                &organization,
                days,
                &out,
                &crate::token::TokenOptions {
                    pkcs11_module,
                    token_label,
                    pin_file,
                },
            )?,
            _ => bootstrap_ca(&product, &organization, days, &out)?,
        },
        Command::P12Extract {
            file,
            out,
            password_file,
        } => {
            use std::io::IsTerminal as _;
            let password = p12_password(
                password_file.as_deref(),
                std::io::stdin().is_terminal(),
                &file,
            )?;
            p12_extract(&file, &password, &out)?
        }
        Command::Status { offline_dir } => {
            let endings = status(&offline_dir)?;
            let now = OffsetDateTime::now_utc();
            for ending in &endings {
                println!("{}", ending.line(now));
            }
            return Ok(exit_code(&endings, now));
        }
    };
    for line in lines {
        println!("{line}");
    }
    Ok(0)
}

/// What `pki init` is asked for.
pub struct InitOptions {
    pub server_dir: PathBuf,
    pub offline_dir: PathBuf,
    /// Where the Server host's files will live; the fragment names them there.
    pub server_path: Option<PathBuf>,
    /// Where a host's files will live; the fragment names them there.
    pub host_path: Option<PathBuf>,
    /// What the certificates are named for (OPS-operator-program-fleetctl §17).
    pub product: String,
    /// What every CA and the server certificate name for audit (OPS-operator-program-fleetctl §18).
    pub organization: Organization,
    pub names: Vec<String>,
    /// The server CA's and the client CA's life.
    pub ca_days: u32,
    pub bootstrap_ca_days: u32,
    pub server_days: u32,
    /// Leave the client CA and the bootstrap CA to `pki token-init`.
    pub ca_keys_on_token: bool,
}

/// What `pki token-init` is asked for.
pub struct TokenInitOptions {
    pub token: crate::token::TokenOptions,
    pub out: PathBuf,
    pub product: String,
    pub organization: Organization,
    /// The client CA's life.
    pub ca_days: u32,
    pub bootstrap_ca_days: u32,
    /// Make the ML-DSA client CA too, as files (SEC-post-quantum-hybrid §45).
    pub ml_dsa: bool,
}

/// What `pki add-ml-dsa` is asked for (SEC-post-quantum-hybrid §47).
pub struct AddMlDsaOptions {
    pub offline_dir: PathBuf,
    pub server_dir: PathBuf,
    /// The Server's `[tls] client_ca_file`; `client-ca.pem` in `server_dir` unless named.
    pub client_ca_file: Option<PathBuf>,
    pub names: Vec<String>,
    pub server_path: Option<PathBuf>,
    pub host_path: Option<PathBuf>,
    pub product: String,
    pub organization: Organization,
    /// The ML-DSA CAs' life.
    pub ca_days: u32,
    pub server_days: u32,
}

/// The label of the client CA's key that `pki token-init` makes on the token.
pub const CLIENT_CA_LABEL: &str = "client-ca";
/// The label of the bootstrap CA's key that `pki token-init` makes on the token.
pub const BOOTSTRAP_CA_LABEL: &str = "bootstrap-ca";
/// The label of the audit key that `pki token-init` makes on the token.
pub const AUDIT_LABEL: &str = "audit";

/// One file a command writes: its name in the target directory, its contents, and whether it is a
/// private key. The contents are wiped when they are dropped, a key's as every file's
/// (SEC-client-secrets-kept-close).
struct File {
    name: &'static str,
    contents: Zeroizing<Vec<u8>>,
    key: bool,
}

/// A directory and the files a command writes into it.
struct Target {
    dir: PathBuf,
    files: Vec<File>,
}

/// A CA ready to sign: what signs, when it ends, and what its subject names.
struct Authority {
    issuer: Issuer<'static, KeyPair>,
    end: OffsetDateTime,
    common_name: String,
    organization: Organization,
}

/// A certificate a command signed.
struct Made {
    cert_pem: String,
    key_pem: Zeroizing<String>,
    serial: String,
    /// The life asked for reached past the CA's end and was cut to it.
    cut: bool,
}

/// [`init_with`] without an ML-DSA-65 key, as a fleet without one runs `pki init`.
#[cfg(test)]
fn init(options: &InitOptions) -> Result<Vec<String>, String> {
    init_with(options, false)
}

/// `pki init` (OPS-operator-program-fleetctl §7): the three CAs, the server certificate and the
/// package signing key, split into what the Server host needs — the bootstrap CA's key among it —
/// and what stays offline, the server CA's key and the package signing key. Returns the lines
/// to print. With `ml_dsa` it makes the ML-DSA-65 package signing key too, its seed and its
/// public key beside the Ed25519 ones offline, and names the public key in the host's fragment
/// (SEC-post-quantum-hybrid §20).
///
/// # Errors
/// Returns the message to print when an option is invalid, a file exists, or writing fails.
pub fn init_with(options: &InitOptions, ml_dsa: bool) -> Result<Vec<String>, String> {
    check_product(&options.product)?;
    if ml_dsa {
        check_ml_dsa_product(&options.product)?;
    }
    options.organization.check()?;
    let names = names(&options.names)?;
    for days in [
        options.ca_days,
        options.bootstrap_ca_days,
        options.server_days,
    ] {
        check_days(days)?;
    }
    let (product, organization) = (&options.product, &options.organization);
    let (server_ca_pem, server_ca_key, server_ca) = authority(
        &format!("{product} Server CA"),
        organization,
        options.ca_days,
    )?;
    // With the CA keys on the token, `token-init` makes both CAs on the Server host
    // (OPS-operator-program-fleetctl §7).
    let cas = if options.ca_keys_on_token {
        None
    } else {
        let (client_ca_pem, client_ca_key, _) = authority(
            &format!("{product} Client CA"),
            organization,
            options.ca_days,
        )?;
        let (bootstrap_ca_pem, bootstrap_ca_key, _) = authority(
            &format!("{product} Bootstrap CA"),
            organization,
            options.bootstrap_ca_days,
        )?;
        Some((
            client_ca_pem,
            client_ca_key,
            bootstrap_ca_pem,
            bootstrap_ca_key,
        ))
    };
    let server = server_certificate(
        &server_ca,
        &names,
        &Organization::default(),
        options.server_days,
    )?;
    // The ML-DSA set beside the classical one (SEC-post-quantum-hybrid §45).
    let set = if ml_dsa {
        Some(ml_dsa_set(
            product,
            organization,
            &names,
            options.ca_days,
            options.server_days,
            !options.ca_keys_on_token,
        )?)
    } else {
        None
    };
    // The package signing key stays with the server CA's (OPS-operator-program-fleetctl §7).
    let (signing_key, verification_key) = crate::package::signing_key()?;
    let ml_dsa = ml_dsa
        .then(crate::package::ml_dsa_signing_key)
        .transpose()?;

    let server_path = destination(&options.server_dir, options.server_path.as_deref())?;
    let host_path = destination(&options.offline_dir, options.host_path.as_deref())?;
    let mut server_toml = format!(
        "[tls]\ncert_file = {}\nkey_file = {}\nclient_ca_file = {}\n",
        quoted(&server_path, "server.pem"),
        quoted(&server_path, "server-key.pem"),
        quoted(
            &server_path,
            if set.is_some() {
                CLIENT_CAS
            } else {
                "client-ca.pem"
            }
        ),
    );
    if set.is_some() {
        server_toml.push_str(&tls_ml_dsa_keys(&server_path));
    }
    if cas.is_some() {
        server_toml.push_str(&format!(
            "\n[client_ca]\ncert_file = {}\nkey_file = {}\n",
            quoted(&server_path, "client-ca.pem"),
            quoted(&server_path, "client-ca-key.pem"),
        ));
        if set.is_some() {
            server_toml.push_str(&client_ca_ml_dsa_keys(&server_path));
        }
        server_toml.push_str(&format!(
            "\n[enrolment]\nbootstrap_ca_file = {}\nbootstrap_ca_key_file = {}\n",
            quoted(&server_path, "bootstrap-ca.pem"),
            quoted(&server_path, "bootstrap-ca-key.pem"),
        ));
    }
    // The bootstrap certificate is the Server's to issue, as a PKCS#12 file `pki p12-extract`
    // takes the pair out of; the fragment names where a host keeps the pair, and
    // the key a package it installs must be signed with.
    let mut supervisor_toml = format!(
        "[tls]\nca_file = {}\ncert_file = {}\nkey_file = {}\n\n\
         [packages]\nverification_key = {}\n",
        quoted(&host_path, "server-ca.pem"),
        quoted(&host_path, "bootstrap.pem"),
        quoted(&host_path, "bootstrap-key.pem"),
        toml::Value::String(verification_key.clone()),
    );
    if let Some((_, key)) = &ml_dsa {
        supervisor_toml.push_str(&format!(
            "verification_key_ml_dsa = {}\n",
            toml::Value::String(key.clone())
        ));
    }

    let mut server_files = vec![
        cert("server.pem", &server.cert_pem),
        key("server-key.pem", &server.key_pem),
    ];
    if let Some((client_ca_pem, client_ca_key, bootstrap_ca_pem, bootstrap_ca_key)) = &cas {
        server_files.extend([
            cert("client-ca.pem", client_ca_pem),
            key("client-ca-key.pem", client_ca_key),
            cert("bootstrap-ca.pem", bootstrap_ca_pem),
            key("bootstrap-ca-key.pem", bootstrap_ca_key),
        ]);
    }
    let mut offline_files = Vec::new();
    // `server-ca.pem` holds both server CAs, the classical one first; `client-cas.pem` both
    // client CAs (SEC-post-quantum-hybrid §45).
    let server_cas = match &set {
        Some(set) => {
            server_files.extend([
                cert(SERVER_ML_DSA, &set.server.cert_pem),
                key(SERVER_ML_DSA_KEY, &set.server.key_pem),
            ]);
            if let (Some((client_ca_pem, ..)), Some((ml_dsa_pem, ml_dsa_key))) =
                (&cas, &set.client_ca)
            {
                server_files.extend([
                    cert(CLIENT_CA_ML_DSA, ml_dsa_pem),
                    key(CLIENT_CA_ML_DSA_KEY, ml_dsa_key),
                    cert(CLIENT_CAS, &bundle(&[client_ca_pem, ml_dsa_pem])),
                ]);
            }
            offline_files.extend([
                cert(SERVER_CA_ML_DSA, &set.server_ca.0),
                key(SERVER_CA_ML_DSA_KEY, &set.server_ca.1),
            ]);
            bundle(&[&server_ca_pem, &set.server_ca.0])
        }
        None => server_ca_pem,
    };
    server_files.push(cert("server.toml.fragment", &server_toml));
    offline_files.extend([
        cert("server-ca.pem", &server_cas),
        key("server-ca-key.pem", &server_ca_key),
        File {
            name: "package-signing-key.pk8",
            contents: signing_key,
            key: true,
        },
        cert("package-signing-key.pub", &format!("{verification_key}\n")),
    ]);
    if let Some((seed, key)) = ml_dsa {
        offline_files.push(File {
            name: "package-signing-key-ml-dsa.seed",
            contents: seed,
            key: true,
        });
        offline_files.push(cert("package-signing-key-ml-dsa.pub", &format!("{key}\n")));
    }
    offline_files.push(cert("supervisor.toml.fragment", &supervisor_toml));
    let targets = [
        Target {
            dir: options.server_dir.clone(),
            files: server_files,
        },
        Target {
            dir: options.offline_dir.clone(),
            files: offline_files,
        },
    ];
    write_all(&targets)?;

    let mut lines = vec![
        format!(
            "{}: for the Server host — merge server.toml.fragment into its server.toml",
            options.server_dir.display()
        ),
        format!(
            "{}: keep offline — the server CA's key and the package signing key; give every new \
             host server-ca.pem, and the bootstrap.p12 the Server issues (POST \
             /api/v1/bootstrap-certificates), or its pair as bootstrap.pem and \
             bootstrap-key.pem (pki p12-extract), as supervisor.toml.fragment names them with \
             the package verification key",
            options.offline_dir.display()
        ),
    ];
    if cas.is_none() {
        lines.push(format!(
            "next: on the Server host, run `opamp-fleetctl pki token-init{}` to make the client \
             CA and the bootstrap CA on its token, and put their certificates beside {}",
            if set.is_some() { " --ml-dsa" } else { "" },
            options.server_dir.display()
        ));
    }
    if set.is_some() {
        lines.push(
            "notice: server-ca.pem holds both server CAs, so a host given it accepts only the \
             ML-DSA chain from its Server; give it to no host that reaches its Server through a \
             Gateway, which serves no ML-DSA chain yet"
                .to_string(),
        );
    }
    if same_file_system(&options.server_dir, &options.offline_dir) {
        lines.push(format!(
            "notice: both directories are on one file system; move {} off the Server host",
            options.offline_dir.display()
        ));
    }
    Ok(lines)
}

// ---------------------------------------------------------------------------------------------
// The ML-DSA-65 set (SEC-post-quantum-hybrid §45 to §47)
// ---------------------------------------------------------------------------------------------

/// The ML-DSA files, each named as its classical twin with `-ml-dsa` before the extension, and
/// the bundles (SEC-post-quantum-hybrid §45).
const SERVER_CA_ML_DSA: &str = "server-ca-ml-dsa.pem";
const SERVER_CA_ML_DSA_KEY: &str = "server-ca-ml-dsa-key.pem";
const CLIENT_CA_ML_DSA: &str = "client-ca-ml-dsa.pem";
const CLIENT_CA_ML_DSA_KEY: &str = "client-ca-ml-dsa-key.pem";
const SERVER_ML_DSA: &str = "server-ml-dsa.pem";
const SERVER_ML_DSA_KEY: &str = "server-ml-dsa-key.pem";
const CLIENT_CAS: &str = "client-cas.pem";
const SERVER_CAS: &str = "server-cas.pem";

/// What the ML-DSA set of `init` holds: the server CA's certificate and key, the client CA's
/// unless its keys are left to the token, and the server certificate.
struct MlDsaSet {
    server_ca: (String, Zeroizing<String>),
    client_ca: Option<(String, Zeroizing<String>)>,
    server: Made,
}

/// The ML-DSA server CA, the ML-DSA client CA where `client_ca`, and the ML-DSA server certificate
/// for `names`.
fn ml_dsa_set(
    product: &str,
    organization: &Organization,
    names: &[SanType],
    ca_days: u32,
    server_days: u32,
    client_ca: bool,
) -> Result<MlDsaSet, String> {
    let (server_ca_pem, server_ca_key, server_ca) = ml_dsa::authority(
        &format!("{product} ML-DSA Server CA"),
        organization,
        ca_days,
    )?;
    let client_ca = client_ca
        .then(|| ml_dsa_client_ca(product, organization, ca_days))
        .transpose()?;
    let server =
        ml_dsa::server_certificate(&server_ca, names, &Organization::default(), server_days)?;
    Ok(MlDsaSet {
        server_ca: (server_ca_pem, server_ca_key),
        client_ca,
        server,
    })
}

/// The ML-DSA client CA, `CN=<product> ML-DSA Client CA`: its certificate and key, PEM.
fn ml_dsa_client_ca(
    product: &str,
    organization: &Organization,
    days: u32,
) -> Result<(String, Zeroizing<String>), String> {
    ml_dsa::authority(&format!("{product} ML-DSA Client CA"), organization, days)
        .map(|(cert_pem, key_pem, _)| (cert_pem, key_pem))
}

/// A product whose ML-DSA leaves' common names fit in 64 characters, as the Server holds them
/// (OPS-operator-program-fleetctl §19): 38 characters at most.
fn check_ml_dsa_product(product: &str) -> Result<(), String> {
    let longest = naming::leaf_common_name(&format!("{product} ML-DSA Server CA"));
    if longest.chars().count() > naming::MAX_COMMON_NAME {
        let most = naming::MAX_COMMON_NAME - " ML-DSA Server Certificate".len();
        return Err(format!(
            "--product {product:?}: with --ml-dsa at most {most} characters, so \
             {longest:?} stays within {} characters",
            naming::MAX_COMMON_NAME
        ));
    }
    Ok(())
}

/// Certificates in PEM one after the other, each ending with a line break.
fn bundle(parts: &[&str]) -> String {
    let mut all = String::new();
    for part in parts {
        all.push_str(part);
        if !part.ends_with('\n') {
            all.push('\n');
        }
    }
    all
}

/// The `[tls]` keys of the Server's ML-DSA chain, under `dir` (SEC-post-quantum-hybrid §35).
fn tls_ml_dsa_keys(dir: &Path) -> String {
    format!(
        "cert_file_ml_dsa = {}\nkey_file_ml_dsa = {}\n",
        quoted(dir, SERVER_ML_DSA),
        quoted(dir, SERVER_ML_DSA_KEY)
    )
}

/// The `[client_ca]` keys of the ML-DSA client CA, under `dir` (SEC-post-quantum-hybrid §35).
fn client_ca_ml_dsa_keys(dir: &Path) -> String {
    format!(
        "cert_file_ml_dsa = {}\nkey_file_ml_dsa = {}\n",
        quoted(dir, CLIENT_CA_ML_DSA),
        quoted(dir, CLIENT_CA_ML_DSA_KEY)
    )
}

/// `pki server-cert --ml-dsa` (SEC-post-quantum-hybrid §46): an ML-DSA-65 server
/// certificate from the offline ML-DSA server CA, as `server-ml-dsa.pem` and
/// `server-ml-dsa-key.pem`.
///
/// # Errors
/// Returns the message to print when an option is invalid, the CA cannot be read, a file exists,
/// or writing fails.
pub fn server_cert_ml_dsa(
    offline_dir: &Path,
    names: &[String],
    organization: &Organization,
    days: u32,
    out: &Path,
) -> Result<Vec<String>, String> {
    let names = self::names(names)?;
    organization.check()?;
    check_days(days)?;
    let ca = ml_dsa::load_authority(offline_dir, "server-ca-ml-dsa")?;
    let made = ml_dsa::server_certificate(&ca, &names, organization, days)?;
    write_all(&[Target {
        dir: out.to_path_buf(),
        files: vec![
            cert(SERVER_ML_DSA, &made.cert_pem),
            key(SERVER_ML_DSA_KEY, &made.key_pem),
        ],
    }])?;
    let mut lines = vec![format!(
        "{}: {SERVER_ML_DSA} and {SERVER_ML_DSA_KEY}, serial {} — the Server's [tls] \
         cert_file_ml_dsa and key_file_ml_dsa; a Gateway takes no ML-DSA pair yet",
        out.display(),
        made.serial
    )];
    if made.cut {
        lines.push(format!(
            "notice: the certificate ends with the {} on {}, before the days asked for",
            ca.common_name,
            ca.end.date()
        ));
    }
    Ok(lines)
}

/// `pki add-ml-dsa` (SEC-post-quantum-hybrid §47): the ML-DSA server CA into the offline
/// directory with `server-cas.pem`, the existing server CAs and the new one; the ML-DSA client CA
/// and the ML-DSA server certificate into the Server's directory with `client-cas.pem`, the
/// existing client CAs and the new one; and a fragment for each side. Overwrites nothing.
///
/// # Errors
/// Returns the message to print when an option is invalid, an existing CA file cannot be read, a
/// file exists, or writing fails.
pub fn add_ml_dsa(options: &AddMlDsaOptions) -> Result<Vec<String>, String> {
    check_product(&options.product)?;
    check_ml_dsa_product(&options.product)?;
    options.organization.check()?;
    let names = names(&options.names)?;
    check_days(options.ca_days)?;
    check_days(options.server_days)?;
    let existing = |file: &Path| -> Result<String, String> {
        let pem = std::fs::read_to_string(file)
            .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        hivevm_tls::certificates(pem.as_bytes())
            .map_err(|e| crate::error::with_causes(&e))
            .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        Ok(pem)
    };
    let server_cas = existing(&options.offline_dir.join("server-ca.pem"))?;
    let client_ca_file = options
        .client_ca_file
        .clone()
        .unwrap_or_else(|| options.server_dir.join("client-ca.pem"));
    let client_cas = existing(&client_ca_file)?;
    let set = ml_dsa_set(
        &options.product,
        &options.organization,
        &names,
        options.ca_days,
        options.server_days,
        true,
    )?;
    let (client_ca_pem, client_ca_key) = set.client_ca.as_ref().ok_or("no client CA")?;
    let server_path = destination(&options.server_dir, options.server_path.as_deref())?;
    let host_path = destination(&options.offline_dir, options.host_path.as_deref())?;
    let server_toml = format!(
        "[tls]\nclient_ca_file = {}\n{}\n[client_ca]\n{}",
        quoted(&server_path, CLIENT_CAS),
        tls_ml_dsa_keys(&server_path),
        client_ca_ml_dsa_keys(&server_path),
    );
    let supervisor_toml = format!("[tls]\nca_file = {}\n", quoted(&host_path, SERVER_CAS));
    write_all(&[
        Target {
            dir: options.server_dir.clone(),
            files: vec![
                cert(SERVER_ML_DSA, &set.server.cert_pem),
                key(SERVER_ML_DSA_KEY, &set.server.key_pem),
                cert(CLIENT_CA_ML_DSA, client_ca_pem),
                key(CLIENT_CA_ML_DSA_KEY, client_ca_key),
                cert(CLIENT_CAS, &bundle(&[&client_cas, client_ca_pem])),
                cert("server-ml-dsa.toml.fragment", &server_toml),
            ],
        },
        Target {
            dir: options.offline_dir.clone(),
            files: vec![
                cert(SERVER_CA_ML_DSA, &set.server_ca.0),
                key(SERVER_CA_ML_DSA_KEY, &set.server_ca.1),
                cert(SERVER_CAS, &bundle(&[&server_cas, &set.server_ca.0])),
                cert("supervisor-ml-dsa.toml.fragment", &supervisor_toml),
            ],
        },
    ])?;
    Ok(vec![
        format!(
            "{}: for the Server host — merge server-ml-dsa.toml.fragment into its \
             server.toml, replacing [tls] client_ca_file, and restart it",
            options.server_dir.display()
        ),
        format!(
            "{}: keep offline — the ML-DSA server CA's key; give a host {SERVER_CAS} as its \
             server-ca.pem only once the Server serves the ML-DSA chain, and never while it \
             reaches the Server through a Gateway",
            options.offline_dir.display()
        ),
    ])
}

/// `pki server-cert` (OPS-operator-program-fleetctl §11): a server certificate from the offline
/// server CA, for the Server or for a Gateway. It carries the CA's O and OU unless `organization`
/// replaces either (OPS-operator-program-fleetctl §10).
///
/// # Errors
/// Returns the message to print when an option is invalid, the CA cannot be read, a file exists,
/// or writing fails.
pub fn server_cert(
    offline_dir: &Path,
    names: &[String],
    organization: &Organization,
    days: u32,
    out: &Path,
) -> Result<Vec<String>, String> {
    let names = self::names(names)?;
    organization.check()?;
    check_days(days)?;
    let ca = load_authority(offline_dir, "server-ca")?;
    let made = server_certificate(&ca, &names, organization, days)?;
    write_all(&[Target {
        dir: out.to_path_buf(),
        files: vec![
            cert("server.pem", &made.cert_pem),
            key("server-key.pem", &made.key_pem),
        ],
    }])?;
    let mut lines = vec![format!(
        "{}: server.pem and server-key.pem, serial {}",
        out.display(),
        made.serial
    )];
    lines.extend(cut_notice(&made, &ca));
    Ok(lines)
}

/// `pki bootstrap-ca` (OPS-operator-program-fleetctl §12): a new bootstrap CA, for the operator to
/// put on the Server host in place of `[enrolment]`'s files.
///
/// # Errors
/// Returns the message to print when an option is invalid, a file exists, or writing fails.
pub fn bootstrap_ca(
    product: &str,
    organization: &Organization,
    days: u32,
    out: &Path,
) -> Result<Vec<String>, String> {
    check_product(product)?;
    organization.check()?;
    check_days(days)?;
    let (cert_pem, key_pem, ca) =
        authority(&format!("{product} Bootstrap CA"), organization, days)?;
    write_all(&[Target {
        dir: out.to_path_buf(),
        files: vec![
            cert("bootstrap-ca.pem", &cert_pem),
            key("bootstrap-ca-key.pem", &key_pem),
        ],
    }])?;
    Ok(vec![format!(
        "{}: bootstrap-ca.pem and bootstrap-ca-key.pem, ending {} — replace the Server's \
             [enrolment] bootstrap_ca_file and bootstrap_ca_key_file with them and restart it; \
             bootstrap certificates of the old CA stop working",
        out.display(),
        ca.end.date()
    )])
}

/// `pki token-init`
/// (OPS-operator-program-fleetctl §8): on the Server host, the client CA's,
/// the bootstrap CA's and the audit key made on the token, none extractable; both CA certificates
/// signed through the token with their own key; and into `--out` the two certificates and
/// `token.toml.fragment`. No key is written to a file.
///
/// # Errors
/// Returns the message to print when an option is invalid, a file exists, the token cannot be
/// reached, it holds one of the labels already, or writing fails.
pub fn token_init(options: &TokenInitOptions) -> Result<Vec<String>, String> {
    check_product(&options.product)?;
    if options.ml_dsa {
        check_ml_dsa_product(&options.product)?;
    }
    options.organization.check()?;
    check_days(options.ca_days)?;
    check_days(options.bootstrap_ca_days)?;
    refuse_existing(
        &options.out,
        &["client-ca.pem", "bootstrap-ca.pem", "token.toml.fragment"],
    )?;
    if options.ml_dsa {
        refuse_existing(
            &options.out,
            &[CLIENT_CA_ML_DSA, CLIENT_CA_ML_DSA_KEY, CLIENT_CAS],
        )?;
    }
    // The ML-DSA client CA is a file, made before the token is touched
    // (SEC-post-quantum-hybrid §34, §45).
    let ml_dsa_ca = options
        .ml_dsa
        .then(|| ml_dsa_client_ca(&options.product, &options.organization, options.ca_days))
        .transpose()?;
    let token = crate::token::Token::open(&options.token)?;
    token.refuse_held(&[CLIENT_CA_LABEL, BOOTSTRAP_CA_LABEL, AUDIT_LABEL])?;
    let (product, organization) = (&options.product, &options.organization);
    // What it made on the token, destroyed again when anything after fails, so a rerun starts
    // from the same token.
    let mut made = Vec::new();
    let result = (|| {
        let client_key = token.generate(CLIENT_CA_LABEL)?;
        made.push(CLIENT_CA_LABEL);
        let client_ca = ca_on_token(
            &client_key,
            &format!("{product} Client CA"),
            organization,
            options.ca_days,
        )?;
        let bootstrap_key = token.generate(BOOTSTRAP_CA_LABEL)?;
        made.push(BOOTSTRAP_CA_LABEL);
        let bootstrap_ca = ca_on_token(
            &bootstrap_key,
            &format!("{product} Bootstrap CA"),
            organization,
            options.bootstrap_ca_days,
        )?;
        token.generate(AUDIT_LABEL)?;
        made.push(AUDIT_LABEL);
        write_token_init(options, &client_ca, &bootstrap_ca, ml_dsa_ca.as_ref())
    })();
    match result {
        Ok(lines) => Ok(lines),
        Err(e) => Err(undone(&token, &made, e)),
    }
}

/// The failure of a command that made keys on the token, after it destroyed them again: the
/// error, and either that they are gone or which labels stay.
fn undone(token: &crate::token::Token, made: &[&str], error: String) -> String {
    if made.is_empty() {
        return error;
    }
    let left = token.destroy(made);
    if left.is_empty() {
        format!(
            "{error}; the keys it had made on the token ({}) are destroyed again",
            made.join(", ")
        )
    } else {
        format!(
            "{error}; the keys {} stay on the token — remove them with the token's own tools \
             before running it again",
            left.join(", ")
        )
    }
}

/// The files of `pki token-init`, once its keys are on the token.
fn write_token_init(
    options: &TokenInitOptions,
    client_ca: &str,
    bootstrap_ca: &str,
    ml_dsa_ca: Option<&(String, Zeroizing<String>)>,
) -> Result<Vec<String>, String> {
    let out = crate::token::absolute(&options.out)?;
    let fragment = format!(
        "[pkcs11]\nmodule = {}\ntoken_label = {}\npin_file = {}\n\n\
         [client_ca]\ncert_file = {}\nkey_label = {}\n{}\n\
         [enrolment]\nbootstrap_ca_file = {}\nbootstrap_ca_key_label = {}\n\n\
         [audit]\nkey_label = {}\n",
        toml_path(&crate::token::absolute(&options.token.pkcs11_module)?),
        toml::Value::String(options.token.token_label.clone()),
        toml_path(&crate::token::absolute(&options.token.pin_file)?),
        quoted(&out, "client-ca.pem"),
        toml::Value::String(CLIENT_CA_LABEL.to_string()),
        if ml_dsa_ca.is_some() {
            client_ca_ml_dsa_keys(&out)
        } else {
            String::new()
        },
        quoted(&out, "bootstrap-ca.pem"),
        toml::Value::String(BOOTSTRAP_CA_LABEL.to_string()),
        toml::Value::String(AUDIT_LABEL.to_string()),
    );
    let mut files = vec![
        cert("client-ca.pem", client_ca),
        cert("bootstrap-ca.pem", bootstrap_ca),
        cert("token.toml.fragment", &fragment),
    ];
    // The ML-DSA client CA's key is a file, and client-cas.pem holds both client CAs
    // (SEC-post-quantum-hybrid §34, §45).
    if let Some((cert_pem, key_pem)) = ml_dsa_ca {
        files.extend([
            cert(CLIENT_CA_ML_DSA, cert_pem),
            key(CLIENT_CA_ML_DSA_KEY, key_pem),
            cert(CLIENT_CAS, &bundle(&[client_ca, cert_pem])),
        ]);
    }
    write_all(&[Target {
        dir: options.out.clone(),
        files,
    }])?;
    let mut lines = vec![format!(
        "{}: client-ca.pem, bootstrap-ca.pem and token.toml.fragment — the keys {CLIENT_CA_LABEL:?}, \
         {BOOTSTRAP_CA_LABEL:?} and {AUDIT_LABEL:?} are on the token {:?}; merge the fragment into \
         server.toml, and add client-ca.pem to [tls] client_ca_file",
        options.out.display(),
        options.token.token_label
    )];
    if ml_dsa_ca.is_some() {
        lines.push(format!(
            "{}: {CLIENT_CA_ML_DSA} and {CLIENT_CA_ML_DSA_KEY}, the ML-DSA client CA as files; \
             {CLIENT_CAS} holds both client CAs and is [tls] client_ca_file",
            options.out.display()
        ));
    }
    Ok(lines)
}

/// `pki bootstrap-ca --pkcs11-module`
/// (OPS-operator-program-fleetctl §12): a new bootstrap CA whose key is made
/// on the token under a new label, and its certificate into `--out`.
///
/// # Errors
/// Returns the message to print when an option is invalid, a file exists, the token cannot be
/// reached, or writing fails.
pub fn bootstrap_ca_on_token(
    product: &str,
    organization: &Organization,
    days: u32,
    out: &Path,
    token: &crate::token::TokenOptions,
) -> Result<Vec<String>, String> {
    check_product(product)?;
    organization.check()?;
    check_days(days)?;
    refuse_existing(out, &["bootstrap-ca.pem"])?;
    let opened = crate::token::Token::open(token)?;
    let label = format!(
        "{BOOTSTRAP_CA_LABEL}-{}-{}",
        OffsetDateTime::now_utc().date(),
        hex::encode(&nonce()?[..3])
    );
    opened.refuse_held(&[&label])?;
    let key = opened.generate(&label)?;
    ca_on_token(&key, &format!("{product} Bootstrap CA"), organization, days)
        .and_then(|cert_pem| {
            write_all(&[Target {
                dir: out.to_path_buf(),
                files: vec![cert("bootstrap-ca.pem", &cert_pem)],
            }])
        })
        .map_err(|e| undone(&opened, &[&label], e))?;
    Ok(vec![
        format!(
            "{}: bootstrap-ca.pem — replace the Server's [enrolment] bootstrap_ca_file with it and \
             set bootstrap_ca_key_label to the label below, then restart it; bootstrap \
             certificates of the old CA stop working",
            out.display()
        ),
        label,
    ])
}

/// A self-signed CA as [`authority`] makes one, its key on the token: the certificate, PEM.
fn ca_on_token(
    key: &crate::token::TokenKey<'_>,
    common_name: &str,
    organization: &Organization,
    days: u32,
) -> Result<String, String> {
    let (not_before, not_after, _) = life(days, None)?;
    let mut params = CertificateParams::default();
    params.distinguished_name = subject(organization, common_name);
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    params.serial_number = Some(random_serial().map_err(|e| crate::error::with_causes(&e))?);
    params.not_before = not_before;
    params.not_after = not_after;
    params
        .self_signed(key)
        .map(|cert| cert.pem())
        .map_err(|e| format!("cannot sign the {common_name} through the token: {e}"))
}

/// Refuses, before anything is made, a file of `names` in `dir` that exists
/// (OPS-operator-program-fleetctl §15).
fn refuse_existing(dir: &Path, names: &[&str]) -> Result<(), String> {
    for name in names {
        let path = dir.join(name);
        if path.exists() {
            return Err(format!("{} exists; nothing was made", path.display()));
        }
    }
    Ok(())
}

/// A TOML basic string naming `path`.
fn toml_path(path: &Path) -> String {
    toml::Value::String(path.display().to_string()).to_string()
}

/// The password of `pki p12-extract` (OPS-operator-program-fleetctl §25): the first line of
/// `--password-file`, or a hidden question on a terminal. Without either it fails before the file
/// is read.
fn p12_password(
    password_file: Option<&Path>,
    terminal: bool,
    file: &Path,
) -> Result<Zeroizing<String>, String> {
    if let Some(path) = password_file {
        return hivevm_nofollow::password::read_password_file(
            path,
            "--password-file",
            |path, limit| {
                hivevm_nofollow::read_privileged(
                    path,
                    &[],
                    None,
                    hivevm_nofollow::Named::ByAdministrator,
                    limit,
                )
            },
        )
        .map_err(|e| crate::error::with_causes(&e));
    }
    if !terminal {
        return Err(
            "no terminal to ask the password on; name a file holding it with --password-file"
                .to_string(),
        );
    }
    // `dialoguer` hands back a plain copy of what it held wiped; it moves into a buffer wiped on
    // drop here (SEC-client-secrets-kept-close).
    dialoguer::Password::new()
        .with_prompt(format!("Password of {}", file.display()))
        .interact()
        .map(Zeroizing::new)
        .map_err(|e| format!("cannot ask for the password: {e}"))
}

/// `pki p12-extract` (OPS-operator-program-fleetctl §24 and §26): the certificate and key of a
/// bootstrap PKCS#12 file, opened with the reader the Client's install uses, written as
/// `bootstrap.pem` and `bootstrap-key.pem` into `out` — both or neither, the key owner-only.
/// Returns the lines to print, which name the certificate and never the key.
///
/// # Errors
/// Returns the message to print when the file does not open, either file exists, or writing fails.
pub fn p12_extract(file: &Path, password: &str, out: &Path) -> Result<Vec<String>, String> {
    // Read as the install reads an administrator's path, here with no directory of a service's
    // account to refuse a link in.
    let bytes = hivevm_nofollow::read_privileged(
        file,
        &[],
        None,
        hivevm_nofollow::Named::ByAdministrator,
        fleet_protocol::pkcs12::MAX_FILE_BYTES,
    )
    .map_err(|e| e.to_string())?;
    let identity =
        fleet_protocol::identity::pkcs12::open(file, &bytes, password).map_err(|e| match e {
            fleet_protocol::identity::pkcs12::OpenError::WrongPassword => {
                format!("{}: the password does not open it", file.display())
            }
            other => crate::error::with_causes(&other),
        })?;
    write_all(&[Target {
        dir: out.to_path_buf(),
        files: vec![
            File {
                name: "bootstrap.pem",
                contents: Zeroizing::new(identity.cert_pem),
                key: false,
            },
            File {
                name: "bootstrap-key.pem",
                contents: identity.key_pem,
                key: true,
            },
        ],
    }])?;
    let ending = read_ending(&out.join("bootstrap.pem"))?;
    Ok(vec![format!(
        "{}: bootstrap.pem and bootstrap-key.pem — {}, serial {}, ending {}; the key is \
         unencrypted, keep the directory to yourself",
        out.display(),
        ending.end.subject,
        ending.end.serial,
        ending.end.not_after.date()
    )])
}

// ---------------------------------------------------------------------------------------------
// When they end
// ---------------------------------------------------------------------------------------------

use fleet_protocol::pki_status::Ending;

/// The end of the certificate `der`, read from `file`, which the error names.
pub(crate) fn ending_of(file: &Path, der: &[u8]) -> Result<Ending, String> {
    let end = hivevm_pki::ending::End::read(der).map_err(|e| {
        format!(
            "cannot read {}: {}",
            file.display(),
            crate::error::with_causes(&e)
        )
    })?;
    Ok(Ending {
        file: file.to_path_buf(),
        end,
    })
}

/// Reads the end of the first certificate of a PEM file.
///
/// # Errors
/// Returns the message to print when the file cannot be read or holds no certificate.
pub fn read_ending(file: &Path) -> Result<Ending, String> {
    let pem = std::fs::read(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let der = hivevm_tls::first_certificate(&pem)
        .map_err(|e| crate::error::with_causes(&e))
        .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    ending_of(file, der.as_ref())
}

/// `pki status` (OPS-operator-program-fleetctl §22): every server CA in the offline directory, with
/// its end.
///
/// # Errors
/// Returns the message to print when the directory holds no server CA or it cannot be read.
pub fn status(offline_dir: &Path) -> Result<Vec<Ending>, String> {
    let file = offline_dir.join("server-ca.pem");
    if !file.exists() {
        return Err(format!(
            "{} holds no server-ca.pem, the certificate `pki init` writes to an offline directory",
            offline_dir.display()
        ));
    }
    // Every CA of the bundle, and the ML-DSA server CA that `add-ml-dsa` keeps beside it
    // (SEC-post-quantum-hybrid §45, §47; OPS-operator-program-fleetctl §6).
    let mut seen = Vec::new();
    let mut endings = Vec::new();
    for file in [file, offline_dir.join(SERVER_CA_ML_DSA)] {
        if !file.exists() {
            continue;
        }
        let pem =
            std::fs::read(&file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        let certificates = hivevm_tls::certificates(&pem)
            .map_err(|e| crate::error::with_causes(&e))
            .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        for der in certificates {
            if !seen.contains(&der) {
                endings.push(ending_of(&file, der.as_ref())?);
                seen.push(der);
            }
        }
    }
    Ok(endings)
}

/// The exit code of `pki status`: `0` when nothing is ending, `1` when something is, `2` when
/// something has ended.
#[must_use]
pub fn exit_code(endings: &[Ending], now: OffsetDateTime) -> u8 {
    match fleet_protocol::pki_status::exit_code(endings.iter().map(|ending| ending.standing(now))) {
        0 => 0,
        1 => 1,
        _ => 2,
    }
}

// ---------------------------------------------------------------------------------------------
// Making certificates
// ---------------------------------------------------------------------------------------------

/// A self-signed CA (OPS-operator-program-fleetctl §9 and §18): `CA:TRUE` with a path length of 0,
/// `keyCertSign` and `cRLSign`, named O, OU and CN. Returns its certificate and key as PEM, the
/// key wiped when it is dropped (SEC-client-secrets-kept-close), and the authority that
/// signs with it.
fn authority(
    common_name: &str,
    organization: &Organization,
    days: u32,
) -> Result<(String, Zeroizing<String>, Authority), String> {
    // P-256 by name (OPS-operator-program-fleetctl §5): rcgen's default is P-384 since 0.14.11.
    let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)
        .map_err(|e| format!("cannot make a key: {e}"))?;
    let (not_before, not_after, _) = life(days, None)?;
    let mut params = CertificateParams::default();
    params.distinguished_name = subject(organization, common_name);
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    params.serial_number = Some(random_serial().map_err(|e| crate::error::with_causes(&e))?);
    params.not_before = not_before;
    params.not_after = not_after;
    let cert = params
        .self_signed(&key)
        .map_err(|e| format!("cannot make the {common_name}: {e}"))?;
    let key_pem = Zeroizing::new(key.serialize_pem());
    Ok((
        cert.pem(),
        key_pem,
        Authority {
            issuer: Issuer::new(params, key),
            end: not_after,
            common_name: common_name.to_string(),
            organization: organization.clone(),
        },
    ))
}

/// A subject of O, OU and CN in that order, as `UTF8String`s (OPS-operator-program-fleetctl §18).
fn subject(organization: &Organization, common_name: &str) -> DistinguishedName {
    let mut name = DistinguishedName::new();
    if let Some(value) = &organization.organization {
        name.push(DnType::OrganizationName, value.as_str());
    }
    if let Some(value) = &organization.organizational_unit {
        name.push(DnType::OrganizationalUnitName, value.as_str());
    }
    name.push(DnType::CommonName, common_name);
    name
}

/// A server certificate (OPS-operator-program-fleetctl §10): every name and both loopback addresses
/// in its SAN, its role in its subject, and the CA's O and OU unless `organization` replaces
/// either.
fn server_certificate(
    ca: &Authority,
    names: &[SanType],
    organization: &Organization,
    days: u32,
) -> Result<Made, String> {
    let mut params = CertificateParams::default();
    params.distinguished_name = subject(
        &organization.or(&ca.organization),
        &naming::leaf_common_name(&ca.common_name),
    );
    params.subject_alt_names = with_loopback(names);
    leaf(params, ca, days)
}

/// `names`, and both loopback addresses after them unless named already
/// (OPS-operator-program-fleetctl §10).
fn with_loopback(names: &[SanType]) -> Vec<SanType> {
    let mut all = names.to_vec();
    for loopback in [
        std::net::IpAddr::from([127, 0, 0, 1]),
        std::net::IpAddr::from(std::net::Ipv6Addr::LOCALHOST),
    ] {
        let san = SanType::IpAddress(loopback);
        if !all.contains(&san) {
            all.push(san);
        }
    }
    all
}

/// Signs a server certificate's leaf: `CA:FALSE`, `digitalSignature`, `serverAuth`, a random
/// serial, and a life that never reaches past the CA's end (OPS-operator-program-fleetctl §13).
fn leaf(mut params: CertificateParams, ca: &Authority, days: u32) -> Result<Made, String> {
    // P-256 by name (OPS-operator-program-fleetctl §5): rcgen's default is P-384 since 0.14.11.
    let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)
        .map_err(|e| format!("cannot make a key: {e}"))?;
    let (not_before, not_after, cut) = life(days, Some(ca.end))?;
    let serial =
        issue::leaf(&mut params, Role::Server).map_err(|e| crate::error::with_causes(&e))?;
    params.not_before = not_before;
    params.not_after = not_after;
    let cert = params
        .signed_by(&key, &ca.issuer)
        .map_err(|e| format!("cannot sign with the {}: {e}", ca.common_name))?;
    Ok(Made {
        cert_pem: cert.pem(),
        key_pem: Zeroizing::new(key.serialize_pem()),
        serial: hex::encode(serial.to_bytes()),
        cut,
    })
}

/// From a moment ago to `days` from now, cut to `ceiling` when it would reach past it.
fn life(
    days: u32,
    ceiling: Option<OffsetDateTime>,
) -> Result<(OffsetDateTime, OffsetDateTime, bool), String> {
    let now = OffsetDateTime::now_utc();
    let asked = now
        .checked_add(Duration::days(i64::from(days)))
        .ok_or_else(|| format!("{days} days is out of range"))?;
    match ceiling {
        Some(end) if end <= now => Err(format!("the CA ended on {}", end.date())),
        Some(end) if asked > end => Ok((now - CLOCK_SKEW, end, true)),
        _ => Ok((now - CLOCK_SKEW, asked, false)),
    }
}

/// The notice a cut life leaves.
fn cut_notice(made: &Made, ca: &Authority) -> Option<String> {
    made.cut.then(|| {
        format!(
            "notice: the certificate ends with the {} on {}, before the days asked for",
            ca.common_name,
            ca.end.date()
        )
    })
}

/// The private key in `key_file`, PKCS#8 PEM. The text is wiped when it is dropped; what `rcgen`
/// and `ring` keep of it is theirs (SEC-client-secrets-kept-close).
fn read_key(key_file: &Path) -> Result<rcgen::KeyPair, String> {
    let key_pem = std::fs::read_to_string(key_file)
        .map(zeroize::Zeroizing::new)
        .map_err(|e| format!("cannot read {}: {e}", key_file.display()))?;
    rcgen::KeyPair::from_pem(&key_pem)
        .map_err(|e| format!("cannot read {}: {e}", key_file.display()))
}

/// Loads `<stem>.pem` and `<stem>-key.pem` from the offline directory as an authority.
fn load_authority(dir: &Path, stem: &str) -> Result<Authority, String> {
    let cert_file = dir.join(format!("{stem}.pem"));
    let key_file = dir.join(format!("{stem}-key.pem"));
    let cert_pem = std::fs::read(&cert_file)
        .map_err(|e| format!("cannot read {}: {e}", cert_file.display()))?;
    let der = hivevm_tls::first_certificate(&cert_pem)
        .map_err(|e| crate::error::with_causes(&e))
        .map_err(|e| format!("cannot read {}: {e}", cert_file.display()))?;
    let issuer = issue::authority(&der, read_key(&key_file)?).map_err(|e| match e {
        hivevm_pki::Error::NotACa(e) => {
            format!("cannot use {} as a CA: {e}", cert_file.display())
        }
        other => crate::error::with_causes(&other),
    })?;
    let ending = read_ending(&cert_file)?;
    let (common_name, organization) = subject_of(&cert_file, der.as_ref())?;
    Ok(Authority {
        issuer,
        end: ending.end.not_after,
        common_name,
        organization,
    })
}

/// The common name and the organization of the CA certificate `der`, read from `cert_file`.
fn subject_of(cert_file: &Path, der: &[u8]) -> Result<(String, Organization), String> {
    let (_, cert) = X509Certificate::from_der(der)
        .map_err(|e| format!("cannot read {}: {e}", cert_file.display()))?;
    let first = |values: Vec<&x509_parser::x509::AttributeTypeAndValue<'_>>| {
        values
            .first()
            .and_then(|value| value.as_str().ok())
            .map(str::to_string)
    };
    let common_name = first(cert.subject().iter_common_name().collect())
        .ok_or_else(|| format!("{} names no common name", cert_file.display()))?;
    let organization = Organization {
        organization: first(cert.subject().iter_organization().collect()),
        organizational_unit: first(cert.subject().iter_organizational_unit().collect()),
    };
    Ok((common_name, organization))
}

// ---------------------------------------------------------------------------------------------
// Checking what is asked for
// ---------------------------------------------------------------------------------------------

/// A product name (OPS-operator-program-fleetctl §17).
fn check_product(product: &str) -> Result<(), String> {
    naming::check_product(product).map_err(|e| format!("--product {e}"))
}

/// A life of at least a day.
fn check_days(days: u32) -> Result<(), String> {
    if days == 0 {
        return Err("a certificate needs at least one day".to_string());
    }
    Ok(())
}

/// The `--name`s of a server certificate (OPS-operator-program-fleetctl §10): at least one, each a
/// DNS name or an IP address, no wildcard.
fn names(names: &[String]) -> Result<Vec<SanType>, String> {
    if names.is_empty() {
        return Err(
            "--name is required: the DNS name or address the certificate is dialled by".into(),
        );
    }
    names
        .iter()
        .map(|name| {
            if let Ok(ip) = name.parse::<std::net::IpAddr>() {
                return Ok(SanType::IpAddress(ip));
            }
            if !is_dns_name(name) {
                return Err(format!(
                    "--name {name:?} is neither a DNS name nor an IP address (no wildcards)"
                ));
            }
            name.as_str()
                .try_into()
                .map(SanType::DnsName)
                .map_err(|e| format!("--name {name:?}: {e}"))
        })
        .collect()
}

/// A DNS name: labels of letters, digits and `-`, none empty, none starting or ending with `-`,
/// at most 63 characters each and 253 in all.
fn is_dns_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 253
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}

// ---------------------------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------------------------

fn cert(name: &'static str, contents: &str) -> File {
    File {
        name,
        contents: Zeroizing::new(contents.as_bytes().to_vec()),
        key: false,
    }
}

/// A key file, copied from a buffer that is itself wiped (SEC-client-secrets-kept-close).
fn key(name: &'static str, contents: &str) -> File {
    File {
        name,
        contents: Zeroizing::new(contents.as_bytes().to_vec()),
        key: true,
    }
}

/// The path a fragment names a file by: where the directory is meant to live, absolute.
fn destination(dir: &Path, meant: Option<&Path>) -> Result<PathBuf, String> {
    let path = match meant {
        Some(path) => path.to_path_buf(),
        None if dir.is_absolute() => dir.to_path_buf(),
        None => std::env::current_dir()
            .map_err(|e| format!("cannot resolve {}: {e}", dir.display()))?
            .join(dir),
    };
    if !path.is_absolute() {
        return Err(format!("{} is not an absolute path", path.display()));
    }
    Ok(path)
}

/// A TOML basic string naming `file` in `dir`.
fn quoted(dir: &Path, file: &str) -> String {
    toml::Value::String(dir.join(file).display().to_string()).to_string()
}

/// Writes every target or none (OPS-operator-program-fleetctl §15): refuses when any file exists,
/// writes each directory's files into a temporary directory inside it, and renames them into place
/// only once all are written. Directories it creates are `0700`, keys `0600`.
fn write_all(targets: &[Target]) -> Result<(), String> {
    for target in targets {
        for file in &target.files {
            let path = target.dir.join(file.name);
            if path.exists() {
                return Err(format!("{} exists; nothing was written", path.display()));
            }
        }
    }
    let mut staged = Vec::new();
    for target in targets {
        // A directory the operator named is left as it is; what is created is `0700`.
        create_private_dir(&target.dir, Existing::Keep)
            .map_err(|e| crate::error::with_causes(&e))?;
        let temp = target.dir.join(format!(".pki-{}", hex::encode(nonce()?)));
        create_private_dir(&temp, Existing::Keep).map_err(|e| crate::error::with_causes(&e))?;
        for file in &target.files {
            write_file(&temp.join(file.name), &file.contents, file.key)?;
        }
        staged.push((temp, target));
    }
    for (temp, target) in &staged {
        for file in &target.files {
            std::fs::rename(temp.join(file.name), target.dir.join(file.name)).map_err(|e| {
                format!("cannot place {}: {e}", target.dir.join(file.name).display())
            })?;
        }
        std::fs::remove_dir(temp).map_err(|e| format!("cannot remove {}: {e}", temp.display()))?;
    }
    Ok(())
}

fn nonce() -> Result<[u8; 8], String> {
    use ring::rand::SecureRandom as _;
    let mut bytes = [0u8; 8];
    ring::rand::SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "no secure random source".to_string())?;
    Ok(bytes)
}

/// Writes the private key `contents` at `path` by the rule [`write_all`] keeps
/// (OPS-operator-program-fleetctl §15):
/// refused when `path` exists, written `0600` into a new temporary directory beside it, and
/// linked into place only once complete, so a process killed part-way leaves no half-written key at
/// `path`, only the staging directory. The link, unlike a rename, refuses a file that appeared at
/// `path` in the meantime; where the file system has no links, such as FAT, the key is renamed
/// into place once `path` is found free again. The directory `path` names must exist.
pub(crate) fn write_key(path: &Path, contents: &[u8]) -> Result<(), String> {
    let never_replaced = || {
        format!(
            "{} exists, and a private key is never replaced: move it away or delete it first",
            path.display()
        )
    };
    let name = path
        .file_name()
        .ok_or_else(|| format!("{} names no file", path.display()))?;
    let dir = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if path.exists() {
        return Err(never_replaced());
    }
    let temp = dir.join(format!(".pki-{}", hex::encode(nonce()?)));
    // `mut` is used only by the Unix block below; on Windows there is nothing to set.
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder
        .create(&temp)
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    let staged = temp.join(name);
    let placed = write_file(&staged, contents, true).and_then(|()| {
        match std::fs::hard_link(&staged, path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(never_replaced()),
            Err(_) if path.exists() => Err(never_replaced()),
            Err(_) => std::fs::rename(&staged, path)
                .map_err(|e| format!("cannot place {}: {e}", path.display())),
        }
    });
    let _ = std::fs::remove_file(&staged);
    let _ = std::fs::remove_dir(&temp);
    placed
}

/// Writes a new file; a key is `0600` from the moment it exists, and an existing file is never
/// replaced (OPS-operator-program-fleetctl §15). The one writer of every private key the tool
/// makes, through [`write_all`] or [`write_key`]. A write that fails part-way removes what it
/// wrote. A public file at `path`, never over one that exists: what `package keygen --out <dir>`
/// writes beside the private key.
///
/// # Errors
/// Returns the message to print when the file exists or cannot be written.
pub(crate) fn write_public(path: &Path, contents: &str) -> Result<(), String> {
    write_file(path, contents.as_bytes(), false)
}

fn write_file(path: &Path, contents: &[u8], key: bool) -> Result<(), String> {
    use std::io::Write as _;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(if key { 0o600 } else { 0o644 });
    }
    #[cfg(not(unix))]
    let _ = key;
    let mut file = options
        .open(path)
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    file.write_all(contents)
        .and_then(|()| file.sync_all())
        .map_err(|e| {
            drop(file);
            let _ = std::fs::remove_file(path);
            format!("cannot write {}: {e}", path.display())
        })
}

/// Whether two directories sit on one file system (OPS-operator-program-fleetctl §8).
fn same_file_system(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        matches!(
            (std::fs::metadata(a), std::fs::metadata(b)),
            (Ok(a), Ok(b)) if a.dev() == b.dev()
        )
    }
    #[cfg(not(unix))]
    {
        let _ = (a, b);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An offline CA whose key file is missing or holds no key, or whose certificate cannot serve
    /// as a CA, is refused naming its file: the tool reads the key itself and hands it to
    /// `hivevm-pki`, whose errors name no file.
    /// Verifies: OPS-operator-program-fleetctl, DEV-libraries-packaged-before-published
    #[test]
    fn an_offline_ca_is_refused_naming_its_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let key = rcgen::KeyPair::generate().expect("key");
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let cert = params.self_signed(&key).expect("self-signed");
        std::fs::write(dir.path().join("ca.pem"), cert.pem()).expect("write");
        let error = load_authority(dir.path(), "ca").err().expect("no key file");
        assert!(error.contains("ca-key.pem"), "{error}");
        std::fs::write(dir.path().join("ca-key.pem"), "not a key").expect("write");
        let error = load_authority(dir.path(), "ca").err().expect("not a key");
        assert!(error.contains("ca-key.pem"), "{error}");
        std::fs::write(dir.path().join("ca-key.pem"), key.serialize_pem()).expect("write");
        assert!(load_authority(dir.path(), "ca").is_ok());
    }

    fn options(root: &Path) -> InitOptions {
        InitOptions {
            server_dir: root.join("server"),
            offline_dir: root.join("offline"),
            server_path: None,
            host_path: None,
            product: DEFAULT_PRODUCT.to_string(),
            organization: Organization::default(),
            names: vec!["fleet.example.com".to_string(), "10.0.0.5".to_string()],
            ca_days: CA_DAYS,
            bootstrap_ca_days: BOOTSTRAP_CA_DAYS,
            server_days: SERVER_DAYS,
            ca_keys_on_token: false,
        }
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .expect("read dir")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        names
    }

    fn parsed(file: &Path) -> Vec<u8> {
        let pem = std::fs::read(file).expect("read");
        hivevm_tls::certificates(&pem).expect("pem")[0]
            .as_ref()
            .to_vec()
    }

    // Verifies: OPS-operator-program-fleetctl
    #[test]
    fn init_splits_what_the_server_needs_from_what_stays_offline() {
        let root = tempfile::tempdir().expect("tempdir");
        let lines = init(&options(root.path())).expect("init");
        assert_eq!(
            files(&root.path().join("server")),
            [
                "bootstrap-ca-key.pem",
                "bootstrap-ca.pem",
                "client-ca-key.pem",
                "client-ca.pem",
                "server-key.pem",
                "server.pem",
                "server.toml.fragment"
            ]
        );
        assert_eq!(
            files(&root.path().join("offline")),
            [
                "package-signing-key.pk8",
                "package-signing-key.pub",
                "server-ca-key.pem",
                "server-ca.pem",
                "supervisor.toml.fragment"
            ]
        );
        let server_toml =
            std::fs::read_to_string(root.path().join("server/server.toml.fragment")).expect("read");
        assert!(
            server_toml.contains("bootstrap_ca_key_file = ")
                && server_toml.contains("bootstrap-ca-key.pem"),
            "{server_toml}"
        );
        let supervisor_toml =
            std::fs::read_to_string(root.path().join("offline/supervisor.toml.fragment"))
                .expect("read");
        assert!(
            supervisor_toml.contains("bootstrap.pem")
                && supervisor_toml.contains("bootstrap-key.pem"),
            "the fragment names where a host keeps the pair the Server issues: {supervisor_toml}"
        );
        assert!(lines
            .iter()
            .any(|l| l.starts_with("notice: both directories")));
    }

    /// The package signing key lands offline, and what it signs passes the Client's check under
    /// the `verification_key` the fragment names (OPS-operator-program-fleetctl §7).
    // Verifies: OPS-operator-program-fleetctl
    #[test]
    fn init_makes_the_package_signing_key_offline_and_names_its_public_half() {
        use ring::signature::{Ed25519KeyPair, KeyPair as _};
        let root = tempfile::tempdir().expect("tempdir");
        init(&options(root.path())).expect("init");
        let offline = root.path().join("offline");
        let pkcs8 = std::fs::read(offline.join("package-signing-key.pk8")).expect("read");
        let keypair = Ed25519KeyPair::from_pkcs8(&pkcs8).expect("a PKCS#8 Ed25519 key");
        let public = hex::encode(keypair.public_key().as_ref());
        assert_eq!(
            std::fs::read_to_string(offline.join("package-signing-key.pub")).expect("read"),
            format!("{public}\n")
        );
        let fragment: toml::Table =
            std::fs::read_to_string(offline.join("supervisor.toml.fragment"))
                .expect("read")
                .parse()
                .expect("toml");
        let named = fragment["packages"]["verification_key"]
            .as_str()
            .expect("verification_key");
        assert_eq!(named, public);
        let signature = keypair.sign(b"an artifact");
        assert!(
            hivevm_pki::read::ed25519_verifies(
                &hex::decode(named).expect("hex"),
                b"an artifact",
                signature.as_ref()
            ),
            "the Client's check accepts it"
        );
        assert!(
            files(&root.path().join("server"))
                .iter()
                .all(|name| !name.starts_with("package-signing-key")),
            "no package signing key on the Server host"
        );
    }

    /// With `--ml-dsa`, `init` makes the ML-DSA-65 key pair offline beside the Ed25519 one: the
    /// seed owner-only, the public key as `package-signing-key-ml-dsa.pub`, named in the host's
    /// fragment, and what the seed signs verifies under it; nothing reaches the Server's side, and
    /// without the flag nothing names it (SEC-post-quantum-hybrid §20).
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn init_with_ml_dsa_makes_the_second_key_pair_into_the_fleet_files() {
        let root = tempfile::tempdir().expect("tempdir");
        init_with(&options(root.path()), true).expect("init");
        let offline = root.path().join("offline");
        assert_eq!(
            files(&offline),
            [
                "package-signing-key-ml-dsa.pub",
                "package-signing-key-ml-dsa.seed",
                "package-signing-key.pk8",
                "package-signing-key.pub",
                "server-ca-key.pem",
                "server-ca-ml-dsa-key.pem",
                "server-ca-ml-dsa.pem",
                "server-ca.pem",
                "supervisor.toml.fragment"
            ]
        );
        let seed = std::fs::read(offline.join("package-signing-key-ml-dsa.seed")).expect("read");
        assert_eq!(seed.len(), 32, "the FIPS 204 seed");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(offline.join("package-signing-key-ml-dsa.seed"))
                .expect("metadata")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "{mode:o}");
        }
        let public =
            std::fs::read_to_string(offline.join("package-signing-key-ml-dsa.pub")).expect("read");
        let public = public.strip_suffix('\n').expect("one line");
        let key = fleet_protocol::package::ml_dsa_public_key(public).expect("an ML-DSA-65 key");
        let fragment: toml::Table =
            std::fs::read_to_string(offline.join("supervisor.toml.fragment"))
                .expect("read")
                .parse()
                .expect("toml");
        assert_eq!(
            fragment["packages"]["verification_key_ml_dsa"].as_str(),
            Some(public)
        );
        assert!(fragment["packages"]["verification_key"].as_str().is_some());
        let signing = hivevm_pki::ml_dsa::MlDsaKey::from_seed(&seed).expect("a seed");
        let signature =
            hex::decode(crate::package::ml_dsa_sign(&signing, b"a statement").expect("sign"))
                .expect("hex");
        assert!(
            fleet_protocol::package::pair::MlDsa65Key::from_bytes(&key)
                .expect("key")
                .verifies(b"a statement", &signature),
            "the seed signs for the public key"
        );
        assert!(files(&root.path().join("server"))
            .iter()
            .all(|name| !name.starts_with("package-signing-key")));

        let without = tempfile::tempdir().expect("tempdir");
        init(&options(without.path())).expect("init");
        let fragment =
            std::fs::read_to_string(without.path().join("offline/supervisor.toml.fragment"))
                .expect("read");
        assert!(!fragment.contains("verification_key_ml_dsa"), "{fragment}");
    }

    // Verifies: OPS-operator-program-fleetctl
    #[cfg(unix)]
    #[test]
    fn keys_are_owner_only_and_new_directories_private() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = tempfile::tempdir().expect("tempdir");
        init(&options(root.path())).expect("init");
        for dir in ["server", "offline"] {
            let dir = root.path().join(dir);
            let mode = std::fs::metadata(&dir).expect("meta").permissions().mode() & 0o777;
            assert_eq!(mode, 0o700, "{}", dir.display());
            for name in files(&dir) {
                let mode = std::fs::metadata(dir.join(&name))
                    .expect("meta")
                    .permissions()
                    .mode()
                    & 0o777;
                let expected = if name.ends_with("-key.pem") || name.ends_with(".pk8") {
                    0o600
                } else {
                    0o644
                };
                assert_eq!(mode, expected, "{name}");
            }
        }
    }

    // Every key `pki init` writes to a PEM file, the three CAs' and the server certificate's, is
    // ECDSA P-256 whatever rcgen's default is (OPS-operator-program-fleetctl §5).
    // Verifies: OPS-operator-program-fleetctl
    #[test]
    fn every_key_init_makes_is_ecdsa_p256() {
        let root = tempfile::tempdir().expect("tempdir");
        init(&options(root.path())).expect("init");
        let mut keys = Vec::new();
        for dir in ["server", "offline"] {
            let dir = root.path().join(dir);
            for name in files(&dir).into_iter().filter(|n| n.ends_with("-key.pem")) {
                let pem = std::fs::read_to_string(dir.join(&name)).expect("read");
                let key = KeyPair::from_pem(&pem).expect("key");
                assert_eq!(key.algorithm(), &rcgen::PKCS_ECDSA_P256_SHA256, "{name}");
                keys.push(name);
            }
        }
        keys.sort();
        assert_eq!(
            keys,
            [
                "bootstrap-ca-key.pem",
                "client-ca-key.pem",
                "server-ca-key.pem",
                "server-key.pem"
            ]
        );
    }

    // Verifies: OPS-operator-program-fleetctl
    #[test]
    fn a_second_init_refuses_and_writes_nothing() {
        let root = tempfile::tempdir().expect("tempdir");
        init(&options(root.path())).expect("init");
        let before = std::fs::read(root.path().join("server/server.pem")).expect("read");
        let error = init(&options(root.path())).expect_err("refused");
        assert!(error.contains("exists"), "{error}");
        assert_eq!(
            std::fs::read(root.path().join("server/server.pem")).expect("read"),
            before
        );
        assert!(
            files(&root.path().join("server"))
                .iter()
                .all(|n| !n.starts_with(".pki-")),
            "no temporary directory is left"
        );
    }

    // Verifies: OPS-operator-program-fleetctl
    #[test]
    fn the_cas_have_their_own_subjects_and_sign_no_ca() {
        let root = tempfile::tempdir().expect("tempdir");
        init(&options(root.path())).expect("init");
        let mut subjects = Vec::new();
        for file in [
            "offline/server-ca.pem",
            "server/client-ca.pem",
            "server/bootstrap-ca.pem",
        ] {
            let der = parsed(&root.path().join(file));
            let (_, cert) = X509Certificate::from_der(&der).expect("parse");
            let constraints = cert
                .basic_constraints()
                .expect("ext")
                .expect("present")
                .value;
            assert!(constraints.ca, "{file}");
            assert_eq!(constraints.path_len_constraint, Some(0), "{file}");
            subjects.push(cert.subject().to_string());
        }
        assert_eq!(
            subjects,
            [
                "CN=OpAMP Fleet Server CA",
                "CN=OpAMP Fleet Client CA",
                "CN=OpAMP Fleet Bootstrap CA"
            ]
        );
    }

    fn acme() -> Organization {
        Organization {
            organization: Some("Acme AG".to_string()),
            organizational_unit: Some("IT".to_string()),
        }
    }

    /// Every CA and the server certificate are named by product and role, with the operator's
    /// organization, in the order O, OU, CN (OPS-operator-program-fleetctl §9, §10 and §18).
    // Verifies: OPS-operator-program-fleetctl
    #[test]
    fn init_names_every_certificate_by_product_role_and_organization() {
        let root = tempfile::tempdir().expect("tempdir");
        let mut o = options(root.path());
        o.product = "Acme Fleet".to_string();
        o.organization = acme();
        init(&o).expect("init");
        for (file, subject) in [
            (
                "offline/server-ca.pem",
                "O=Acme AG, OU=IT, CN=Acme Fleet Server CA",
            ),
            (
                "server/client-ca.pem",
                "O=Acme AG, OU=IT, CN=Acme Fleet Client CA",
            ),
            (
                "server/bootstrap-ca.pem",
                "O=Acme AG, OU=IT, CN=Acme Fleet Bootstrap CA",
            ),
            (
                "server/server.pem",
                "O=Acme AG, OU=IT, CN=Acme Fleet Server Certificate",
            ),
        ] {
            let ending = read_ending(&root.path().join(file)).expect("read");
            assert_eq!(ending.end.subject, subject, "{file}");
        }
    }

    /// `server-cert` carries the server CA's O and OU, and a flag replaces one alone
    /// (OPS-operator-program-fleetctl §10).
    // Verifies: OPS-operator-program-fleetctl
    #[test]
    fn server_cert_takes_the_cas_organization_and_a_flag_replaces_it() {
        let root = tempfile::tempdir().expect("tempdir");
        let mut o = options(root.path());
        o.organization = acme();
        init(&o).expect("init");
        let gateway_unit = Organization {
            organization: None,
            organizational_unit: Some("Gateways".to_string()),
        };
        for (out, organization, subject) in [
            (
                "same",
                Organization::default(),
                "O=Acme AG, OU=IT, CN=OpAMP Fleet Server Certificate",
            ),
            (
                "unit",
                gateway_unit,
                "O=Acme AG, OU=Gateways, CN=OpAMP Fleet Server Certificate",
            ),
        ] {
            server_cert(
                &root.path().join("offline"),
                &["gw.example.com".to_string()],
                &organization,
                90,
                &root.path().join(out),
            )
            .expect("server-cert");
            let ending = read_ending(&root.path().join(out).join("server.pem")).expect("read");
            assert_eq!(ending.end.subject, subject, "{out}");
        }
    }

    /// A product and an organization at their bounds are taken, and past them refused in the words
    /// of today (OPS-operator-program-fleetctl §17 and §18).
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn a_product_and_an_organization_at_their_bounds_are_taken_and_past_them_refused() {
        assert_eq!(check_product(&"x".repeat(40)), Ok(()));
        let product = "x".repeat(41);
        assert_eq!(
            check_product(&product),
            Err(format!(
                "--product {product:?}: letters, digits, space, '.' and '-', 1 to 40 characters, \
                 no leading or trailing space"
            ))
        );
        let organization = |value: String| Organization {
            organization: Some(value),
            organizational_unit: None,
        };
        assert_eq!(organization("ü".repeat(64)).check(), Ok(()));
        let past = "ü".repeat(65);
        assert_eq!(
            organization(past.clone()).check(),
            Err(format!(
                "--organization {past:?}: 1 to 64 characters without control characters"
            ))
        );
    }

    /// A product or an organization outside its grammar is refused, and nothing is written
    /// (OPS-operator-program-fleetctl §17 and §18).
    // Verifies: OPS-operator-program-fleetctl
    #[test]
    fn a_bad_product_or_organization_is_refused() {
        let root = tempfile::tempdir().expect("tempdir");
        let mut o = options(root.path());
        o.product = " Acme".to_string();
        assert!(init(&o).is_err(), "a leading space was accepted");
        let mut o = options(root.path());
        o.organization.organization = Some("a\nb".to_string());
        assert!(init(&o).is_err(), "a control character was accepted");
        let mut o = options(root.path());
        o.organization.organizational_unit = Some("x".repeat(65));
        assert!(init(&o).is_err(), "65 characters were accepted");
        assert!(!root.path().join("server").exists(), "nothing was written");
    }

    // Verifies: OPS-operator-program-fleetctl
    #[test]
    fn a_server_certificate_names_what_is_dialled_and_the_loopback() {
        use x509_parser::extensions::GeneralName;
        let root = tempfile::tempdir().expect("tempdir");
        init(&options(root.path())).expect("init");
        let der = parsed(&root.path().join("server/server.pem"));
        let (_, cert) = X509Certificate::from_der(&der).expect("parse");
        let san = cert
            .subject_alternative_name()
            .expect("ext")
            .expect("present")
            .value;
        let names: Vec<String> = san
            .general_names
            .iter()
            .map(|name| match name {
                GeneralName::DNSName(dns) => (*dns).to_string(),
                GeneralName::IPAddress(ip) => match ip.len() {
                    4 => std::net::IpAddr::from(<[u8; 4]>::try_from(*ip).expect("v4")).to_string(),
                    _ => std::net::IpAddr::from(<[u8; 16]>::try_from(*ip).expect("v6")).to_string(),
                },
                other => format!("{other:?}"),
            })
            .collect();
        assert_eq!(names, ["fleet.example.com", "10.0.0.5", "127.0.0.1", "::1"]);
        assert_eq!(
            cert.subject().to_string(),
            "CN=OpAMP Fleet Server Certificate"
        );
    }

    // Verifies: OPS-operator-program-fleetctl
    #[test]
    fn a_wildcard_an_empty_name_and_a_bad_product_are_refused() {
        let root = tempfile::tempdir().expect("tempdir");
        for name in ["*.example.com", "", "under_score.example"] {
            let mut o = options(root.path());
            o.names = vec![name.to_string()];
            assert!(init(&o).is_err(), "{name:?} was accepted");
        }
        let mut o = options(root.path());
        o.names.clear();
        assert!(init(&o).is_err(), "no --name was accepted");
        let mut o = options(root.path());
        o.product = "a/b".to_string();
        assert!(init(&o).is_err(), "a product with '/' was accepted");
        assert!(!root.path().join("server").exists(), "nothing was written");
    }

    // Verifies: OPS-operator-program-fleetctl
    #[test]
    fn a_certificate_never_outlives_its_ca() {
        let root = tempfile::tempdir().expect("tempdir");
        let mut o = options(root.path());
        o.ca_days = 10;
        init(&o).expect("init");
        let ca = read_ending(&root.path().join("offline/server-ca.pem")).expect("ca");
        let server = read_ending(&root.path().join("server/server.pem")).expect("server");
        assert_eq!(server.end.not_after, ca.end.not_after);
        let lines = server_cert(
            &root.path().join("offline"),
            &["fleet.example.com".to_string()],
            &Organization::default(),
            SERVER_DAYS,
            &root.path().join("next"),
        )
        .expect("server-cert");
        assert!(lines
            .iter()
            .any(|l| l.starts_with("notice: the certificate ends with")));
    }

    // Verifies: OPS-operator-program-fleetctl
    #[test]
    fn server_cert_signs_with_the_offline_server_ca() {
        let root = tempfile::tempdir().expect("tempdir");
        init(&options(root.path())).expect("init");
        server_cert(
            &root.path().join("offline"),
            &["gw.example.com".to_string()],
            &Organization::default(),
            90,
            &root.path().join("gw"),
        )
        .expect("server-cert");
        let leaf_der = parsed(&root.path().join("gw/server.pem"));
        let ca_der = parsed(&root.path().join("offline/server-ca.pem"));
        let (_, leaf_cert) = X509Certificate::from_der(&leaf_der).expect("leaf");
        let (_, ca_cert) = X509Certificate::from_der(&ca_der).expect("ca");
        leaf_cert
            .verify_signature(Some(ca_cert.public_key()))
            .expect("signed by the server CA");
    }

    /// `bootstrap-ca` makes a CA of the bootstrap CA's subject and life, refusing to overwrite.
    // Verifies: OPS-operator-program-fleetctl
    #[test]
    fn bootstrap_ca_makes_a_new_ca_for_the_server() {
        let root = tempfile::tempdir().expect("tempdir");
        let out = root.path().join("next");
        bootstrap_ca("Acme Fleet", &acme(), BOOTSTRAP_CA_DAYS, &out).expect("bootstrap-ca");
        assert_eq!(files(&out), ["bootstrap-ca-key.pem", "bootstrap-ca.pem"]);
        let ca = read_ending(&out.join("bootstrap-ca.pem")).expect("read");
        assert_eq!(
            ca.end.subject,
            "O=Acme AG, OU=IT, CN=Acme Fleet Bootstrap CA"
        );
        assert_eq!((ca.end.not_after - ca.end.not_before).whole_days(), 365);
        // The Server starts on it and signs with it.
        let enrolment = fleet_server::config::EnrolmentConfig {
            bootstrap_ca_file: Some(out.join("bootstrap-ca.pem")),
            bootstrap_ca_key_file: Some(out.join("bootstrap-ca-key.pem")),
            bootstrap_ca_key_label: None,
            max_pending_per_bootstrap:
                fleet_server::trust::enrolment::DEFAULT_MAX_PENDING_PER_BOOTSTRAP,
            token_listen: None,
        };
        assert!(
            fleet_server::trust::ca::BootstrapCa::from_config(&enrolment, None)
                .expect("the Server loads it")
                .is_some()
        );
        assert!(
            bootstrap_ca(DEFAULT_PRODUCT, &Organization::default(), 365, &out).is_err(),
            "nothing is overwritten"
        );
        assert!(
            bootstrap_ca("a/b", &Organization::default(), 365, &root.path().join("x")).is_err()
        );
    }

    /// The line `pki status` prints for a certificate that is valid, ending and ended, and
    /// the exit code, in the words of today: the fixed certificate of the contract's examples,
    /// valid from 2026-01-01 to 2036-01-01, at three fixed times.
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn a_certificate_s_end_is_said_in_the_words_of_today() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("ca.pem");
        std::fs::write(
            &file,
            include_bytes!("../../fleet-protocol/examples/bootstrap-certificate.pem"),
        )
        .expect("write");
        let ending = read_ending(&file).expect("read");
        let at = |unix: i64| OffsetDateTime::from_unix_timestamp(unix).expect("time");
        let (fine, soon, ended) = (at(1_893_456_000), at(2_081_721_600), at(2_082_931_200));
        let rest = format!(
            "2036-01-01  serial 1e8c0e0af9e7a9c1a4467449a8bd35e74c499dbc  \
             CN=OpAMP Fleet Bootstrap Certificate  ({})",
            file.display()
        );
        // Raw, as the column holds a run of spaces
        // (`crates/fleet-protocol/tests/string_literals.rs`).
        assert_eq!(ending.line(fine), format!(r"ok        2191 days  {rest}"));
        assert_eq!(ending.line(soon), format!("ENDS SOON 12 days  {rest}"));
        // Raw, as the column holds a run of spaces
        // (`crates/fleet-protocol/tests/string_literals.rs`).
        assert_eq!(ending.line(ended), format!(r"ENDED     -2 days  {rest}"));
        let endings = [ending];
        assert_eq!(
            [fine, soon, ended].map(|now| exit_code(&endings, now)),
            [0, 1, 2]
        );
        std::fs::write(
            &file,
            "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n",
        )
        .expect("write");
        assert_eq!(
            read_ending(&file).expect_err("no certificate"),
            format!(
                "cannot read {}: Parsing Error: Der(UnexpectedTag {{ expected: Some(Tag(16)), \
                 actual: Tag(0) }})",
                file.display()
            )
        );
    }

    // Verifies: OPS-operator-program-fleetctl
    #[test]
    fn status_lists_the_offline_certificates_and_a_fresh_set_is_not_ending() {
        let root = tempfile::tempdir().expect("tempdir");
        init(&options(root.path())).expect("init");
        let endings = status(&root.path().join("offline")).expect("status");
        let names: Vec<String> = endings
            .iter()
            .map(|ending| {
                ending
                    .file
                    .file_name()
                    .expect("name")
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names, ["server-ca.pem"]);
        let now = OffsetDateTime::now_utc();
        assert_eq!(exit_code(&endings, now), 0);
        let serial = &endings[0].end.serial;
        assert!(endings[0].line(now).contains(&format!("serial {serial}")));
        // A directory `init` did not write is refused, not listed as empty.
        assert!(status(root.path()).is_err());
    }

    /// The bootstrap CA lives a year, the server CA and the client CA ten
    /// (OPS-operator-program-fleetctl §13).
    // Verifies: OPS-operator-program-fleetctl
    #[test]
    fn the_bootstrap_ca_lives_a_year_and_the_others_ten() {
        let root = tempfile::tempdir().expect("tempdir");
        init(&options(root.path())).expect("init");
        for (file, days) in [
            ("offline/server-ca.pem", 3650),
            ("server/client-ca.pem", 3650),
            ("server/bootstrap-ca.pem", 365),
        ] {
            let ca = read_ending(&root.path().join(file)).expect("read");
            let life = ca.end.not_after - ca.end.not_before;
            assert!(
                life >= Duration::days(days) && life <= Duration::days(days) + Duration::minutes(6),
                "{file} lives {life}"
            );
        }
    }

    /// `opamp-fleetctl pki status` and `server pki status` over the same certificate print the
    /// same line, read and worded by the one function of the contract,
    /// `fleet_protocol::pki_status`.
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn both_status_commands_print_one_line_for_one_certificate() {
        let root = tempfile::tempdir().expect("tempdir");
        let file = root.path().join("server-ca.pem");
        let key = KeyPair::generate().expect("key");
        let mut params = CertificateParams::default();
        params.distinguished_name.push(DnType::CommonName, "fleet");
        // A whole second, as a certificate's times are, so the days left are the 20 it was made
        // with.
        let now = OffsetDateTime::now_utc()
            .replace_nanosecond(0)
            .expect("a whole second");
        params.not_before = now - Duration::days(380);
        params.not_after = now + Duration::days(20);
        std::fs::write(&file, params.self_signed(&key).expect("sign").pem()).expect("write");

        let tool = read_ending(&file).expect("tool").line(now);
        let server = fleet_server::trust::pki::read_ending(&file)
            .expect("server")
            .line(now);
        assert_eq!(tool, server);
        assert!(tool.starts_with("ENDS SOON 20 days  "), "{tool}");
    }

    /// A `bootstrap.p12` under `password`, of a fresh key and a certificate for it, in `dir`.
    fn bootstrap_p12(dir: &Path, password: &str) -> (PathBuf, KeyPair) {
        let key = KeyPair::generate().expect("key");
        let certificate = CertificateParams::new(vec!["bootstrap".to_string()])
            .expect("params")
            .self_signed(&key)
            .expect("certificate");
        let file = dir.join("bootstrap.p12");
        let sealed =
            fleet_protocol::pkcs12::file::seal(certificate.der(), &key.serialize_der(), password)
                .expect("sealed");
        std::fs::write(&file, sealed).expect("written");
        (file, key)
    }

    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn p12_extract_writes_the_certificate_and_its_key_the_key_owner_only() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (file, key) = bootstrap_p12(dir.path(), "four");
        let out = dir.path().join("out");
        let lines = p12_extract(&file, "four", &out).expect("extracted");
        assert!(lines[0].contains("bootstrap.pem") && !lines[0].contains("PRIVATE KEY"));

        let key_pem = std::fs::read_to_string(out.join("bootstrap-key.pem")).expect("key");
        let extracted = KeyPair::from_pem(&key_pem).expect("a PKCS#8 key");
        assert_eq!(extracted.public_key_raw(), key.public_key_raw());
        let der = parsed(&out.join("bootstrap.pem"));
        let (_, certificate) = X509Certificate::from_der(&der).expect("a certificate");
        assert_eq!(
            certificate.public_key().subject_public_key.data.as_ref(),
            key.public_key_raw(),
            "the certificate is the key's"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = |name: &str| {
                std::fs::metadata(out.join(name))
                    .expect("meta")
                    .permissions()
                    .mode()
                    & 0o777
            };
            assert_eq!(mode("bootstrap-key.pem"), 0o600);
            assert_eq!(mode("bootstrap.pem"), 0o644);
        }
    }

    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn p12_extract_refuses_what_does_not_open_and_writes_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (file, _) = bootstrap_p12(dir.path(), "four");
        let out = dir.path().join("out");
        let wrong = p12_extract(&file, "five!", &out).expect_err("wrong password");
        assert!(wrong.contains("password does not open it"), "{wrong}");

        let garbage = dir.path().join("garbage.p12");
        std::fs::write(&garbage, b"no PKCS#12 file").expect("written");
        assert!(p12_extract(&garbage, "four", &out).is_err());

        let large = dir.path().join("large.p12");
        let limit = usize::try_from(fleet_protocol::pkcs12::MAX_FILE_BYTES).expect("small");
        std::fs::write(&large, vec![0u8; limit + 1]).expect("written");
        let refused = p12_extract(&large, "four", &out).expect_err("too large");
        assert!(refused.contains("larger than"), "{refused}");
        assert!(!out.exists(), "nothing was written");
    }

    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn p12_extract_overwrites_neither_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (file, _) = bootstrap_p12(dir.path(), "four");
        let out = dir.path().join("out");
        std::fs::create_dir(&out).expect("out");
        std::fs::write(out.join("bootstrap.pem"), b"kept").expect("written");
        let refused = p12_extract(&file, "four", &out).expect_err("exists");
        assert!(refused.contains("bootstrap.pem exists"), "{refused}");
        assert_eq!(
            std::fs::read(out.join("bootstrap.pem")).expect("read"),
            b"kept"
        );
        assert!(!out.join("bootstrap-key.pem").exists());
    }

    /// The passwords and keys these tools read and write are held in buffers wiped when they are
    /// dropped: were any of them a plain buffer again, this would not compile.
    /// Verifies: SEC-client-secrets-kept-close
    #[test]
    fn the_tools_hold_passwords_and_keys_in_zeroizing_buffers() {
        fn contents(file: File) -> Zeroizing<Vec<u8>> {
            file.contents
        }
        fn made_key(made: Made) -> Zeroizing<String> {
            made.key_pem
        }
        fn asks(file: &Path) -> Result<Zeroizing<String>, String> {
            p12_password(Some(file), false, file)
        }
        fn makes() -> Zeroizing<Vec<u8>> {
            crate::package::signing_key().expect("a key").0
        }
        fn creates() -> Zeroizing<String> {
            authority("Test CA", &Organization::default(), 1)
                .expect("a CA")
                .1
        }

        let dir = tempfile::tempdir().expect("tempdir");
        let password_file = dir.path().join("password");
        std::fs::write(&password_file, "four\n").expect("written");
        assert_eq!(asks(&password_file).expect("read").as_str(), "four");
        assert!(!makes().is_empty());
        assert_eq!(*contents(key("key.pem", "pem")), b"pem");
        assert!(creates().starts_with("-----BEGIN PRIVATE KEY-----"));
        let made = Made {
            cert_pem: String::new(),
            key_pem: Zeroizing::new("key".to_string()),
            serial: String::new(),
            cut: false,
        };
        assert_eq!(made_key(made).as_str(), "key");
    }

    /// A `--password-file` is refused in the words of today: a file that cannot be read or is too
    /// large with the reader's own error after the flag, and a file not UTF-8 or with an empty
    /// first line with the flag and the path (OPS-operator-program-fleetctl §25).
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn a_password_file_it_cannot_take_is_refused_in_the_words_of_today() {
        let dir = tempfile::tempdir().expect("tempdir");
        let reader = |path: &Path| {
            hivevm_nofollow::read_privileged(
                path,
                &[],
                None,
                hivevm_nofollow::Named::ByAdministrator,
                4096,
            )
            .expect_err("the reader refuses it")
        };
        let p12 = dir.path().join("never read.p12");
        let missing = dir.path().join("none");
        assert_eq!(
            p12_password(Some(&missing), false, &p12).expect_err("missing"),
            format!("--password-file: {}", reader(&missing))
        );
        let file = dir.path().join("pass");
        std::fs::write(&file, vec![b'x'; 4097]).expect("write");
        assert_eq!(
            p12_password(Some(&file), false, &p12).expect_err("too large"),
            format!("--password-file: {}", reader(&file))
        );
        for (content, refusal) in [
            (vec![0xff, b'\n'], "not UTF-8 text"),
            (b"\nsecret".to_vec(), "its first line is empty"),
        ] {
            std::fs::write(&file, content).expect("write");
            assert_eq!(
                p12_password(Some(&file), false, &p12).expect_err(refusal),
                format!("--password-file {}: {refusal}", file.display())
            );
        }
    }

    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn the_password_comes_from_a_file_or_a_terminal_and_never_from_a_flag() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("never read.p12");
        let refused = p12_password(None, false, &missing).expect_err("no terminal");
        assert!(refused.contains("--password-file"), "{refused}");

        let password_file = dir.path().join("password");
        std::fs::write(&password_file, "four\r\nsecond line").expect("written");
        assert_eq!(
            p12_password(Some(&password_file), false, &missing)
                .expect("read")
                .as_str(),
            "four"
        );

        #[derive(clap::Parser)]
        struct Pki {
            #[command(subcommand)]
            command: Command,
        }
        use clap::Parser as _;
        let parsed = Pki::try_parse_from([
            "pki",
            "p12-extract",
            "bootstrap.p12",
            "--out",
            "out",
            "--password",
            "four",
        ]);
        assert!(parsed.is_err(), "no flag takes the password itself");
    }

    /// With the CA keys on the token, `init` makes neither the client CA nor the bootstrap CA,
    /// writes none of their four files, and its fragment names `[tls]` alone.
    /// Verifies: OPS-operator-program-fleetctl, SEC-admission-bootstrap-ca-optional
    #[test]
    fn init_with_the_ca_keys_on_the_token_leaves_both_cas_to_it() {
        let root = tempfile::tempdir().expect("tempdir");
        let lines = init(&InitOptions {
            ca_keys_on_token: true,
            ..options(root.path())
        })
        .expect("init");
        assert_eq!(
            files(&root.path().join("server")),
            ["server-key.pem", "server.pem", "server.toml.fragment"]
        );
        let fragment = std::fs::read_to_string(root.path().join("server/server.toml.fragment"))
            .expect("fragment");
        assert!(fragment.starts_with("[tls]"), "{fragment}");
        assert!(
            !fragment.contains("[client_ca]") && !fragment.contains("[enrolment]"),
            "{fragment}"
        );
        assert!(
            lines.iter().any(|line| line.contains("pki token-init")),
            "{lines:?}"
        );
    }

    /// What a test on a token holds while it runs: SoftHSM2 aborts when one thread lists the
    /// slots while another initialises a token, so the tests of this process take turns.
    type Turn = std::sync::MutexGuard<'static, ()>;

    /// Names SoftHSM2 a token directory of this process's own, once, before the process first
    /// loads the module, as `own_token_directory` of `crates/fleet-server/tests/support/token.rs`
    /// does for the Server's tests: SoftHSM2 aborts a process that finds two tokens other
    /// processes are still initialising in its directory.
    fn own_token_directory() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let beside = std::env::var_os("SOFTHSM2_CONF")
                .and_then(|conf| PathBuf::from(conf).parent().map(PathBuf::from))
                .unwrap_or_else(std::env::temp_dir);
            let mut made = tempfile::Builder::new();
            made.prefix("process-");
            let dir = made
                .tempdir_in(&beside)
                .or_else(|_| made.tempdir())
                .expect("a directory for this process's tokens")
                .keep();
            std::fs::create_dir(dir.join("tokens")).expect("token directory");
            let conf = dir.join("softhsm2.conf");
            std::fs::write(
                &conf,
                format!(
                    "directories.tokendir = {}\nobjectstore.backend = file\nlog.level = ERROR\n",
                    dir.join("tokens").display()
                ),
            )
            .expect("softhsm2.conf");
            std::env::set_var("SOFTHSM2_CONF", conf);
        });
    }

    /// A fresh SoftHSM2 token for one test, on the module `FLEET_TEST_PKCS11_MODULE` names, in this
    /// process's own token directory, the directory of its PIN file, and the test's turn on the
    /// module; `None`, said aloud, without one.
    fn fresh_token() -> Option<(crate::token::TokenOptions, (tempfile::TempDir, Turn))> {
        use cryptoki::session::UserType;
        use cryptoki::types::AuthPin;
        let Some(module) = std::env::var_os("FLEET_TEST_PKCS11_MODULE").filter(|m| !m.is_empty())
        else {
            eprintln!(
                "skipped: no PKCS#11 token — set FLEET_TEST_PKCS11_MODULE, and with SoftHSM2 \
                 SOFTHSM2_CONF, to run the tests of pki token-init"
            );
            return None;
        };
        own_token_directory();
        static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let turn = TURN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let context = hivevm_pki::pkcs11::context(std::path::Path::new(&module)).expect("module");
        let random = |n: usize| hex::encode(&nonce().expect("random")[..n]);
        let label = format!("fleetctl-{}", random(6));
        let (so_pin, user_pin) = (AuthPin::from(random(8).as_str()), random(8));
        let free = context
            .get_all_slots()
            .expect("slots")
            .into_iter()
            .find(|slot| {
                context
                    .get_token_info(*slot)
                    .is_ok_and(|info| !info.token_initialized())
            })
            .expect("a free slot");
        context
            .init_token(free, &so_pin, &label)
            .expect("init token");
        let slot = hivevm_pki::pkcs11::slot_of(&context, &label).expect("the token");
        let session = context.open_rw_session(slot).expect("session");
        session.login(UserType::So, Some(&so_pin)).expect("SO");
        session
            .init_pin(&AuthPin::from(user_pin.as_str()))
            .expect("PIN");
        session.logout().expect("logout");
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("pin"), &user_pin).expect("PIN file");
        Some((
            crate::token::TokenOptions {
                pkcs11_module: module.into(),
                token_label: label,
                pin_file: dir.path().join("pin"),
            },
            (dir, turn),
        ))
    }

    /// A token that is not there, a PIN it refuses, and a module that does not load are each
    /// refused in the words the tool gives today.
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn a_token_it_cannot_open_is_refused_in_the_words_of_today() {
        let Some((options, _dir)) = fresh_token() else {
            return;
        };
        let open = |options: &crate::token::TokenOptions| {
            crate::token::Token::open(options)
                .map(|_| ())
                .expect_err("refused")
        };
        let missing = crate::token::TokenOptions {
            token_label: "no-such-token".to_string(),
            ..options.clone()
        };
        assert_eq!(
            open(&missing),
            "--token-label \"no-such-token\": no token of the module carries this label"
        );
        let wrong = options.pin_file.with_file_name("wrong-pin");
        std::fs::write(&wrong, "not-the-pin").expect("wrong PIN");
        let refused = crate::token::TokenOptions {
            pin_file: wrong.clone(),
            ..options.clone()
        };
        assert_eq!(
            open(&refused),
            format!(
                "--pin-file {}: the token refuses the PIN: Function::Login: PinIncorrect",
                wrong.display()
            )
        );
        let gone = options.pin_file.with_file_name("no-such-module.so");
        let unloaded = crate::token::TokenOptions {
            pkcs11_module: gone.clone(),
            ..options
        };
        // The loader's words for a module that is not there, as glibc's `dlerror` gives them.
        let path = gone.display();
        assert_eq!(
            open(&unloaded),
            format!(
                "--pkcs11-module {path}: libloading error ({path}: cannot open shared \
                 object file: No such file or directory)"
            )
        );
    }

    /// Whether the certificate in `file` is signed by its own key.
    fn self_signed(file: &Path) -> bool {
        let pem = std::fs::read_to_string(file).expect("certificate");
        let der = hivevm_tls::certificates(pem.as_bytes()).expect("pem")[0]
            .as_ref()
            .to_vec();
        let (_, cert) = X509Certificate::from_der(&der).expect("parse");
        cert.verify_signature(None).is_ok()
    }

    /// Whether the token holds a private key `label` that is sensitive and never extractable.
    fn unextractable(token: &crate::token::TokenOptions, label: &str) -> bool {
        use cryptoki::object::{Attribute, AttributeType, ObjectClass};
        let opened = crate::token::Token::open(token).expect("open");
        let session = opened.session_for_tests();
        let found = session
            .find_objects(&[
                Attribute::Class(ObjectClass::PRIVATE_KEY),
                Attribute::Label(label.as_bytes().to_vec()),
            ])
            .expect("find");
        let [key] = found.as_slice() else {
            return false;
        };
        session
            .get_attributes(
                *key,
                &[
                    AttributeType::Extractable,
                    AttributeType::Sensitive,
                    AttributeType::NeverExtractable,
                ],
            )
            .expect("attributes")
            .iter()
            .all(|attribute| match attribute {
                Attribute::Extractable(extractable) => !extractable,
                Attribute::Sensitive(set) | Attribute::NeverExtractable(set) => *set,
                _ => true,
            })
    }

    /// `pki token-init` makes the client CA's, the bootstrap CA's and the audit key on the token,
    /// none extractable, signs both CA certificates through it, writes no key file, and refuses a
    /// label the token holds already.
    /// Verifies: OPS-operator-program-fleetctl, SEC-admission-bootstrap-ca-optional
    #[test]
    fn token_init_makes_the_keys_on_the_token_and_writes_none() {
        let Some((token, _pin)) = fresh_token() else {
            return;
        };
        let root = tempfile::tempdir().expect("tempdir");
        let out = root.path().join("token");
        let made = |out: PathBuf| {
            token_init(&TokenInitOptions {
                token: token.clone(),
                out,
                product: DEFAULT_PRODUCT.to_string(),
                organization: Organization {
                    organization: Some("Acme".to_string()),
                    organizational_unit: None,
                },
                ca_days: CA_DAYS,
                bootstrap_ca_days: BOOTSTRAP_CA_DAYS,
                ml_dsa: false,
            })
        };
        let lines = made(out.clone()).expect("token-init");
        assert_eq!(
            files(&out),
            ["bootstrap-ca.pem", "client-ca.pem", "token.toml.fragment"],
            "no key file"
        );
        for label in [CLIENT_CA_LABEL, BOOTSTRAP_CA_LABEL, AUDIT_LABEL] {
            assert!(unextractable(&token, label), "{label}");
        }
        for file in ["client-ca.pem", "bootstrap-ca.pem"] {
            assert!(
                self_signed(&out.join(file)),
                "{file} is signed by its own key"
            );
        }
        let fragment = std::fs::read_to_string(out.join("token.toml.fragment")).expect("fragment");
        let parsed: toml::Table = toml::from_str(&fragment).expect("TOML");
        assert_eq!(
            parsed["client_ca"]["key_label"].as_str(),
            Some(CLIENT_CA_LABEL)
        );
        assert_eq!(
            parsed["enrolment"]["bootstrap_ca_key_label"].as_str(),
            Some(BOOTSTRAP_CA_LABEL)
        );
        assert_eq!(parsed["audit"]["key_label"].as_str(), Some(AUDIT_LABEL));
        assert_eq!(
            parsed["pkcs11"]["token_label"].as_str(),
            Some(token.token_label.as_str())
        );
        assert!(!fragment.contains("key_file"), "{fragment}");
        assert!(lines[0].contains(CLIENT_CA_LABEL), "{lines:?}");

        let err = made(root.path().join("again")).expect_err("the labels are held");
        assert!(err.contains(&format!("{CLIENT_CA_LABEL:?}")), "{err}");
        assert!(!root.path().join("again").exists(), "nothing was written");
    }

    /// `pki bootstrap-ca --pkcs11-module` makes the key on the token under a new label it prints,
    /// and writes the certificate alone.
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn a_new_bootstrap_ca_on_the_token_writes_its_certificate_alone() {
        let Some((token, _pin)) = fresh_token() else {
            return;
        };
        let root = tempfile::tempdir().expect("tempdir");
        let lines = bootstrap_ca_on_token(
            DEFAULT_PRODUCT,
            &Organization::default(),
            BOOTSTRAP_CA_DAYS,
            root.path(),
            &token,
        )
        .expect("bootstrap-ca");
        assert_eq!(files(root.path()), ["bootstrap-ca.pem"]);
        assert!(self_signed(&root.path().join("bootstrap-ca.pem")));
        let label = lines.last().expect("the label");
        assert!(label.starts_with("bootstrap-ca-"), "{label}");
        assert!(unextractable(&token, label), "{label}");
    }

    /// A `token-init` that fails after it made keys on the token, here because `--out` cannot be
    /// created, destroys them again and says so, so a rerun on the same token works.
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn a_token_init_that_fails_partway_leaves_the_token_as_it_was() {
        let Some((token, _turn)) = fresh_token() else {
            return;
        };
        let root = tempfile::tempdir().expect("tempdir");
        std::fs::write(root.path().join("a-file"), "").expect("a file");
        let options = |out: PathBuf| TokenInitOptions {
            token: token.clone(),
            out,
            product: DEFAULT_PRODUCT.to_string(),
            organization: Organization::default(),
            ca_days: CA_DAYS,
            bootstrap_ca_days: BOOTSTRAP_CA_DAYS,
            ml_dsa: false,
        };
        let err = token_init(&options(root.path().join("a-file").join("token")))
            .expect_err("--out cannot be created");
        assert!(err.contains("are destroyed again"), "{err}");
        let opened = crate::token::Token::open(&token).expect("open");
        for label in [CLIENT_CA_LABEL, BOOTSTRAP_CA_LABEL, AUDIT_LABEL] {
            assert!(!opened.holds(label).expect("search"), "{label} stays");
        }
        drop(opened);
        token_init(&options(root.path().join("token"))).expect("a rerun works");

        let err = bootstrap_ca_on_token(
            DEFAULT_PRODUCT,
            &Organization::default(),
            BOOTSTRAP_CA_DAYS,
            &root.path().join("a-file").join("bootstrap"),
            &token,
        )
        .expect_err("--out cannot be created");
        assert!(err.contains("are destroyed again"), "{err}");
    }

    /// The certificates of a PEM file, DER, in their order.
    fn all_certificates(file: &Path) -> Vec<Vec<u8>> {
        let pem = std::fs::read(file).expect("read");
        hivevm_tls::certificates(&pem)
            .expect("pem")
            .iter()
            .map(|der| der.as_ref().to_vec())
            .collect()
    }

    /// Whether the certificate `der` certifies an ML-DSA-65 key.
    fn is_ml_dsa(der: &[u8]) -> bool {
        let (_, cert) = X509Certificate::from_der(der).expect("parse");
        cert.public_key().algorithm.algorithm.to_id_string() == "2.16.840.1.101.3.4.3.18"
    }

    /// The subject of the certificate `der`.
    fn subject_line(der: &[u8]) -> String {
        X509Certificate::from_der(der)
            .expect("parse")
            .1
            .subject()
            .to_string()
    }

    /// A fresh fleet of `init --ml-dsa` under `root`.
    fn ml_dsa_fleet(root: &Path) -> Vec<String> {
        init_with(&options(root), true).expect("init --ml-dsa")
    }

    /// `init --ml-dsa` writes the classical and the ML-DSA files into both directories:
    /// `server-ca.pem` holds both server CAs, the classical one first, `client-cas.pem` both
    /// client CAs, and the fragments name the `_ml_dsa` keys; every key is `0600`.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn init_with_ml_dsa_makes_the_ml_dsa_set_beside_the_classical_one() {
        let root = tempfile::tempdir().expect("tempdir");
        let lines = ml_dsa_fleet(root.path());
        let (server, offline) = (root.path().join("server"), root.path().join("offline"));
        assert_eq!(
            files(&server),
            [
                "bootstrap-ca-key.pem",
                "bootstrap-ca.pem",
                "client-ca-key.pem",
                "client-ca-ml-dsa-key.pem",
                "client-ca-ml-dsa.pem",
                "client-ca.pem",
                "client-cas.pem",
                "server-key.pem",
                "server-ml-dsa-key.pem",
                "server-ml-dsa.pem",
                "server.pem",
                "server.toml.fragment"
            ]
        );
        let server_cas = all_certificates(&offline.join("server-ca.pem"));
        assert_eq!(server_cas.len(), 2);
        assert!(!is_ml_dsa(&server_cas[0]) && is_ml_dsa(&server_cas[1]));
        assert_eq!(server_cas[1], parsed(&offline.join("server-ca-ml-dsa.pem")));
        assert_eq!(
            subject_line(&server_cas[1]),
            "CN=OpAMP Fleet ML-DSA Server CA"
        );
        let client_cas = all_certificates(&server.join("client-cas.pem"));
        assert_eq!(
            client_cas,
            [
                parsed(&server.join("client-ca.pem")),
                parsed(&server.join("client-ca-ml-dsa.pem"))
            ]
        );
        assert_eq!(
            subject_line(&client_cas[1]),
            "CN=OpAMP Fleet ML-DSA Client CA"
        );
        assert!(is_ml_dsa(&parsed(&server.join("server-ml-dsa.pem"))));
        let fragment: toml::Table = toml::from_str(
            &std::fs::read_to_string(server.join("server.toml.fragment")).expect("read"),
        )
        .expect("toml");
        let named = |section: &str, key: &str| {
            fragment[section][key].as_str().map(|path| {
                Path::new(path)
                    .file_name()
                    .expect("name")
                    .to_string_lossy()
                    .into_owned()
            })
        };
        assert_eq!(
            named("tls", "client_ca_file").as_deref(),
            Some("client-cas.pem")
        );
        assert_eq!(
            named("tls", "cert_file_ml_dsa").as_deref(),
            Some("server-ml-dsa.pem")
        );
        assert_eq!(
            named("tls", "key_file_ml_dsa").as_deref(),
            Some("server-ml-dsa-key.pem")
        );
        assert_eq!(
            named("client_ca", "cert_file").as_deref(),
            Some("client-ca.pem")
        );
        assert_eq!(
            named("client_ca", "cert_file_ml_dsa").as_deref(),
            Some("client-ca-ml-dsa.pem")
        );
        assert_eq!(
            named("client_ca", "key_file_ml_dsa").as_deref(),
            Some("client-ca-ml-dsa-key.pem")
        );
        assert!(
            lines.iter().any(|line| line.contains("Gateway")),
            "{lines:?}"
        );
        #[cfg(unix)]
        for dir in [&server, &offline] {
            use std::os::unix::fs::PermissionsExt as _;
            let mode =
                |path: &Path| std::fs::metadata(path).expect("meta").permissions().mode() & 0o777;
            assert_eq!(mode(dir), 0o700, "{}", dir.display());
            for name in files(dir)
                .into_iter()
                .filter(|name| name.ends_with("-key.pem"))
            {
                assert_eq!(mode(&dir.join(&name)), 0o600, "{name}");
            }
        }
    }

    /// `server-cert --ml-dsa` signs an ML-DSA-65 `serverAuth` leaf with the ML-DSA server CA,
    /// with the names asked for and the loopback addresses, ending no later than its CA.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn server_cert_with_ml_dsa_signs_an_ml_dsa_leaf_of_the_ml_dsa_server_ca() {
        use x509_parser::extensions::GeneralName;
        let root = tempfile::tempdir().expect("tempdir");
        let mut o = options(root.path());
        o.ca_days = 10;
        init_with(&o, true).expect("init --ml-dsa");
        let out = root.path().join("gw");
        let lines = server_cert_ml_dsa(
            &root.path().join("offline"),
            &["gw.example.com".to_string(), "10.0.0.7".to_string()],
            &Organization::default(),
            SERVER_DAYS,
            &out,
        )
        .expect("server-cert --ml-dsa");
        assert_eq!(files(&out), ["server-ml-dsa-key.pem", "server-ml-dsa.pem"]);
        assert!(lines
            .iter()
            .any(|l| l.starts_with("notice: the certificate ends with")));
        let leaf_der = parsed(&out.join("server-ml-dsa.pem"));
        let ca_der = parsed(&root.path().join("offline/server-ca-ml-dsa.pem"));
        let (_, leaf) = X509Certificate::from_der(&leaf_der).expect("leaf");
        let (_, ca) = X509Certificate::from_der(&ca_der).expect("ca");
        assert!(is_ml_dsa(&leaf_der));
        hivevm_pki::ml_dsa::verify(
            ca.public_key().raw,
            leaf.tbs_certificate.as_ref(),
            leaf.signature_value.data.as_ref(),
        )
        .expect("signed by the ML-DSA server CA");
        assert_eq!(leaf.issuer(), ca.subject());
        assert_eq!(
            leaf.subject().to_string(),
            "CN=OpAMP Fleet ML-DSA Server Certificate"
        );
        let usage = leaf
            .extended_key_usage()
            .expect("ext")
            .expect("present")
            .value;
        assert!(usage.server_auth && !usage.client_auth);
        assert!(
            !leaf
                .basic_constraints()
                .expect("ext")
                .expect("present")
                .value
                .ca
        );
        let names: Vec<String> = leaf
            .subject_alternative_name()
            .expect("ext")
            .expect("present")
            .value
            .general_names
            .iter()
            .map(|name| match name {
                GeneralName::DNSName(dns) => (*dns).to_string(),
                GeneralName::IPAddress(ip) => match ip.len() {
                    4 => std::net::IpAddr::from(<[u8; 4]>::try_from(*ip).expect("v4")).to_string(),
                    _ => std::net::IpAddr::from(<[u8; 16]>::try_from(*ip).expect("v6")).to_string(),
                },
                other => format!("{other:?}"),
            })
            .collect();
        assert_eq!(names, ["gw.example.com", "10.0.0.7", "127.0.0.1", "::1"]);
        assert_eq!(
            leaf.validity().not_after,
            ca.validity().not_after,
            "cut to the CA's end"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(out.join("server-ml-dsa-key.pem"))
                .expect("meta")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
            let mode = std::fs::metadata(&out).expect("meta").permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
    }

    /// The names of an ML-DSA-65 server certificate keep their encoding byte for byte when they
    /// are built on `hivevm-pki`'s own subject and name types: the subject an O, an OU and a CN as
    /// `UTF8String`s, and the DNS name, the IP address and both loopback addresses in that order.
    /// Its CA's subject is held the same way.
    /// Verifies: OPS-operator-program-fleetctl, SEC-post-quantum-hybrid
    #[test]
    fn an_ml_dsa_server_certificate_keeps_the_encoding_of_its_names() {
        use x509_parser::extensions::ParsedExtension;
        let root = tempfile::tempdir().expect("tempdir");
        let o = options(root.path());
        init_with(&o, true).expect("init --ml-dsa");
        let out = root.path().join("gw");
        server_cert_ml_dsa(
            &root.path().join("offline"),
            &["gw.example.com".to_string(), "10.0.0.7".to_string()],
            &Organization {
                organization: Some("Acme".to_string()),
                organizational_unit: Some("Ops".to_string()),
            },
            SERVER_DAYS,
            &out,
        )
        .expect("server-cert --ml-dsa");
        let leaf_der = parsed(&out.join("server-ml-dsa.pem"));
        let (_, leaf) = X509Certificate::from_der(&leaf_der).expect("leaf");
        let ca_der = parsed(&root.path().join("offline/server-ca-ml-dsa.pem"));
        let (_, ca) = X509Certificate::from_der(&ca_der).expect("ca");
        let san = leaf
            .extensions()
            .iter()
            .find(|e| {
                matches!(
                    e.parsed_extension(),
                    ParsedExtension::SubjectAlternativeName(_)
                )
            })
            .expect("a SAN");
        assert_eq!(
            hex::encode(san.value),
            concat!(
                "302e820e67772e6578616d706c652e636f6d87040a00000787047f00000187100000000000000000",
                "0000000000000001",
            )
        );
        assert_eq!(
            hex::encode(leaf.subject().as_raw()),
            concat!(
                "304d310d300b060355040a0c0441636d65310c300a060355040b0c034f7073312e302c0603550403",
                "0c254f70414d5020466c656574204d4c2d44534120536572766572204365727469666963617465",
            )
        );
        assert_eq!(
            hex::encode(ca.subject().as_raw()),
            "30273125302306035504030c1c4f70414d5020466c656574204d4c2d44534120536572766572204341"
        );
    }

    /// The options of `add-ml-dsa` over a fleet `init` made under `root`.
    fn add_options(root: &Path) -> AddMlDsaOptions {
        AddMlDsaOptions {
            offline_dir: root.join("offline"),
            server_dir: root.join("server"),
            client_ca_file: None,
            names: vec!["fleet.example.com".to_string()],
            server_path: None,
            host_path: None,
            product: DEFAULT_PRODUCT.to_string(),
            organization: Organization::default(),
            ca_days: CA_DAYS,
            server_days: SERVER_DAYS,
        }
    }

    /// `add-ml-dsa` over an existing fleet writes the ML-DSA set, `server-cas.pem` and
    /// `client-cas.pem` with the existing CAs first, and both fragments; it changes no existing
    /// file, and `pki status` then lists both server CAs.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn add_ml_dsa_adds_the_set_to_an_existing_fleet() {
        let root = tempfile::tempdir().expect("tempdir");
        init(&options(root.path())).expect("init");
        let (server, offline) = (root.path().join("server"), root.path().join("offline"));
        let before: Vec<(String, Vec<u8>)> = [&server, &offline]
            .into_iter()
            .flat_map(|dir| files(dir).into_iter().map(move |name| dir.join(name)))
            .map(|path| {
                (
                    path.display().to_string(),
                    std::fs::read(&path).expect("read"),
                )
            })
            .collect();
        add_ml_dsa(&add_options(root.path())).expect("add-ml-dsa");
        for (path, bytes) in &before {
            assert_eq!(&std::fs::read(path).expect("read"), bytes, "{path} changed");
        }
        for name in [
            "client-ca-ml-dsa-key.pem",
            "client-ca-ml-dsa.pem",
            "client-cas.pem",
            "server-ml-dsa-key.pem",
            "server-ml-dsa.pem",
            "server-ml-dsa.toml.fragment",
        ] {
            assert!(server.join(name).exists(), "{name}");
        }
        for name in [
            "server-ca-ml-dsa-key.pem",
            "server-ca-ml-dsa.pem",
            "server-cas.pem",
            "supervisor-ml-dsa.toml.fragment",
        ] {
            assert!(offline.join(name).exists(), "{name}");
        }
        assert_eq!(
            all_certificates(&offline.join("server-cas.pem")),
            [
                parsed(&offline.join("server-ca.pem")),
                parsed(&offline.join("server-ca-ml-dsa.pem"))
            ]
        );
        assert_eq!(
            all_certificates(&server.join("client-cas.pem")),
            [
                parsed(&server.join("client-ca.pem")),
                parsed(&server.join("client-ca-ml-dsa.pem"))
            ]
        );
        let fragment: toml::Table = toml::from_str(
            &std::fs::read_to_string(offline.join("supervisor-ml-dsa.toml.fragment"))
                .expect("read"),
        )
        .expect("toml");
        assert!(fragment["tls"]["ca_file"]
            .as_str()
            .is_some_and(|file| file.ends_with("server-cas.pem")));
        let endings = status(&offline).expect("status");
        assert_eq!(endings.len(), 2, "both server CAs");
        assert_eq!(exit_code(&endings, OffsetDateTime::now_utc()), 0);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode =
                |path: &Path| std::fs::metadata(path).expect("meta").permissions().mode() & 0o777;
            for key in [
                server.join("server-ml-dsa-key.pem"),
                server.join("client-ca-ml-dsa-key.pem"),
                offline.join("server-ca-ml-dsa-key.pem"),
            ] {
                assert_eq!(mode(&key), 0o600, "{}", key.display());
            }
            // A `--server-dir` that does not exist yet is created `0700`, its parents too.
            let other = tempfile::tempdir().expect("tempdir");
            init(&options(other.path())).expect("init");
            let created = other.path().join("new");
            add_ml_dsa(&AddMlDsaOptions {
                server_dir: created.join("server"),
                client_ca_file: Some(other.path().join("server/client-ca.pem")),
                ..add_options(other.path())
            })
            .expect("add-ml-dsa into a new directory");
            for dir in [&created, &created.join("server")] {
                assert_eq!(mode(dir), 0o700, "{}", dir.display());
            }
        }
    }

    /// `pki status` over an offline directory whose `server-ca.pem` holds both server CAs prints
    /// the end of both.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn status_prints_the_end_of_both_server_cas_of_the_bundle() {
        let root = tempfile::tempdir().expect("tempdir");
        ml_dsa_fleet(root.path());
        let endings = status(&root.path().join("offline")).expect("status");
        let subjects: Vec<&str> = endings
            .iter()
            .map(|ending| ending.end.subject.as_str())
            .collect();
        assert_eq!(
            subjects,
            [
                "CN=OpAMP Fleet Server CA",
                "CN=OpAMP Fleet ML-DSA Server CA"
            ]
        );
        let now = OffsetDateTime::now_utc();
        assert!(endings
            .iter()
            .all(|ending| ending.line(now).contains(&ending.end.serial)));
    }

    /// `add-ml-dsa`, `token-init --ml-dsa` and `server-cert --ml-dsa` refuse a file they would
    /// write that exists, before anything is written, naming the file.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn the_ml_dsa_commands_overwrite_nothing() {
        let root = tempfile::tempdir().expect("tempdir");
        init(&options(root.path())).expect("init");
        let server = root.path().join("server");
        std::fs::write(server.join("client-cas.pem"), "kept").expect("write");
        let refused = add_ml_dsa(&add_options(root.path())).expect_err("exists");
        assert!(refused.contains("client-cas.pem exists"), "{refused}");
        assert!(!root.path().join("offline/server-ca-ml-dsa.pem").exists());
        assert!(!server.join("server-ml-dsa.pem").exists());
        assert_eq!(
            std::fs::read(server.join("client-cas.pem")).expect("read"),
            b"kept"
        );

        let fleet = tempfile::tempdir().expect("tempdir");
        ml_dsa_fleet(fleet.path());
        let out = fleet.path().join("next");
        std::fs::create_dir(&out).expect("out");
        std::fs::write(out.join("server-ml-dsa-key.pem"), "kept").expect("write");
        let refused = server_cert_ml_dsa(
            &fleet.path().join("offline"),
            &["gw.example.com".to_string()],
            &Organization::default(),
            90,
            &out,
        )
        .expect_err("exists");
        assert!(
            refused.contains("server-ml-dsa-key.pem exists"),
            "{refused}"
        );
        assert_eq!(files(&out), ["server-ml-dsa-key.pem"]);

        // token-init refuses before it opens the token, so no token is needed here.
        let token_out = fleet.path().join("token");
        std::fs::create_dir(&token_out).expect("out");
        std::fs::write(token_out.join("client-ca-ml-dsa-key.pem"), "kept").expect("write");
        let refused = token_init(&TokenInitOptions {
            token: crate::token::TokenOptions {
                pkcs11_module: fleet.path().join("no-module.so"),
                token_label: "none".to_string(),
                pin_file: fleet.path().join("no-pin"),
            },
            out: token_out.clone(),
            product: DEFAULT_PRODUCT.to_string(),
            organization: Organization::default(),
            ca_days: CA_DAYS,
            bootstrap_ca_days: BOOTSTRAP_CA_DAYS,
            ml_dsa: true,
        })
        .expect_err("exists");
        assert!(
            refused.contains("client-ca-ml-dsa-key.pem exists"),
            "{refused}"
        );
        assert_eq!(files(&token_out), ["client-ca-ml-dsa-key.pem"]);
    }

    /// With `--ml-dsa`, a product whose ML-DSA leaf would carry a common name past 64
    /// characters is refused before anything is made; 38 characters pass.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn a_product_too_long_for_the_ml_dsa_names_is_refused() {
        let root = tempfile::tempdir().expect("tempdir");
        let mut o = options(root.path());
        o.product = "x".repeat(39);
        let refused = init_with(&o, true).expect_err("too long");
        assert!(refused.contains("at most 38"), "{refused}");
        assert!(!root.path().join("server").exists(), "nothing was written");
        o.product = "x".repeat(38);
        init_with(&o, true).expect("38 characters");
        let server = read_ending(&root.path().join("server/server-ml-dsa.pem")).expect("read");
        assert_eq!(
            server.end.subject.len(),
            "CN=".len() + naming::MAX_COMMON_NAME,
            "{}",
            server.end.subject
        );
    }

    /// Where the build carries no ML-DSA-65, passed as absent, `token-init --ml-dsa`,
    /// `server-cert --ml-dsa` and `add-ml-dsa` parse and are refused naming the feature, before
    /// anything is written.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn without_ml_dsa_65_the_ml_dsa_commands_are_refused() {
        #[derive(clap::Parser)]
        struct Pki {
            #[command(subcommand)]
            command: Command,
        }
        use clap::Parser as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let d = dir.path().display();
        for (line, option) in [
            (
                format!(
                    "pki token-init --pkcs11-module {d}/m.so --token-label t --pin-file {d}/pin \
                     --out {d}/out --ml-dsa"
                ),
                "pki token-init --ml-dsa",
            ),
            (
                format!("pki server-cert --offline-dir {d}/o --name gw.example.com --out {d}/out --ml-dsa"),
                "pki server-cert --ml-dsa",
            ),
            (
                format!(
                    "pki add-ml-dsa --offline-dir {d}/o --server-dir {d}/s --name fleet.example.com"
                ),
                "pki add-ml-dsa",
            ),
        ] {
            let parsed = Pki::try_parse_from(line.split_whitespace())
                .unwrap_or_else(|e| panic!("{line}: {e}"));
            let error = run(parsed.command, false).expect_err(option);
            // Today's text, verbatim (SEC-post-quantum-hybrid §5).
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
}
