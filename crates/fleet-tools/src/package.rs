//! `opamp-fleetctl package` — fetching, building, hashing and signing OpAMP Fleet packages
//! (PKG-signed-packages-and-delivery, OPS-operator-program-fleetctl).
//!
//! Package signatures are **raw Ed25519** over a statement of what the artifact is — its Agent
//! type, its version and its SHA-256 (`fleet_core::package::statement`, PKG-signed-packages-and-delivery) — verified by
//! the Client with the `ring` provider. A signature therefore holds only for the type and version
//! it was made for. This tool produces exactly that format — a
//! `keygen`/`sign` counterpart to the Client's verify. `pack` is the same idea one step earlier:
//! it writes container formats [`fleet_util::archive`] can open, with the member named the way the
//! Supervisor will look for it, and its tests open what it wrote with that same module.
//!
//! It is part of the operator tool, which lives in its own crate for that reason (DEV-six-crates-tokio-axum-socket2,
//! OPS-operator-program-fleetctl): nothing the Server or Client runtime does depends on it, and a managed host never
//! runs it. `fetch` is [`crate::fetch`]; the rest is here.
//!
//! Typical use — build an artifact, upload it, sign its entry (PKG-signed-packages-and-delivery):
//!
//! ```text
//! opamp-fleetctl package keygen --out fleet-signing.pk8   # prints the public key (hex) to stdout
//! # put that hex in the Client's `[packages] verification_key` (and, optionally, the Server's)
//! sha=$(opamp-fleetctl package pack --out promtail-3.0.0.tar.gz ./promtail)
//! sig=$(opamp-fleetctl package sign --key fleet-signing.pk8 --agent-type promtail --version 3.0.0 \
//!       promtail-3.0.0.tar.gz)
//! curl -X PUT "https://<server>:4321/api/v1/packages/promtail/3.0.0/entries/linux/amd64" \
//!      --data-binary @promtail-3.0.0.tar.gz
//! curl -X PUT "https://<server>:4321/api/v1/packages/promtail/3.0.0/entries/linux/amd64/signature" \
//!      -H 'content-type: application/json' --data "{\"signature\": \"$sig\"}"
//! ```
//!
//! A fleet whose Clients require both signatures (PKG-signatures-hybrid-ml-dsa) signs with a
//! second, ML-DSA-65 key too — its private key the 32-byte FIPS 204 seed — and `sign` prints that
//! signature on a second line, the entry's `signature_ml_dsa`:
//!
//! ```text
//! opamp-fleetctl package keygen --ml-dsa --out fleet-signing-ml-dsa.seed  # prints the public key
//! # put that hex in the Client's `[packages] verification_key_ml_dsa`
//! opamp-fleetctl package sign --key fleet-signing.pk8 --ml-dsa-key fleet-signing-ml-dsa.seed \
//!       --agent-type promtail --version 3.0.0 promtail-3.0.0.tar.gz
//! ```
//!
//! Keeping every build below a version off the fleet — a signed floor (PKG-versions-high-water-mark-floor):
//!
//! ```text
//! sig=$(opamp-fleetctl package floor --key fleet-signing.pk8 --agent-type promtail --version 3.0.0)
//! curl -X PUT "https://<server>:4321/api/v1/package-floors/promtail" \
//!      -H 'content-type: application/json' --data "{\"version\": \"3.0.0\", \"signature\": \"$sig\"}"
//! ```
//!
//! With `--ml-dsa-key fleet-signing-ml-dsa.seed`, `floor` prints the ML-DSA-65 signature on a
//! second line, the floor's `signature_ml_dsa` (PKG-signatures-hybrid-ml-dsa §12).
//!
//! Script-friendly: the hex output (public key, signature, or SHA-256) goes to stdout alone;
//! status messages go to stderr.

use std::path::{Path, PathBuf};

use clap::{Subcommand, ValueEnum};
use ring::signature::{Ed25519KeyPair, KeyPair};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

/// The commands of `opamp-fleetctl package` (PKG-versions-high-water-mark-floor §22).
/// The ML-DSA options stay in every build, so a build without the `post-quantum` feature refuses
/// each by name rather than as an unknown argument (PKG-signatures-hybrid-ml-dsa §14).
#[derive(Subcommand)]
pub enum Command {
    /// Fetch a release of a known agent, verify it against upstream's checksum, and optionally
    /// upload it to a Server with its default configuration.
    Fetch(crate::fetch::Args),
    /// Generate an Ed25519 signing key, write the private key to a file, and print the public key
    /// (hex) — the value for the Client's `[packages] verification_key`. With --ml-dsa, an
    /// ML-DSA-65 key instead, its public key the value for `[packages] verification_key_ml_dsa`.
    Keygen {
        /// Where to write the private key: PKCS#8 for Ed25519, the 32-byte FIPS 204 seed for
        /// ML-DSA-65. Keep it secret; ideally off the Server host. A directory, such as the
        /// offline directory of `pki init`, receives the private key and the public key under
        /// the names of the fleet's files: package-signing-key.pk8 and .pub, or with --ml-dsa
        /// package-signing-key-ml-dsa.seed and .pub.
        #[arg(
            long,
            default_value = "package-signing-key.pk8",
            default_value_if("ml_dsa", "true", "package-signing-key-ml-dsa.seed")
        )]
        out: PathBuf,
        /// Make the second, ML-DSA-65 key of a fleet whose Clients require both signatures
        /// (PKG-signatures-hybrid-ml-dsa §4).
        #[arg(long)]
        ml_dsa: bool,
    },
    /// Sign an artifact and print the signature (hex) — the value of that Package entry's signature
    /// (PKG-signed-packages-and-delivery). Or, with --signing-info, sign every entry of a Package's signing file from the
    /// UI and write the signatures into it (PKG-signed-packages-and-delivery).
    Sign {
        /// The PKCS#8 private key from `keygen`.
        #[arg(long)]
        key: PathBuf,
        /// The Agent type the artifact is for — the Package's type on the Server. The signature
        /// holds for this type alone.
        #[arg(long, required_unless_present = "signing_info")]
        agent_type: Option<String>,
        /// The Package's version, a SemVer 2.0.0 version (`1.19.0`, not `1.19`). The signature
        /// holds for this version alone.
        #[arg(long, required_unless_present = "signing_info")]
        version: Option<String>,
        /// The package artifact to sign (the exact bytes uploaded to the Server).
        #[arg(required_unless_present = "signing_info")]
        artifact: Option<PathBuf>,
        /// A Package's signing file, as the UI's "Signing info" downloads it. Every entry is signed
        /// from the hash the file states — **compare those hashes with upstream's checksums or
        /// with `package sha256` over the files first**: the tool checks them against nothing.
        #[arg(long, value_name = "FILE", conflicts_with_all = ["agent_type", "version", "artifact"])]
        signing_info: Option<PathBuf>,
        /// Where to write the signed file. Default: over the --signing-info file.
        #[arg(long, value_name = "FILE", conflicts_with_all = ["agent_type", "version", "artifact"])]
        out: Option<PathBuf>,
        /// The ML-DSA-65 seed file from `keygen --ml-dsa`: sign the artifact with it too, and print
        /// that signature on a second line — the entry's `signature_ml_dsa`
        /// (PKG-signatures-hybrid-ml-dsa §4). With --signing-info, sign every entry with both
        /// keys and write the file as `opamp-fleet-signing-v2` (PKG-signatures-hybrid-ml-dsa §13).
        #[arg(long, value_name = "FILE")]
        ml_dsa_key: Option<PathBuf>,
    },
    /// Sign a floor and print the signature (hex): below `--version`, no Client takes a package of
    /// `--agent-type` any more, its own update included (PKG-versions-high-water-mark-floor). Store it on the Server with
    /// `PUT /api/v1/package-floors/{agent_type}`.
    Floor {
        /// The PKCS#8 private key from `keygen`.
        #[arg(long)]
        key: PathBuf,
        /// The Agent type the floor holds for. The signature holds for this type alone.
        #[arg(long)]
        agent_type: String,
        /// The lowest version still taken, a SemVer 2.0.0 version. The signature holds for this
        /// version alone.
        #[arg(long)]
        version: String,
        /// The ML-DSA-65 seed file from `keygen --ml-dsa`: sign the floor with it too, and print
        /// that signature on a second line — the floor's `signature_ml_dsa`
        /// (PKG-signatures-hybrid-ml-dsa §13).
        #[arg(long, value_name = "FILE")]
        ml_dsa_key: Option<PathBuf>,
    },
    /// Print the public key (hex) of an existing private key.
    PublicKey {
        /// The PKCS#8 private key from `keygen`.
        #[arg(long)]
        key: PathBuf,
    },
    /// Pack a single-file program into a package artifact and print its SHA-256 (hex).
    ///
    /// The archive holds exactly one member, named so the Supervisor finds it: a Client looks for
    /// the file name of the program its block configures (`binary`/`command`), wherever the
    /// archive keeps it. Pack `./build/promtail` for a Supervisor whose `command = "promtail"` and
    /// the names already agree; `--program-name` is for when they do not.
    ///
    /// Two of the three containers the Client can open are produced. There is deliberately no
    /// `zip`: the Client reads one (PKG-signed-packages-and-delivery §62) so that a build published as a zip travels as
    /// published, which is the opposite of a reason to *write* one here — a zip carries no Unix
    /// modes, and packing an artifact into it would be choosing the one container that cannot say
    /// the program is executable.
    Pack {
        /// The program to pack — one file, since exactly one member is ever installed.
        program: PathBuf,
        /// Where to write the artifact.
        #[arg(long)]
        out: PathBuf,
        /// The container to write. `tar.gz` is what upstream releases ship and needs no key;
        /// `7z` exists for `--archive-key`, which keeps the artifact unreadable wherever it is
        /// stored — including on the Server, which never learns the key.
        #[arg(long, value_enum, default_value_t = Format::TarGz)]
        format: Format,
        /// The member name inside the archive. Defaults to the program's own file name, which is
        /// what a Supervisor configured with a bare file name looks for.
        #[arg(long)]
        program_name: Option<String>,
        /// Encrypt the archive with this key (`7z` only) — the Client's `[packages] archive_key`.
        #[arg(long)]
        archive_key: Option<String>,
    },
    /// Print an artifact's SHA-256 (hex) — the `content_hash` the Server shows for its entry, and
    /// what to compare with upstream's checksums before signing.
    Sha256 {
        /// The artifact to hash, exactly as the Agents will fetch it.
        artifact: PathBuf,
    },
}

/// The package container formats a Client can open (PKG-signed-packages-and-delivery).
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    /// A gzip-compressed tar — what `opentelemetry-collector-releases` and most projects publish.
    #[value(name = "tar.gz")]
    TarGz,
    /// A 7z container, optionally AES-256 encrypted with `--archive-key`.
    #[value(name = "7z")]
    SevenZ,
}

/// The Client's own unpacker, used by `pack` and by this binary's tests rather than restated in
/// them. What `pack` has to get right is not "is this a valid archive" but "does *this* code open it
/// and find the member" — a container the Client cannot open would be discovered on a host, at
/// rollout time, as a failed install on every matched Agent. So `pack` reads back each `.7z` it
/// writes before it prints the SHA-256, and the tests open every container it writes.
use fleet_util::archive;

#[cfg(not(feature = "post-quantum"))]
impl Command {
    /// The ML-DSA option this command was given, which a build without the `post-quantum`
    /// feature refuses (PKG-signatures-hybrid-ml-dsa §14).
    fn ml_dsa_option(&self) -> Option<&'static str> {
        match self {
            Command::Keygen { ml_dsa: true, .. } => Some("keygen --ml-dsa"),
            Command::Sign {
                ml_dsa_key: Some(_),
                ..
            } => Some("sign --ml-dsa-key"),
            Command::Floor {
                ml_dsa_key: Some(_),
                ..
            } => Some("floor --ml-dsa-key"),
            _ => None,
        }
    }
}

/// What a build without the `post-quantum` feature answers an ML-DSA option: it carries no
/// ML-DSA-65 code (PKG-signatures-hybrid-ml-dsa §14).
#[cfg(not(feature = "post-quantum"))]
pub(crate) fn without_post_quantum(option: &str) -> String {
    format!(
        "{option}: this opamp-fleetctl is built without the post-quantum feature and makes no \
         ML-DSA-65 key or signature — use a release build, or build with --features post-quantum"
    )
}

/// The ML-DSA-65 signing key of `keygen --ml-dsa` (PKG-signatures-hybrid-ml-dsa §4).
#[cfg(feature = "post-quantum")]
pub(crate) type MlDsaKey = ml_dsa::SigningKey<ml_dsa::MlDsa65>;

/// A build without the `post-quantum` feature holds no ML-DSA-65 key: no value of this type
/// exists (PKG-signatures-hybrid-ml-dsa §14).
#[cfg(not(feature = "post-quantum"))]
pub(crate) enum MlDsaKey {}

/// Runs one `package` command.
///
/// # Errors
/// Returns the message to print when the command fails.
pub fn run(command: Command) -> Result<(), String> {
    // Refused before any file is read or written (PKG-signatures-hybrid-ml-dsa §14).
    #[cfg(not(feature = "post-quantum"))]
    if let Some(option) = command.ml_dsa_option() {
        return Err(without_post_quantum(option));
    }
    match command {
        // One thread: fetching is a sequence of downloads with a question between them, and the
        // prompts block by nature — there is nothing for a multi-threaded runtime to overlap.
        Command::Fetch(args) => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("cannot start the runtime: {e}"))?
            .block_on(crate::fetch::run(args)),
        Command::Keygen { out, ml_dsa } if out.is_dir() => {
            println!("{}", keygen_into(&out, ml_dsa)?);
            Ok(())
        }
        Command::Keygen { out, ml_dsa: true } => {
            println!("{}", keygen_ml_dsa(&out)?);
            Ok(())
        }
        Command::Keygen { out, .. } => {
            let (pkcs8, public_key) = signing_key()?;
            crate::pki::write_key(&out, &pkcs8)?;
            eprintln!(
                "wrote the private key to {} (keep it secret)",
                out.display()
            );
            eprintln!("public key (hex) — set this as the Client's [packages] verification_key:");
            println!("{public_key}");
            Ok(())
        }
        Command::Sign {
            key,
            signing_info: Some(path),
            out,
            ml_dsa_key,
            ..
        } => {
            // Checked whole before a key is even loaded: a file with one bad entry signs nothing.
            if let Some(ml_dsa_key) = ml_dsa_key {
                // Both keys make the file v2 (PKG-signatures-hybrid-ml-dsa §13).
                let mut file = crate::signing::read_for_both_keys(&path)?;
                let keypair = load_key(&key)?;
                file.sign_with_both(&keypair, &load_ml_dsa_key(&ml_dsa_key)?)?;
                let out = out.unwrap_or(path);
                file.write(&out)?;
                eprintln!(
                    "wrote both signatures to {} as {} — import it on the Packages tab. These \
                     hashes were signed as the file states them; they are only as right as your \
                     comparison with upstream's checksums or the files.",
                    out.display(),
                    crate::signing::FORMAT_V2
                );
                return Ok(());
            }
            let mut file = crate::signing::read(&path)?;
            let keypair = load_key(&key)?;
            file.sign(&keypair);
            let out = out.unwrap_or(path);
            file.write(&out)?;
            eprintln!(
                "wrote the signatures to {} — import it on the Packages tab. These hashes were \
                 signed as the file states them; they are only as right as your comparison with \
                 upstream's checksums or the files.",
                out.display()
            );
            Ok(())
        }
        Command::Sign {
            key,
            agent_type,
            version,
            artifact,
            ml_dsa_key,
            ..
        } => {
            // clap makes the three required whenever --signing-info is absent.
            let (Some(agent_type), Some(version), Some(artifact)) = (agent_type, version, artifact)
            else {
                return Err("sign needs --agent-type, --version and the artifact".to_string());
            };
            let (signature, ml_dsa) = artifact_signatures(
                &key,
                ml_dsa_key.as_deref(),
                &agent_type,
                &version,
                &artifact,
            )?;
            println!("{signature}");
            if let Some(ml_dsa) = ml_dsa {
                println!("{ml_dsa}");
            }
            Ok(())
        }
        Command::Floor {
            key,
            agent_type,
            version,
            ml_dsa_key,
        } => {
            let (signature, ml_dsa) =
                floor_signatures(&key, ml_dsa_key.as_deref(), &agent_type, &version)?;
            println!("{signature}");
            if let Some(ml_dsa) = ml_dsa {
                println!("{ml_dsa}");
            }
            Ok(())
        }
        Command::PublicKey { key } => {
            let keypair = load_key(&key)?;
            println!("{}", hex::encode(keypair.public_key().as_ref()));
            Ok(())
        }
        Command::Pack {
            program,
            out,
            format,
            program_name,
            archive_key,
        } => {
            // Moved into a buffer wiped when it is dropped; what `clap` keeps of the command line
            // is its own (SEC-secrets-wiped-client-copies-locked).
            let archive_key = archive_key.map(Zeroizing::new);
            if !program.is_file() {
                return Err(format!(
                    "{} is not a file — a package delivers exactly one program, and an agent that \
                     is more than one file cannot be delivered as one",
                    program.display()
                ));
            }
            let member = match program_name {
                Some(name) => name,
                None => program
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .ok_or_else(|| format!("{} has no file name", program.display()))?,
            };
            match format {
                Format::TarGz => {
                    if archive_key.is_some() {
                        return Err("--archive-key encrypts a 7z; a .tar.gz has no encryption \
                                    (use --format 7z)"
                            .to_string());
                    }
                    pack_tar_gz(&program, &member, &out)?;
                }
                Format::SevenZ => {
                    let archive_key = archive_key.as_deref().map(String::as_str);
                    pack_7z(&program, &member, &out, archive_key)?;
                    read_back_7z(&program, &member, &out, archive_key)?;
                }
            }
            eprintln!(
                "wrote {} holding {member:?} — a Supervisor whose program is named {member:?} \
                 installs it",
                out.display()
            );
            if archive_key.is_some() {
                eprintln!(
                    "encrypted: set the same value as [packages] archive_key on every Client that \
                     receives this package"
                );
            }
            eprintln!("sha256 (hex):");
            println!("{}", hex::encode(sha256_file(&out)?));
            Ok(())
        }
        Command::Sha256 { artifact } => {
            println!("{}", hex::encode(sha256_file(&artifact)?));
            Ok(())
        }
    }
}

/// Writes a `.tar.gz` holding `program` under the single entry `member`.
///
/// Every field that would otherwise carry the packing host's state — modification time, owner,
/// group — is zeroed, so packing the same program twice produces the same bytes and therefore the
/// same SHA-256. In a system where a hash decides whether anything is distributed at all, an
/// artifact that differs only by when it was built is a rollout nobody asked for.
fn pack_tar_gz(program: &Path, member: &str, out: &Path) -> Result<(), String> {
    let mut source = std::fs::File::open(program)
        .map_err(|e| format!("cannot read {}: {e}", program.display()))?;
    let size = source
        .metadata()
        .map_err(|e| format!("cannot stat {}: {e}", program.display()))?
        .len();
    let file =
        std::fs::File::create(out).map_err(|e| format!("cannot write {}: {e}", out.display()))?;
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
        file,
        flate2::Compression::default(),
    ));

    let mut header = tar::Header::new_gnu();
    header.set_size(size);
    // The Client sets the mode itself when it installs (0o755), but an artifact is also something
    // an operator unpacks by hand to check — so it carries an executable mode of its own.
    header.set_mode(0o755);
    header.set_mtime(0);
    header.set_uid(0);
    header.set_gid(0);
    header.set_entry_type(tar::EntryType::Regular);
    builder
        .append_data(&mut header, member, &mut source)
        .map_err(|e| format!("cannot write {}: {e}", out.display()))?;
    builder
        .into_inner()
        .map_err(|e| format!("cannot finish {}: {e}", out.display()))?
        .finish()
        .map_err(|e| format!("cannot finish {}: {e}", out.display()))?;
    Ok(())
}

/// Writes a `.7z` holding `program` under the single entry `member`, AES-256 encrypted when a key
/// is given.
///
/// Unlike the `.tar.gz` above this is **not** reproducible: encryption draws a fresh salt every
/// time, so two runs over the same program yield different bytes. Take the SHA-256 from the
/// artifact actually uploaded — which is what this command prints.
fn pack_7z(
    program: &Path,
    member: &str,
    out: &Path,
    archive_key: Option<&str>,
) -> Result<(), String> {
    let source = std::fs::File::open(program)
        .map_err(|e| format!("cannot read {}: {e}", program.display()))?;
    let mut writer = sevenz_rust2::ArchiveWriter::create(out)
        .map_err(|e| format!("cannot write {}: {e}", out.display()))?;
    if let Some(key) = archive_key {
        // AES first, then the compressor — the order the crate's own encryption tests use.
        writer.set_content_methods(vec![
            sevenz_rust2::encoder_options::AesEncoderOptions::new(sevenz_rust2::Password::from(
                key,
            ))
            .into(),
            sevenz_rust2::encoder_options::Lzma2Options::default().into(),
        ]);
    }
    // `mut` is used only by the Unix block below; on Windows there is nothing to set.
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut entry = sevenz_rust2::ArchiveEntry::new_file(member);
    // The member is a program, so it is marked executable — `7z x` on Linux or macOS then yields
    // something that runs, without a `chmod +x` nobody documented. The tar path has always done
    // this; a `.7z` says it through 7-Zip's Unix-attribute convention instead of a tar mode field.
    //
    // Only off Windows, which is 7-Zip's own rule: bit 15 means `FILE_ATTRIBUTE_INTEGRITY_STREAM`
    // there, and the Windows build neither writes nor expects the Unix extension. It costs the
    // release nothing — each artifact is packed on a runner of its own platform (OPS-releases-glibc-floor-installers), so the
    // Linux and macOS ones carry the mode and `client.exe`, which has no use for it, does not.
    #[cfg(unix)]
    {
        entry.has_windows_attributes = true;
        entry.windows_attributes = archive::unix_mode_attributes(0o755);
    }
    writer
        .push_archive_entry(entry, Some(source))
        .map_err(|e| format!("cannot pack {}: {e}", program.display()))?;
    writer
        .finish()
        .map_err(|e| format!("cannot finish {}: {e}", out.display()))?;
    Ok(())
}

/// Opens the `.7z` just written at `out` as a Client does — through `fleet_util::archive`, with the
/// same key — and checks that it yields the program. No SHA-256 is printed for an artifact that
/// fails, and one that is at fault itself is deleted, so no Client is offered one it cannot
/// install.
///
/// The member is unpacked next to the artifact, under its name with `.read-back` added. That file
/// is created new, owner-only on Unix, so it follows no link and replaces nothing, and it is
/// removed whatever the outcome. It holds the program unencrypted, so a failed removal is reported.
fn read_back_7z(
    program: &Path,
    member: &str,
    out: &Path,
    archive_key: Option<&str>,
) -> Result<(), String> {
    #[cfg(test)]
    tests::AFTER_WRITE.with(|hook| {
        if let Some(hook) = hook.get() {
            hook(out);
        }
    });
    let mut unpacked = out.as_os_str().to_owned();
    unpacked.push(".read-back");
    let unpacked = PathBuf::from(unpacked);

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    // The artifact is not at fault here, so it stays; nothing was printed for it either.
    let file = options.open(&unpacked).map_err(|e| {
        format!(
            "{} failed its read-back: cannot create {} ({e}); the artifact is kept, unchecked — \
             remove {} and pack again",
            out.display(),
            unpacked.display(),
            unpacked.display()
        )
    })?;
    let outcome = yields_program(program, member, out, file, &unpacked, archive_key);
    let leftover = std::fs::remove_file(&unpacked).err().map(|e| {
        format!(
            "cannot remove {} ({e}), which holds the program unencrypted; remove it",
            unpacked.display()
        )
    });
    let (reason, artifact) = match outcome {
        Ok(()) => {
            if let Some(leftover) = leftover {
                eprintln!("warning: {leftover}");
            }
            return Ok(());
        }
        Err(ReadBack::Artifact(reason)) => {
            let artifact = match std::fs::remove_file(out) {
                Ok(()) => "deleted the artifact".to_string(),
                Err(e) => format!("cannot delete the artifact ({e}); do not publish it"),
            };
            (reason, artifact)
        }
        Err(ReadBack::Local(reason)) => (reason, "the artifact is kept, unchecked".to_string()),
    };
    let mut message = format!(
        "{} failed its read-back: {reason}; {artifact}",
        out.display()
    );
    if let Some(leftover) = leftover {
        message.push_str("; ");
        message.push_str(&leftover);
    }
    Err(message)
}

/// Why a read-back failed: the artifact itself, which is then deleted, or this host, which leaves
/// the artifact as it is.
enum ReadBack {
    Artifact(String),
    Local(String),
}

/// Unpacks `member` from the artifact at `out` into `file`, which is open at `unpacked`, and
/// compares it with `program`.
fn yields_program(
    program: &Path,
    member: &str,
    out: &Path,
    mut file: std::fs::File,
    unpacked: &Path,
    archive_key: Option<&str>,
) -> Result<(), ReadBack> {
    archive::extract(out, member, &mut file, archive_key).map_err(ReadBack::Artifact)?;
    drop(file);
    let yielded = sha256_file(unpacked).map_err(ReadBack::Local)?;
    if yielded != sha256_file(program).map_err(ReadBack::Local)? {
        return Err(ReadBack::Artifact(format!(
            "{member:?} in it is not {}",
            program.display()
        )));
    }
    Ok(())
}

/// Streams a file through SHA-256 — an artifact is a program, too big to read into memory whole.
pub(crate) fn sha256_file(path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read as _;

    let mut file =
        std::fs::File::open(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
        };
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().to_vec())
}

/// A new package signing key (PKG-signed-packages-and-delivery): the private key as PKCS#8 DER, and its public half in
/// hex, the form `[packages] verification_key` takes. `keygen` and `pki init` make it alike. The
/// private key is wiped when it is dropped; the `ring` document it is copied from is not
/// (SEC-secrets-wiped-client-copies-locked).
///
/// # Errors
/// Returns the message to print when no key can be made.
pub(crate) fn signing_key() -> Result<(Zeroizing<Vec<u8>>, String), String> {
    let rng = ring::rand::SystemRandom::new();
    let pkcs8 =
        Ed25519KeyPair::generate_pkcs8(&rng).map_err(|_| "cannot generate a key".to_string())?;
    let keypair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref())
        .map_err(|_| "the generated key is unusable".to_string())?;
    Ok((
        Zeroizing::new(pkcs8.as_ref().to_vec()),
        hex::encode(keypair.public_key().as_ref()),
    ))
}

/// The signatures, hex, of `artifact` as `agent_type` at `version`: the Ed25519 one with the
/// PKCS#8 key `key`, and with the seed file `ml_dsa_key` the ML-DSA-65 one over the same statement
/// (PKG-signed-packages-and-delivery §52, PKG-signatures-hybrid-ml-dsa §2). A version that is not
/// SemVer is refused before either key is read (PKG-versions-high-water-mark-floor §4).
fn artifact_signatures(
    key: &Path,
    ml_dsa_key: Option<&Path>,
    agent_type: &str,
    version: &str,
    artifact: &Path,
) -> Result<(String, Option<String>), String> {
    require_semver(version)?;
    let keypair = load_key(key)?;
    let ml_dsa = ml_dsa_key.map(load_ml_dsa_key).transpose()?;
    let bytes =
        std::fs::read(artifact).map_err(|e| format!("cannot read {}: {e}", artifact.display()))?;
    let statement = fleet_core::package::statement(agent_type, version, &Sha256::digest(&bytes));
    let ml_dsa = ml_dsa
        .map(|key| ml_dsa_sign(&key, &statement))
        .transpose()?;
    Ok((hex::encode(keypair.sign(&statement).as_ref()), ml_dsa))
}

/// `keygen --ml-dsa`: writes a new ML-DSA-65 package signing key to `out` and answers its public
/// key in hex, the form `[packages] verification_key_ml_dsa` takes and what the command prints
/// (PKG-signatures-hybrid-ml-dsa §4). The private key is its 32-byte FIPS 204 seed, held in a
/// buffer wiped on drop (SEC-secrets-wiped-client-copies-locked).
///
/// # Errors
/// Returns the message to print when no randomness is had or the file cannot be written.
fn keygen_ml_dsa(out: &Path) -> Result<String, String> {
    let (seed, public_key) = ml_dsa_signing_key()?;
    crate::pki::write_key(out, &seed)?;
    eprintln!(
        "wrote the ML-DSA-65 private key (its seed) to {} (keep it secret)",
        out.display()
    );
    eprintln!("public key (hex) — set this as the Client's [packages] verification_key_ml_dsa:");
    Ok(public_key)
}

/// A new ML-DSA-65 key: its 32-byte FIPS 204 seed, in a buffer wiped on drop, and its public key
/// in hex (PKG-signatures-hybrid-ml-dsa §4). `keygen --ml-dsa` and `pki init --ml-dsa` both make
/// it here.
///
/// # Errors
/// Returns the message to print when no randomness is had.
#[cfg(feature = "post-quantum")]
pub(crate) fn ml_dsa_signing_key() -> Result<(Zeroizing<Vec<u8>>, String), String> {
    use ring::rand::SecureRandom as _;
    let mut seed = Zeroizing::new(vec![0u8; 32]);
    ring::rand::SystemRandom::new()
        .fill(seed.as_mut_slice())
        .map_err(|_| "cannot generate a key".to_string())?;
    let public_key = hex::encode(
        ml_dsa_key_of(&seed)?
            .expanded_key()
            .verifying_key()
            .encode(),
    );
    Ok((seed, public_key))
}

/// `keygen --out <dir>`: the private key and the public key, under the names of the fleet's files
/// (`package-signing-key.pk8` and `.pub`, or with `ml_dsa` `package-signing-key-ml-dsa.seed` and
/// `.pub`), so the public key reaches a file without a shell redirect. Neither is written over a
/// file. Returns the public key, which is printed as well.
///
/// # Errors
/// Returns the message to print when a file exists or cannot be written.
fn keygen_into(dir: &Path, ml_dsa: bool) -> Result<String, String> {
    let (private, public) = if ml_dsa {
        (
            "package-signing-key-ml-dsa.seed",
            "package-signing-key-ml-dsa.pub",
        )
    } else {
        ("package-signing-key.pk8", "package-signing-key.pub")
    };
    let public_path = dir.join(public);
    if public_path.exists() {
        return Err(format!(
            "{} exists; nothing was written",
            public_path.display()
        ));
    }
    let public_key = if ml_dsa {
        keygen_ml_dsa(&dir.join(private))?
    } else {
        let (pkcs8, public_key) = signing_key()?;
        crate::pki::write_key(&dir.join(private), &pkcs8)?;
        eprintln!(
            "wrote the private key to {} (keep it secret)",
            dir.join(private).display()
        );
        public_key
    };
    crate::pki::write_public(&public_path, &format!("{public_key}\n"))?;
    eprintln!("wrote the public key to {}", public_path.display());
    Ok(public_key)
}

/// The ML-DSA-65 key a 32-byte seed derives. The seed is copied once, into a buffer wiped on
/// drop; the key wipes itself when it is dropped (SEC-secrets-wiped-client-copies-locked).
#[cfg(feature = "post-quantum")]
pub(crate) fn ml_dsa_key_of(seed: &[u8]) -> Result<MlDsaKey, String> {
    let mut held = Zeroizing::new(ml_dsa::Seed::default());
    if seed.len() != held.len() {
        return Err(format!(
            "a seed is {} bytes, not {}",
            held.len(),
            seed.len()
        ));
    }
    held.copy_from_slice(seed);
    Ok(ml_dsa::SigningKey::from_seed(&held))
}

/// The ML-DSA-65 key a seed file from `keygen --ml-dsa` holds.
#[cfg(feature = "post-quantum")]
fn load_ml_dsa_key(path: &Path) -> Result<MlDsaKey, String> {
    let bytes = std::fs::read(path)
        .map(Zeroizing::new)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    ml_dsa_key_of(&bytes).map_err(|_| {
        format!(
            "{} is not an ML-DSA-65 key from `opamp-fleetctl package keygen --ml-dsa`: it \
             holds {} bytes, not the 32 of a seed",
            path.display(),
            bytes.len()
        )
    })
}

/// The ML-DSA-65 signature, hex, over `statement`: the pure variant with an empty context, and
/// hedged, so signing twice gives two valid signatures (PKG-signatures-hybrid-ml-dsa §1).
#[cfg(feature = "post-quantum")]
pub(crate) fn ml_dsa_sign(key: &MlDsaKey, statement: &[u8]) -> Result<String, String> {
    key.expanded_key()
        .sign_randomized(statement, b"", &mut ml_dsa::common::getrandom::SysRng)
        .map(|signature| hex::encode(signature.encode()))
        .map_err(|_| "cannot make the ML-DSA-65 signature".to_string())
}

/// Without the `post-quantum` feature no ML-DSA-65 key is made, read or used; the options that
/// would reach these are refused first (PKG-signatures-hybrid-ml-dsa §14).
#[cfg(not(feature = "post-quantum"))]
pub(crate) fn ml_dsa_signing_key() -> Result<(Zeroizing<Vec<u8>>, String), String> {
    Err(without_post_quantum("an ML-DSA-65 key"))
}

#[cfg(not(feature = "post-quantum"))]
fn load_ml_dsa_key(path: &Path) -> Result<MlDsaKey, String> {
    Err(without_post_quantum(&path.display().to_string()))
}

#[cfg(not(feature = "post-quantum"))]
pub(crate) fn ml_dsa_sign(key: &MlDsaKey, _: &[u8]) -> Result<String, String> {
    match *key {}
}

/// Refuses a Package version that is not SemVer (PKG-versions-high-water-mark-floor §2 and §4), naming it — the
/// predicate the Server and the Client ask too, so what is signed here is what they take.
///
/// # Errors
/// Returns the message to print when `version` is not SemVer.
pub(crate) fn require_semver(version: &str) -> Result<(), String> {
    if fleet_core::version::is_semver(version) {
        Ok(())
    } else {
        Err(format!(
            "the version {version:?} is not SemVer — a Package version is a SemVer 2.0.0 \
             version (for example 1.19.0 for upstream's 1.19), and a Client refuses any other; \
             nothing was signed"
        ))
    }
}

/// The signature, hex, over the floor statement of `agent_type` at `version`
/// (`fleet_core::package::floor_statement`, PKG-versions-high-water-mark-floor §14). A version that is not SemVer is
/// refused before the key is read, as `sign` refuses it (PKG-versions-high-water-mark-floor §4).
#[cfg(test)]
fn floor_signature(key: &Path, agent_type: &str, version: &str) -> Result<String, String> {
    floor_signatures(key, None, agent_type, version).map(|(signature, _)| signature)
}

/// The signatures, hex, over the floor statement of `agent_type` at `version`: the Ed25519 one
/// with the PKCS#8 key `key`, and with the seed file `ml_dsa_key` the ML-DSA-65 one over the same
/// statement (PKG-versions-high-water-mark-floor §14, PKG-signatures-hybrid-ml-dsa §2). A version
/// that is not SemVer is refused before either key is read, as `sign` refuses it
/// (PKG-versions-high-water-mark-floor §4).
fn floor_signatures(
    key: &Path,
    ml_dsa_key: Option<&Path>,
    agent_type: &str,
    version: &str,
) -> Result<(String, Option<String>), String> {
    if !fleet_core::version::is_semver(version) {
        return Err(format!(
            "the version {version:?} is not SemVer — a floor is a SemVer 2.0.0 version (for \
             example 1.19.0 for upstream's 1.19), and a Client refuses any other; nothing was \
             signed"
        ));
    }
    let keypair = load_key(key)?;
    let ml_dsa = ml_dsa_key.map(load_ml_dsa_key).transpose()?;
    let statement = fleet_core::package::floor_statement(agent_type, version);
    let ml_dsa = ml_dsa
        .map(|key| ml_dsa_sign(&key, &statement))
        .transpose()?;
    Ok((hex::encode(keypair.sign(&statement).as_ref()), ml_dsa))
}

fn load_key(path: &Path) -> Result<Ed25519KeyPair, String> {
    // Wiped once `ring` holds the key (SEC-secrets-wiped-client-copies-locked).
    let pkcs8 = std::fs::read(path)
        .map(Zeroizing::new)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    Ed25519KeyPair::from_pkcs8(&pkcs8)
        .map_err(|_| format!("{} is not a valid PKCS#8 Ed25519 key", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    use super::archive;

    thread_local! {
        /// Runs on the `.7z` `pack` has just written, before `pack` reads it back — the seam
        /// through which a test hands the read-back an artifact that must not pass. Each test runs
        /// on a thread of its own, so a hook one test sets reaches no other.
        pub(super) static AFTER_WRITE: std::cell::Cell<Option<fn(&Path)>> =
            const { std::cell::Cell::new(None) };
    }

    /// Replaces the artifact at `out` with a `.7z` that holds `content` as `promtail`, encrypted
    /// with `key`.
    fn repack(out: &Path, content: &[u8], key: &str) {
        let program = out.with_file_name("repacked-promtail");
        std::fs::write(&program, content).expect("write the program");
        pack_7z(&program, "promtail", out, Some(key)).expect("repack");
        std::fs::remove_file(&program).expect("remove the program");
    }

    /// The names in `dir`, sorted.
    fn names_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .expect("read the directory")
            .map(|e| {
                e.expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        names
    }

    fn pack(
        program: &Path,
        out: &Path,
        format: Format,
        program_name: Option<&str>,
        archive_key: Option<&str>,
    ) -> Result<(), String> {
        run(Command::Pack {
            program: program.to_path_buf(),
            out: out.to_path_buf(),
            format,
            program_name: program_name.map(str::to_string),
            archive_key: archive_key.map(str::to_string),
        })
    }

    /// The program bytes, written where a `--touch`-style agent binary would be.
    fn program(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, b"#!/bin/sh\necho a-foreign-agent\n").expect("write the program");
        path
    }

    fn unpacked(archive: &Path, member: &str, key: Option<&str>) -> Vec<u8> {
        let dir = archive.parent().expect("a parent");
        let out_path = dir.join(format!("unpacked-{member}"));
        let mut out = std::fs::File::create(&out_path).expect("create");
        assert!(
            matches!(
                archive::detect(archive).expect("detect"),
                archive::Kind::TarGz | archive::Kind::SevenZ
            ),
            "the packer wrote something it never produces (a bare program or a zip)"
        );
        archive::extract(archive, member, &mut out, key).expect("extract");
        drop(out);
        std::fs::read(&out_path).expect("read the unpacked member")
    }

    /// `sign --version 1.19` and a signing file at `1.19` each fail naming the version, before
    /// the key is read: the key named here does not exist, so reading it would fail with another
    /// message (PKG-versions-high-water-mark-floor §4).
    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn sign_refuses_a_version_that_is_not_semver_before_reading_the_key() {
        let dir = tempfile::tempdir().expect("tempdir");
        let key = dir.path().join("no-such.key");
        let artifact = dir.path().join("artifact");
        std::fs::write(&artifact, b"bytes").expect("write");

        let flags = run(Command::Sign {
            key: key.clone(),
            signing_info: None,
            out: None,
            agent_type: Some("otelcol".to_string()),
            version: Some("1.19".to_string()),
            artifact: Some(artifact),
            ml_dsa_key: None,
        })
        .expect_err("1.19 is not SemVer");
        assert!(
            flags.contains("\"1.19\"") && flags.contains("SemVer"),
            "{flags}"
        );

        let file = dir.path().join("signing.json");
        std::fs::write(
            &file,
            serde_json::json!({
                "format": crate::signing::FORMAT,
                "agent_type": "otelcol",
                "version": "1.19",
                "entries": [{
                    "os": "linux",
                    "arch": "amd64",
                    "sha256": "127f9a4866448977b174bc2718e4d53646c7ff571782756837ae9bf1412cfb9e"
                }]
            })
            .to_string(),
        )
        .expect("write");
        let from_file = run(Command::Sign {
            key,
            signing_info: Some(file),
            out: None,
            agent_type: None,
            version: None,
            artifact: None,
            ml_dsa_key: None,
        })
        .expect_err("1.19 is not SemVer");
        assert!(
            from_file.contains("\"1.19\"") && from_file.contains("SemVer"),
            "{from_file}"
        );
        assert!(!from_file.contains("no-such.key"), "{from_file}");
    }

    /// The round trip that matters: what `pack` writes, the Client opens, finding the member under
    /// the name its `[[supervisor]]` block configures.
    #[test]
    fn a_packed_tar_gz_is_opened_by_the_client_and_holds_the_program() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = program(dir.path(), "promtail");
        let artifact = dir.path().join("promtail-3.0.0.tar.gz");

        pack(&source, &artifact, Format::TarGz, None, None).expect("pack");

        assert_eq!(
            archive::detect(&artifact).expect("detect"),
            archive::Kind::TarGz,
            "the Client decides by leading bytes, so the container must be gzip"
        );
        assert_eq!(
            unpacked(&artifact, "promtail", None),
            std::fs::read(&source).expect("read the program")
        );
    }

    /// Encryption is the whole reason PKG-signed-packages-and-delivery admits `.7z`: the artifact stays unreadable
    /// wherever it is stored, and the key never reaches the Server.
    #[test]
    fn a_packed_7z_opens_with_the_archive_key_and_not_without_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = program(dir.path(), "promtail");
        let artifact = dir.path().join("promtail-3.0.0.7z");

        pack(&source, &artifact, Format::SevenZ, None, Some("s3cret")).expect("pack");

        assert_eq!(
            archive::detect(&artifact).expect("detect"),
            archive::Kind::SevenZ
        );
        assert_eq!(
            unpacked(&artifact, "promtail", Some("s3cret")),
            std::fs::read(&source).expect("read the program")
        );

        // The Client refuses the wrong key rather than installing something it could not read.
        let mut out = std::fs::File::create(dir.path().join("nope")).expect("create");
        let wrong = archive::extract(&artifact, "promtail", &mut out, Some("wrong"))
            .expect_err("the wrong key");
        assert!(wrong.contains("archive_key is wrong"), "{wrong}");
        let none =
            archive::extract(&artifact, "promtail", &mut out, None).expect_err("no key at all");
        assert!(none.contains("the archive is encrypted"), "{none}");
    }

    /// A `.7z` the Client cannot open with the key it was packed with is not handed out: `pack`
    /// fails naming it and deletes it, so no SHA-256 reaches a signing file
    /// (PKG-signed-packages-and-delivery).
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn pack_deletes_a_7z_that_does_not_open_with_its_key_and_fails_naming_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = program(dir.path(), "promtail");
        let artifact = dir.path().join("promtail-3.0.0.7z");
        AFTER_WRITE.with(|hook| {
            hook.set(Some(|out| {
                repack(out, b"#!/bin/sh\necho a-foreign-agent\n", "another key")
            }))
        });

        let err = pack(&source, &artifact, Format::SevenZ, None, Some("s3cret"))
            .expect_err("the artifact does not open with s3cret");

        assert!(err.contains(&artifact.display().to_string()), "{err}");
        assert!(err.contains("archive_key is wrong"), "{err}");
        assert!(err.contains("deleted the artifact"), "{err}");
        assert!(
            !artifact.exists(),
            "the artifact that does not open is gone"
        );
        assert_eq!(names_in(dir.path()), ["promtail"], "nothing else is left");
    }

    /// A `.7z` that opens with its key but yields another program than the one packed is not
    /// handed out either: the read-back compares what it unpacks with the program.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn pack_deletes_a_7z_that_opens_to_another_program() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = program(dir.path(), "promtail");
        let artifact = dir.path().join("promtail-3.0.0.7z");
        AFTER_WRITE.with(|hook| hook.set(Some(|out| repack(out, b"another program", "s3cret"))));

        let err = pack(&source, &artifact, Format::SevenZ, None, Some("s3cret"))
            .expect_err("the artifact holds another program");

        assert!(err.contains(&artifact.display().to_string()), "{err}");
        assert!(err.contains("is not"), "{err}");
        assert!(
            !artifact.exists(),
            "the artifact that holds another program is gone"
        );
        assert_eq!(names_in(dir.path()), ["promtail"], "nothing else is left");
    }

    /// The read-back creates its file new: a file at its path is neither replaced nor deleted, and
    /// the artifact, which is not at fault, is kept. The program itself may carry that name.
    #[test]
    fn a_file_where_the_read_back_goes_is_left_alone_and_the_artifact_kept() {
        let dir = tempfile::tempdir().expect("tempdir");
        let artifact = dir.path().join("promtail-3.0.0.7z");
        let source = program(dir.path(), "promtail-3.0.0.7z.read-back");
        let before = std::fs::read(&source).expect("read the program");

        let err = pack(
            &source,
            &artifact,
            Format::SevenZ,
            Some("promtail"),
            Some("s3cret"),
        )
        .expect_err("the read-back has nowhere to go");

        assert!(err.contains(&source.display().to_string()), "{err}");
        assert!(err.contains("the artifact is kept"), "{err}");
        assert!(artifact.exists(), "the artifact is not at fault");
        assert_eq!(std::fs::read(&source).expect("read the program"), before);
    }

    /// A link where the read-back goes is not followed: the file it names keeps its bytes.
    #[cfg(unix)]
    #[test]
    fn a_link_where_the_read_back_goes_is_not_followed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = program(dir.path(), "promtail");
        let artifact = dir.path().join("promtail-3.0.0.7z");
        let target = dir.path().join("elsewhere");
        std::fs::write(&target, b"not to be touched").expect("write");
        let link = dir.path().join("promtail-3.0.0.7z.read-back");
        std::os::unix::fs::symlink(&target, &link).expect("symlink");

        let err = pack(&source, &artifact, Format::SevenZ, None, Some("s3cret"))
            .expect_err("the read-back has nowhere to go");

        assert!(err.contains(&link.display().to_string()), "{err}");
        assert!(artifact.exists(), "the artifact is not at fault");
        assert_eq!(std::fs::read(&target).expect("read"), b"not to be touched");
        assert!(link.symlink_metadata().expect("the link").is_symlink());
    }

    /// The read-back unpacks beside the artifact and leaves nothing there but the artifact.
    #[test]
    fn a_packed_7z_leaves_nothing_but_the_artifact_beside_the_program() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = program(dir.path(), "promtail");
        let artifact = dir.path().join("promtail-3.0.0.7z");

        pack(&source, &artifact, Format::SevenZ, None, Some("s3cret")).expect("pack");

        assert_eq!(names_in(dir.path()), ["promtail", "promtail-3.0.0.7z"]);
    }

    /// An operator who unpacks a published artifact by hand must get a file that runs — the release
    /// ships `.tar.gz` (OPS-releases-glibc-floor-installers), and `.7z` stays the container an artifact may be encrypted in
    /// (PKG-signed-packages-and-delivery). Both therefore carry an executable mode of their own — the tar in its header,
    /// the 7z in 7-Zip's Unix-attribute convention — rather than relying on the Client, which sets
    /// the mode itself but only on the path where *it* installs the package.
    #[test]
    #[cfg(unix)]
    fn a_packed_program_is_executable_when_it_is_unpacked_by_hand() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = program(dir.path(), "client");

        let seven = dir.path().join("client.7z");
        pack(&source, &seven, Format::SevenZ, None, None).expect("pack");
        let reader = sevenz_rust2::ArchiveReader::open(&seven, Default::default()).expect("open");
        let entry = reader
            .archive()
            .files
            .iter()
            .find(|e| e.name() == "client")
            .expect("the member is there");
        assert!(
            entry.has_windows_attributes,
            "without the attribute there is no mode to restore"
        );
        // Bit 15 says the high half is a Unix mode; the high half says a regular file, rwxr-xr-x.
        assert_eq!(entry.windows_attributes() & 0x8000, 0x8000);
        assert_eq!(entry.windows_attributes() >> 16, 0o100_755);

        let tarball = dir.path().join("client.tar.gz");
        pack(&source, &tarball, Format::TarGz, None, None).expect("pack");
        let mut entries = tar::Archive::new(flate2::read::GzDecoder::new(
            std::fs::File::open(&tarball).expect("open"),
        ));
        let mode = entries
            .entries()
            .expect("entries")
            .next()
            .expect("one member")
            .expect("readable")
            .header()
            .mode()
            .expect("a mode");
        assert_eq!(mode & 0o777, 0o755);
    }

    /// The member the Client itself would reject: the same convention that carries a mode can say
    /// "symbolic link", and what `pack` writes must never be mistaken for one.
    #[test]
    #[cfg(unix)]
    fn the_mode_a_pack_writes_is_not_read_back_as_a_link() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = program(dir.path(), "client");
        let artifact = dir.path().join("client.7z");

        pack(&source, &artifact, Format::SevenZ, None, None).expect("pack");

        assert_eq!(
            unpacked(&artifact, "client", None),
            std::fs::read(&source).expect("read the program")
        );
        // The tree path is the one that validates every member before writing anything, and a
        // member whose mode said `S_IFLNK` would refuse the whole archive there.
        let dest = dir.path().join("tree");
        archive::extract_tree(&artifact, Path::new("client"), &[], &dest, None)
            .expect("no link was seen");
    }

    /// A release is named after its version and the Supervisor is not — `--program-name` is what
    /// bridges that, and getting it wrong is the failure the Client reports as a missing member.
    #[test]
    fn program_name_decides_what_the_supervisor_will_find() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = program(dir.path(), "promtail-3.0.0-linux-amd64");
        let artifact = dir.path().join("release.tar.gz");

        pack(&source, &artifact, Format::TarGz, Some("promtail"), None).expect("pack");

        assert_eq!(
            unpacked(&artifact, "promtail", None),
            std::fs::read(&source).expect("read the program")
        );
        // And the file name it was built from is *not* what the archive holds.
        let mut out = std::fs::File::create(dir.path().join("nope")).expect("create");
        let missing = archive::extract(&artifact, "promtail-3.0.0-linux-amd64", &mut out, None)
            .expect_err("only the configured member name is in the archive");
        assert!(missing.contains("holds no member named"), "{missing}");
    }

    /// Packing the same program twice must give the same bytes. A hash decides whether a package
    /// is distributed at all, so an artifact that differs only by when it was built would be a
    /// rollout nobody asked for.
    #[test]
    fn packing_a_tar_gz_twice_yields_the_same_artifact() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = program(dir.path(), "promtail");
        let first = dir.path().join("first.tar.gz");
        let second = dir.path().join("second.tar.gz");

        pack(&source, &first, Format::TarGz, None, None).expect("pack");
        pack(&source, &second, Format::TarGz, None, None).expect("pack");

        assert_eq!(
            sha256_file(&first).expect("hash"),
            sha256_file(&second).expect("hash")
        );
    }

    /// A `.tar.gz` has no encryption, so a key given with it is a misunderstanding worth stopping
    /// at — the alternative is an artifact the operator believes is encrypted and is not.
    #[test]
    fn an_archive_key_on_a_tar_gz_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = program(dir.path(), "promtail");
        let artifact = dir.path().join("promtail.tar.gz");

        assert!(pack(&source, &artifact, Format::TarGz, None, Some("s3cret")).is_err());
    }

    /// A package delivers exactly one program (PKG-signed-packages-and-delivery), so a directory is refused where the
    /// operator can still see why — not on every host at rollout time.
    #[test]
    fn packing_something_that_is_not_a_file_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let artifact = dir.path().join("out.tar.gz");

        assert!(pack(dir.path(), &artifact, Format::TarGz, None, None).is_err());
    }

    /// The tool's signature must be accepted by exactly the verification the Client performs
    /// (`ring` raw Ed25519 over the artifact bytes) — otherwise a signed package would be refused.
    #[test]
    fn keygen_then_sign_produces_a_signature_the_client_verifier_accepts() {
        let dir = tempfile::tempdir().expect("tempdir");
        let keyfile = dir.path().join("k.pk8");
        let artifact = dir.path().join("art.bin");
        std::fs::write(&artifact, b"a-managed-process-binary").expect("write artifact");

        // keygen writes the key and yields the public key; sign yields the signature.
        run(Command::Keygen {
            out: keyfile.clone(),
            ml_dsa: false,
        })
        .expect("keygen");
        let keypair = load_key(&keyfile).expect("load");
        let public = keypair.public_key().as_ref().to_vec();
        let bytes = std::fs::read(&artifact).expect("read");
        let signature = keypair.sign(&bytes).as_ref().to_vec();

        // The exact check from fleet_agent::packages::verify — raw Ed25519, public key, over the
        // bytes.
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, &public)
            .verify(&bytes, &signature)
            .expect("the client verifier accepts the tool's signature");

        // A tampered artifact is rejected — the signature is over the content, not just present.
        assert!(
            ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, &public)
                .verify(b"tampered", &signature)
                .is_err()
        );
    }

    /// `keygen --ml-dsa` writes the 32-byte seed owner-only and never over a file; `sign
    /// --ml-dsa-key` over an artifact gives an Ed25519 and an ML-DSA-65 signature that verify as
    /// the pair a Client with both keys requires, and a file that is no seed is refused naming it.
    /// Verifies: PKG-signatures-hybrid-ml-dsa
    #[cfg(feature = "post-quantum")]
    #[test]
    fn keygen_ml_dsa_writes_a_seed_and_sign_makes_a_pair_the_client_check_accepts() {
        let dir = tempfile::tempdir().expect("tempdir");
        let keyfile = dir.path().join("signing.pk8");
        let seedfile = dir.path().join("signing-ml-dsa.seed");
        let artifact = dir.path().join("art.bin");
        std::fs::write(&artifact, b"a-managed-process-binary").expect("write artifact");
        run(Command::Keygen {
            out: keyfile.clone(),
            ml_dsa: false,
        })
        .expect("keygen");
        // What `run(Command::Keygen { ml_dsa: true, .. })` prints, the line alone.
        let printed = keygen_ml_dsa(&seedfile).expect("keygen --ml-dsa");
        assert_eq!(printed.len(), 3904, "1952 bytes in hex");
        let seed = std::fs::read(&seedfile).expect("read");
        assert_eq!(seed.len(), 32, "the FIPS 204 seed");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&seedfile)
                .expect("metadata")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "{mode:o}");
        }
        let err = run(Command::Keygen {
            out: seedfile.clone(),
            ml_dsa: true,
        })
        .expect_err("an existing key is not replaced");
        assert!(err.contains("never replaced"), "{err}");
        assert_eq!(std::fs::read(&seedfile).expect("read"), seed);

        // The signature `sign --ml-dsa-key` makes verifies against the key `keygen` printed.
        let public = fleet_core::package::pair::MlDsa65Key::from_hex(&printed).expect("public key");

        let (ed25519, ml_dsa) =
            artifact_signatures(&keyfile, Some(&seedfile), "otelcol", "1.0.0", &artifact)
                .expect("sign");
        let ml_dsa = ml_dsa.expect("the ML-DSA-65 signature too");
        let pair = [
            hex::decode(&ed25519).expect("hex"),
            hex::decode(&ml_dsa).expect("hex"),
        ]
        .concat();
        let statement = fleet_core::package::statement(
            "otelcol",
            "1.0.0",
            &Sha256::digest(b"a-managed-process-binary"),
        );
        let ed25519_public = load_key(&keyfile)
            .expect("load")
            .public_key()
            .as_ref()
            .to_vec();
        assert_eq!(
            fleet_core::package::pair::verify_pair(&statement, &pair, &ed25519_public, &public),
            Ok(())
        );
        let (alone, none) =
            artifact_signatures(&keyfile, None, "otelcol", "1.0.0", &artifact).expect("sign");
        assert_eq!(alone.len(), 128);
        assert!(
            none.is_none(),
            "without --ml-dsa-key, Ed25519 alone as before"
        );

        let err = artifact_signatures(&keyfile, Some(&keyfile), "otelcol", "1.0.0", &artifact)
            .expect_err("a PKCS#8 file is no seed");
        assert!(err.contains("keygen --ml-dsa"), "{err}");
        assert!(err.contains(&keyfile.display().to_string()), "{err}");
    }

    /// `sign --key … --ml-dsa-key … --signing-info …` writes the signing file back as v2 with both
    /// signatures in each entry, and each pair verifies against the keys `keygen` printed; a key
    /// that cannot be read leaves the file as it was (PKG-signatures-hybrid-ml-dsa §13).
    /// Verifies: PKG-signatures-hybrid-ml-dsa
    #[cfg(feature = "post-quantum")]
    #[test]
    fn sign_with_both_keys_writes_the_signing_file_as_v2_with_both_signatures() {
        let dir = tempfile::tempdir().expect("tempdir");
        let keyfile = dir.path().join("signing.pk8");
        let seedfile = dir.path().join("signing-ml-dsa.seed");
        run(Command::Keygen {
            out: keyfile.clone(),
            ml_dsa: false,
        })
        .expect("keygen");
        let public = fleet_core::package::pair::MlDsa65Key::from_hex(
            &keygen_ml_dsa(&seedfile).expect("keygen --ml-dsa"),
        )
        .expect("public key");
        let hash = "127f9a4866448977b174bc2718e4d53646c7ff571782756837ae9bf1412cfb9e";
        let downloaded = serde_json::json!({
            "format": crate::signing::FORMAT,
            "agent_type": "otelcol",
            "version": "1.19.0",
            "entries": [{ "os": "linux", "arch": "amd64", "sha256": hash }]
        })
        .to_string();
        let file = dir.path().join("signing.json");
        std::fs::write(&file, &downloaded).expect("write");
        let sign = |ml_dsa_key: PathBuf| {
            run(Command::Sign {
                key: keyfile.clone(),
                signing_info: Some(file.clone()),
                out: None,
                agent_type: None,
                version: None,
                artifact: None,
                ml_dsa_key: Some(ml_dsa_key),
            })
        };

        let err = sign(keyfile.clone()).expect_err("a PKCS#8 file is no seed");
        assert!(err.contains("keygen --ml-dsa"), "{err}");
        assert_eq!(
            std::fs::read_to_string(&file).expect("read"),
            downloaded,
            "nothing was written"
        );

        sign(seedfile).expect("sign with both keys");
        let signed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).expect("read")).expect("json");
        assert_eq!(signed["format"], crate::signing::FORMAT_V2);
        let entry = &signed["entries"][0];
        let pair = [
            hex::decode(entry["signature"].as_str().expect("ed25519")).expect("hex"),
            hex::decode(entry["signature_ml_dsa"].as_str().expect("ml-dsa")).expect("hex"),
        ]
        .concat();
        let statement =
            fleet_core::package::statement("otelcol", "1.19.0", &hex::decode(hash).expect("hex"));
        let ed25519_public = load_key(&keyfile)
            .expect("load")
            .public_key()
            .as_ref()
            .to_vec();
        assert_eq!(
            fleet_core::package::pair::verify_pair(&statement, &pair, &ed25519_public, &public),
            Ok(())
        );
    }

    /// `keygen --out <dir>` writes the private key and the public key under the fleet files'
    /// names, for Ed25519 and with `--ml-dsa`, and never over a public key that is there
    /// (PKG-signatures-hybrid-ml-dsa §5).
    /// Verifies: PKG-signatures-hybrid-ml-dsa
    #[cfg(feature = "post-quantum")]
    #[test]
    fn keygen_into_a_directory_writes_both_halves_under_the_fleet_files_names() {
        let dir = tempfile::tempdir().expect("tempdir");
        for ml_dsa in [false, true] {
            let printed = keygen_into(dir.path(), ml_dsa).expect("keygen");
            let (private, public) = if ml_dsa {
                (
                    "package-signing-key-ml-dsa.seed",
                    "package-signing-key-ml-dsa.pub",
                )
            } else {
                ("package-signing-key.pk8", "package-signing-key.pub")
            };
            assert!(dir.path().join(private).is_file());
            assert_eq!(
                std::fs::read_to_string(dir.path().join(public)).expect("read"),
                format!("{printed}\n")
            );
        }
        assert!(fleet_core::package::ml_dsa_public_key(
            &std::fs::read_to_string(dir.path().join("package-signing-key-ml-dsa.pub"))
                .expect("read")
        )
        .is_ok());
        let again = tempfile::tempdir().expect("tempdir");
        std::fs::write(again.path().join("package-signing-key-ml-dsa.pub"), "kept").expect("write");
        let err = keygen_into(again.path(), true).expect_err("a public key is there");
        assert!(err.contains("exists"), "{err}");
        assert!(!again
            .path()
            .join("package-signing-key-ml-dsa.seed")
            .exists());
    }

    /// `keygen` leaves the key file owner-only and nothing beside it, and refuses to replace a file
    /// that exists, leaving it as it was. That the mode holds from the file's creation, and that a
    /// process killed part-way leaves no half-written key at the target, only a staging directory
    /// beside it, no test decides: both follow from the key being written `0600` in a temporary
    /// directory and placed only once complete (`pki::write_key`).
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn keygen_writes_the_key_owner_only_and_never_replaces_one() {
        let dir = tempfile::tempdir().expect("tempdir");
        let keyfile = dir.path().join("signing.pk8");
        run(Command::Keygen {
            out: keyfile.clone(),
            ml_dsa: false,
        })
        .expect("keygen");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&keyfile)
                .expect("metadata")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "{mode:o}");
        }
        let beside: Vec<_> = std::fs::read_dir(dir.path())
            .expect("read_dir")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        assert_eq!(beside, [std::ffi::OsString::from("signing.pk8")]);
        let written = std::fs::read(&keyfile).expect("read");
        let err = run(Command::Keygen {
            out: keyfile.clone(),
            ml_dsa: false,
        })
        .expect_err("an existing key is not replaced");
        assert!(err.contains("never replaced"), "{err}");
        assert!(err.contains(&keyfile.display().to_string()), "{err}");
        assert_eq!(std::fs::read(&keyfile).expect("read"), written);
    }

    /// `package floor` signs the floor statement of the type and the version, which verifies
    /// against the public key `keygen` printed; a version that is not SemVer is refused before the
    /// key is read.
    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn floor_signs_the_floor_statement_and_refuses_a_version_that_is_not_semver() {
        let dir = tempfile::tempdir().expect("tempdir");
        let keyfile = dir.path().join("k.pk8");
        run(Command::Keygen {
            out: keyfile.clone(),
            ml_dsa: false,
        })
        .expect("keygen");
        let public = load_key(&keyfile)
            .expect("load")
            .public_key()
            .as_ref()
            .to_vec();
        let signature = hex::decode(floor_signature(&keyfile, "otelcol", "2.0.0").expect("signed"))
            .expect("hex");
        let key = ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, &public);
        key.verify(
            &fleet_core::package::floor_statement("otelcol", "2.0.0"),
            &signature,
        )
        .expect("the floor verifies");
        assert!(key
            .verify(
                &fleet_core::package::floor_statement("otelcol", "2.0.1"),
                &signature
            )
            .is_err());

        let refused = floor_signature(&dir.path().join("no-such.key"), "otelcol", "2.0")
            .expect_err("2.0 is not SemVer");
        assert!(
            refused.contains("\"2.0\"") && refused.contains("SemVer"),
            "{refused}"
        );
        assert!(!refused.contains("no-such.key"), "{refused}");
    }

    /// `package floor --ml-dsa-key` signs the floor statement with both keys, and the two verify
    /// as the pair a Client with both keys keeps; without the seed file it signs with Ed25519
    /// alone, as before.
    /// Verifies: PKG-signatures-hybrid-ml-dsa
    #[cfg(feature = "post-quantum")]
    #[test]
    fn floor_with_the_ml_dsa_key_signs_the_floor_statement_with_both() {
        let dir = tempfile::tempdir().expect("tempdir");
        let keyfile = dir.path().join("signing.pk8");
        let seedfile = dir.path().join("signing-ml-dsa.seed");
        run(Command::Keygen {
            out: keyfile.clone(),
            ml_dsa: false,
        })
        .expect("keygen");
        let public = fleet_core::package::pair::MlDsa65Key::from_hex(
            &keygen_ml_dsa(&seedfile).expect("keygen --ml-dsa"),
        )
        .expect("public key");
        let ed25519_public = load_key(&keyfile)
            .expect("load")
            .public_key()
            .as_ref()
            .to_vec();

        let (ed25519, ml_dsa) = floor_signatures(&keyfile, Some(&seedfile), "otelcol", "2.0.0")
            .expect("signed with both");
        let pair = [
            hex::decode(&ed25519).expect("hex"),
            hex::decode(ml_dsa.expect("the ML-DSA-65 signature too")).expect("hex"),
        ]
        .concat();
        let verify = |agent_type: &str, version: &str| {
            fleet_core::package::pair::verify_pair(
                &fleet_core::package::floor_statement(agent_type, version),
                &pair,
                &ed25519_public,
                &public,
            )
        };
        assert_eq!(verify("otelcol", "2.0.0"), Ok(()));
        assert!(
            verify("otelcol", "2.0.1").is_err(),
            "for this version alone"
        );
        assert!(
            fleet_core::package::pair::verify_pair(
                &fleet_core::package::statement("otelcol", "2.0.0", &[0; 32]),
                &pair,
                &ed25519_public,
                &public,
            )
            .is_err(),
            "a floor pair is no package pair"
        );

        let (alone, none) = floor_signatures(&keyfile, None, "otelcol", "2.0.0").expect("signed");
        assert_eq!(alone.len(), 128);
        assert!(none.is_none(), "without --ml-dsa-key, Ed25519 alone");
        let err = floor_signatures(&keyfile, Some(&keyfile), "otelcol", "2.0.0")
            .expect_err("a PKCS#8 file is no seed");
        assert!(err.contains("keygen --ml-dsa"), "{err}");
    }
}
