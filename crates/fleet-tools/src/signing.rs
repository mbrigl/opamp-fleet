//! The signing file (PKG-signed-packages-and-delivery): what a Package's signatures cover, carried
//! from the bundled UI to the machine that holds the key, and the signatures carried back.
//!
//! The file is read whole and checked whole before anything is signed — a file with one bad entry
//! signs nothing — and every signature is made over [`fleet_protocol::package::statement`], the
//! same bytes `package sign` signs from an artifact, so the Client cannot tell the two forms apart.
//!
//! Signed with the Ed25519 key alone, the file stays [`FORMAT_V1`]. Signed with the ML-DSA-65 key
//! beside it, it becomes [`FORMAT_V2`]: the same file with `signature_ml_dsa` beside `signature`
//! in each entry (SEC-post-quantum-hybrid §28). The formats and their fields are
//! `fleet-protocol`'s; what a file must be to be signed is this tool's.
//!
//! What it does **not** do is check a hash against anything: the hashes are the Server's, and
//! comparing them with upstream's checksums or with the files is the operator's duty
//! (PKG-signed-packages-and-delivery §23). The tool prints each one as it signs it so the
//! comparison has something to look at.

use ring::signature::Ed25519KeyPair;
use std::collections::HashSet;
use std::path::Path;

use fleet_protocol::signing_file::{self, FORMAT_V1, FORMAT_V2};

/// A signing file is a handful of lines per platform; anything near this is not one.
const MAX_FILE_BYTES: u64 = 1024 * 1024;

/// Far beyond the platforms a release publishes, and a bound on what one file can make the key do.
const MAX_ENTRIES: usize = 64;

/// One Package's signing file, read and checked.
#[derive(Debug)]
pub struct SigningFile(signing_file::SigningFile);

/// Reads and checks a signing file to sign with the Ed25519 key alone: the format
/// [`FORMAT_V1`], every hash's shape, and no platform twice.
///
/// # Errors
/// Returns what is wrong with the file; nothing has been signed when it does.
pub fn read(path: &Path) -> Result<SigningFile, String> {
    read_as(path, false)
}

/// Reads and checks a signing file to sign with both keys: [`FORMAT_V1`] or [`FORMAT_V2`], every
/// hash's shape, every ML-DSA-65 signature's shape, and no platform twice
/// (SEC-post-quantum-hybrid §28).
///
/// # Errors
/// Returns what is wrong with the file, naming the entry; nothing has been signed when it does.
pub fn read_for_both_keys(path: &Path) -> Result<SigningFile, String> {
    read_as(path, true)
}

fn read_as(path: &Path, both_keys: bool) -> Result<SigningFile, String> {
    let shown = path.display();
    let size = std::fs::metadata(path)
        .map_err(|e| format!("cannot read {shown}: {e}"))?
        .len();
    if size > MAX_FILE_BYTES {
        return Err(format!(
            "{shown} is {size} bytes — a signing file is far smaller"
        ));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {shown}: {e}"))?;
    let file = SigningFile(
        signing_file::read(&text).map_err(|e| format!("{shown} is not a signing file: {e}"))?,
    );
    file.check(both_keys).map_err(|e| format!("{shown}: {e}"))?;
    Ok(file)
}

impl SigningFile {
    fn check(&self, both_keys: bool) -> Result<(), String> {
        match self.0.format.as_str() {
            FORMAT_V1 => {}
            FORMAT_V2 if both_keys => {}
            FORMAT_V2 => {
                return Err(format!(
                    "the file is {FORMAT_V2:?}, signed with both keys — give the ML-DSA-65 key \
                     too, with --ml-dsa-key"
                ))
            }
            other if both_keys => {
                return Err(format!(
                    "format {other:?} is neither {FORMAT_V1:?} nor {FORMAT_V2:?}, the ones this \
                     tool signs"
                ))
            }
            other => {
                return Err(format!(
                    "format {other:?} is not {FORMAT_V1:?}, the one this tool signs"
                ))
            }
        }
        if self.0.agent_type.is_empty() || self.0.version.is_empty() {
            return Err("the agent_type and the version must both be named".to_string());
        }
        // The key never signs a version a Client would refuse
        // (PKG-versions-high-water-mark-floor §4).
        crate::package::require_semver(&self.0.version)?;
        if self.0.entries.is_empty() {
            return Err("there are no entries to sign".to_string());
        }
        if self.0.entries.len() > MAX_ENTRIES {
            return Err(format!(
                "{} entries — no Package holds more than {MAX_ENTRIES}",
                self.0.entries.len()
            ));
        }
        let mut seen = HashSet::new();
        for entry in &self.0.entries {
            let platform = format!("{}/{}", entry.os, entry.arch);
            if entry.os.is_empty() || entry.arch.is_empty() {
                return Err(format!("the entry {platform:?} names no platform"));
            }
            let hex_lower = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
            if entry.sha256.len() != 64 || !entry.sha256.chars().all(hex_lower) {
                return Err(format!(
                    "{platform}: the sha256 must be 64 lowercase hex characters"
                ));
            }
            if let Some(ml_dsa) = &entry.signature_ml_dsa {
                if self.0.format != FORMAT_V2 {
                    return Err(format!(
                        "{platform}: signature_ml_dsa belongs to {FORMAT_V2:?}, not {:?}",
                        self.0.format
                    ));
                }
                let length = hivevm_pki::ML_DSA_65_SIGNATURE_LEN;
                if hex::decode(ml_dsa).map(|bytes| bytes.len()) != Ok(length) {
                    return Err(format!(
                        "{platform}: the signature_ml_dsa must be the {} hex characters of an \
                         ML-DSA-65 signature",
                        length * 2
                    ));
                }
            }
            if !seen.insert(platform.clone()) {
                return Err(format!("{platform} is named twice"));
            }
        }
        Ok(())
    }

    /// The statement every entry's signatures cover, in entry order, each printed as it is
    /// about to be signed.
    fn statements(&self) -> Vec<Vec<u8>> {
        self.0
            .entries
            .iter()
            .map(|entry| {
                // `read` let only 64 lowercase hex characters through.
                let hash = hex::decode(&entry.sha256).expect("a checked sha256 is hex");
                eprintln!(
                    "  signing {}@{} {}/{}  {}",
                    self.0.agent_type, self.0.version, entry.os, entry.arch, entry.sha256
                );
                fleet_protocol::package::statement(&self.0.agent_type, &self.0.version, &hash)
            })
            .collect()
    }

    /// Signs every entry's statement, replacing a signature it already carried — the same key
    /// gives the same value again (Ed25519 is deterministic), another key's is the one meant.
    pub fn sign(&mut self, key: &Ed25519KeyPair) {
        for (entry, statement) in self.statements().iter().enumerate() {
            self.0.entries[entry].signature = Some(hex::encode(key.sign(statement).as_ref()));
        }
    }

    /// Signs every entry's statement with both keys and makes the file [`FORMAT_V2`]
    /// (SEC-post-quantum-hybrid §28), replacing the signatures an entry already carried.
    /// The ML-DSA-65 signing is hedged, so signing again gives another valid signature.
    ///
    /// # Errors
    /// Returns the message when an ML-DSA-65 signature cannot be made; the file is then left as
    /// it was read.
    pub fn sign_with_both(
        &mut self,
        key: &Ed25519KeyPair,
        ml_dsa_key: &hivevm_pki::ml_dsa::MlDsaKey,
    ) -> Result<(), String> {
        let signed = self
            .statements()
            .iter()
            .map(|statement| {
                crate::package::ml_dsa_sign(ml_dsa_key, statement)
                    .map(|ml_dsa| (hex::encode(key.sign(statement).as_ref()), ml_dsa))
            })
            .collect::<Result<Vec<_>, String>>()?;
        for (entry, (ed25519, ml_dsa)) in self.0.entries.iter_mut().zip(signed) {
            entry.signature = Some(ed25519);
            entry.signature_ml_dsa = Some(ml_dsa);
        }
        self.0.format = FORMAT_V2.to_string();
        Ok(())
    }

    /// Writes the file, signatures and all, in the shape the UI reads back.
    ///
    /// # Errors
    /// Returns the message when the file cannot be written.
    pub fn write(&self, path: &Path) -> Result<(), String> {
        let text = signing_file::write(&self.0)
            .map_err(|e| format!("cannot write the signing file: {e}"))?;
        std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::KeyPair;

    const HASH_A: &str = "127f9a4866448977b174bc2718e4d53646c7ff571782756837ae9bf1412cfb9e";
    const HASH_B: &str = "ee7df45231deda067856816d7735fe7bc5c2b9d7875bdece0461af056f6cfec8";

    fn key() -> Ed25519KeyPair {
        let rng = ring::rand::SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).expect("pkcs8");
        Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("key")
    }

    fn file_with(dir: &Path, body: &serde_json::Value) -> std::path::PathBuf {
        let path = dir.join("signing.json");
        std::fs::write(&path, body.to_string()).expect("write");
        path
    }

    fn downloaded() -> serde_json::Value {
        serde_json::json!({
            "format": FORMAT_V1,
            "agent_type": "supervisor",
            "version": "0.5.1",
            "entries": [
                { "os": "linux", "arch": "amd64", "sha256": HASH_A },
                { "os": "linux", "arch": "arm64", "sha256": HASH_B },
            ],
        })
    }

    /// Every signature written back verifies, with the public key, over exactly the statement the
    /// Client checks — Agent type, version and that entry's hash — and over no other entry's.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn every_entry_is_signed_as_the_client_verifies_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = file_with(dir.path(), &downloaded());
        let key = key();

        let mut file = read(&path).expect("a downloaded file reads");
        file.sign(&key);
        let out = dir.path().join("signed.json");
        file.write(&out).expect("write");

        let signed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&out).expect("read")).expect("json");
        assert_eq!(signed["format"], FORMAT_V1);
        let public = key.public_key().as_ref().to_vec();
        for (index, hash) in [HASH_A, HASH_B].iter().enumerate() {
            let entry = &signed["entries"][index];
            let signature = hex::decode(entry["signature"].as_str().expect("signed")).expect("hex");
            assert_eq!(signature.len(), 64, "an Ed25519 signature is 64 bytes");
            let statement = fleet_protocol::package::statement(
                "supervisor",
                "0.5.1",
                &hex::decode(hash).expect("hex"),
            );
            assert!(
                hivevm_pki::read::ed25519_verifies(&public, &statement, &signature),
                "the Client's check accepts it"
            );
            let other = if index == 0 { HASH_B } else { HASH_A };
            let elsewhere = fleet_protocol::package::statement(
                "supervisor",
                "0.5.1",
                &hex::decode(other).expect("hex"),
            );
            assert!(
                !hivevm_pki::read::ed25519_verifies(&public, &elsewhere, &signature),
                "a signature holds for its own entry alone"
            );
        }

        // Signing the signed file again gives the same values: re-running is harmless.
        let mut again = read(&out).expect("a signed file reads too");
        again.sign(&key);
        let again_out = dir.path().join("again.json");
        again.write(&again_out).expect("write");
        assert_eq!(
            std::fs::read_to_string(&out).expect("read"),
            std::fs::read_to_string(&again_out).expect("read")
        );
    }

    /// A file that is not exactly this format — another `format`, a hash of the wrong shape, a
    /// platform twice, a field nobody defined, nothing to sign — is refused at reading, so nothing
    /// in it reaches the key.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_file_that_is_not_exactly_the_format_is_refused_before_anything_is_signed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cases: Vec<(&str, serde_json::Value)> = vec![
            ("format", {
                let mut v = downloaded();
                v["format"] = "opamp-fleet-signing-v2".into();
                v
            }),
            ("uppercase hash", {
                let mut v = downloaded();
                v["entries"][0]["sha256"] = HASH_A.to_uppercase().into();
                v
            }),
            ("short hash", {
                let mut v = downloaded();
                v["entries"][0]["sha256"] = "127f".into();
                v
            }),
            ("platform twice", {
                let mut v = downloaded();
                v["entries"][1]["arch"] = "amd64".into();
                v
            }),
            ("unknown field", {
                let mut v = downloaded();
                v["entries"][0]["size"] = 7.into();
                v
            }),
            ("no entries", {
                let mut v = downloaded();
                v["entries"] = serde_json::json!([]);
                v
            }),
            ("no version", {
                let mut v = downloaded();
                v["version"] = "".into();
                v
            }),
        ];
        for (case, body) in cases {
            let path = file_with(dir.path(), &body);
            assert!(read(&path).is_err(), "{case}: refused");
        }

        let big = dir.path().join("big.json");
        std::fs::write(&big, vec![b' '; (MAX_FILE_BYTES + 1) as usize]).expect("write");
        let error = read(&big).expect_err("an oversized file is refused unread");
        assert!(error.contains("far smaller"), "{error}");
    }

    /// Each fixed example of `fleet-protocol` reads as its format and is written back byte for
    /// byte: the file `package sign --signing-info` writes is the example of its format
    /// (DEV-libraries-packaged-before-published §16).
    /// Verifies: DEV-libraries-packaged-before-published, PKG-signed-packages-and-delivery
    #[test]
    fn each_fixed_example_reads_and_is_written_back_byte_for_byte() {
        let dir = tempfile::tempdir().expect("tempdir");
        for (name, example, both_keys) in [
            (
                "signing-file-v1.json",
                include_str!("../../fleet-protocol/examples/signing-file-v1.json"),
                false,
            ),
            (
                "signing-file-v2.json",
                include_str!("../../fleet-protocol/examples/signing-file-v2.json"),
                true,
            ),
        ] {
            let path = dir.path().join(name);
            std::fs::write(&path, example).expect("write");
            let file = if both_keys {
                read_for_both_keys(&path)
            } else {
                read(&path)
            }
            .unwrap_or_else(|e| panic!("{name}: {e}"));
            let out = dir.path().join("out.json");
            file.write(&out).expect("write");
            assert_eq!(
                std::fs::read_to_string(&out).expect("read"),
                example,
                "{name}"
            );
        }
    }

    /// A field the format does not know, at the top or in an entry, and a format of neither
    /// version, are refused with the messages of before the formats moved to `fleet-protocol`.
    /// Verifies: PKG-signed-packages-and-delivery, DEV-libraries-packaged-before-published
    #[test]
    fn a_field_or_a_format_it_does_not_know_is_refused_with_its_message() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut top = downloaded();
        top["deployment"] = "edge".into();
        let mut entry = downloaded();
        entry["entries"][0]["size"] = 7.into();
        let mut format = downloaded();
        format["format"] = "opamp-fleet-signing-v3".into();
        for (case, body, both_keys, expected) in [
            (
                "top",
                &top,
                false,
                " is not a signing file: unknown field `deployment`, expected one of `format`, \
                 `agent_type`, `version`, `entries` at line 1 column 39",
            ),
            (
                "entry",
                &entry,
                false,
                " is not a signing file: unknown field `size`, expected one of `os`, `arch`, \
                 `sha256`, `signature`, `signature_ml_dsa` at line 1 column 149",
            ),
            (
                "format",
                &format,
                false,
                ": format \"opamp-fleet-signing-v3\" is not \"opamp-fleet-signing-v1\", the one \
                 this tool signs",
            ),
            (
                "format with both keys",
                &format,
                true,
                ": format \"opamp-fleet-signing-v3\" is neither \"opamp-fleet-signing-v1\" nor \
                 \"opamp-fleet-signing-v2\", the ones this tool signs",
            ),
        ] {
            let path = file_with(dir.path(), body);
            let error = if both_keys {
                read_for_both_keys(&path)
            } else {
                read(&path)
            }
            .expect_err(case);
            assert_eq!(error, format!("{}{expected}", path.display()), "{case}");
        }
    }

    /// A fresh ML-DSA-65 key and its public key, as the Client and the Server decode it.
    fn ml_dsa_key() -> (
        hivevm_pki::ml_dsa::MlDsaKey,
        fleet_protocol::package::pair::MlDsa65Key,
    ) {
        use ring::rand::SecureRandom as _;
        let mut seed = [0u8; hivevm_pki::ml_dsa::SEED_LEN];
        ring::rand::SystemRandom::new()
            .fill(&mut seed)
            .expect("seed");
        let key = hivevm_pki::ml_dsa::MlDsaKey::from_seed(&seed).expect("a key");
        let public = fleet_protocol::package::pair::MlDsa65Key::from_bytes(&key.public_key())
            .expect("a public key");
        (key, public)
    }

    /// A v1 file signed with the Ed25519 key alone comes out exactly as before the second key
    /// existed: the same format, the same fields in the same order, no `signature_ml_dsa`, byte
    /// for byte (SEC-post-quantum-hybrid §28).
    /// Verifies: SEC-post-quantum-hybrid, PKG-signed-packages-and-delivery
    #[test]
    fn a_v1_file_signed_with_the_ed25519_key_alone_is_written_byte_for_byte_as_before() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = file_with(dir.path(), &downloaded());
        let key = key();

        let mut file = read(&path).expect("a downloaded file reads");
        file.sign(&key);
        let out = dir.path().join("signed.json");
        file.write(&out).expect("write");

        let signature = |hash: &str| {
            let statement = fleet_protocol::package::statement(
                "supervisor",
                "0.5.1",
                &hex::decode(hash).expect("hex"),
            );
            hex::encode(key.sign(&statement).as_ref())
        };
        let expected = format!(
            "{{\n  \"format\": \"opamp-fleet-signing-v1\",\n  \"agent_type\": \"supervisor\",\n  \
             \"version\": \"0.5.1\",\n  \"entries\": [\n    {{\n      \"os\": \"linux\",\n      \
             \"arch\": \"amd64\",\n      \"sha256\": \"{HASH_A}\",\n      \"signature\": \"{}\"\n    \
             }},\n    {{\n      \"os\": \"linux\",\n      \"arch\": \"arm64\",\n      \
             \"sha256\": \"{HASH_B}\",\n      \"signature\": \"{}\"\n    }}\n  ]\n}}\n",
            signature(HASH_A),
            signature(HASH_B)
        );
        assert_eq!(std::fs::read_to_string(&out).expect("read"), expected);
    }

    /// With both keys, a v1 file comes back as v2 with both signatures in every entry, and each
    /// pair verifies over that entry's statement as the Client checks it, and over no other
    /// entry's. A v2 file reads and signs again (SEC-post-quantum-hybrid §18 and §28).
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn with_both_keys_every_entry_carries_both_signatures_and_the_file_is_v2() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = file_with(dir.path(), &downloaded());
        let key = key();
        let (ml_dsa, ml_dsa_public) = ml_dsa_key();

        let mut file = read_for_both_keys(&path).expect("a downloaded v1 file reads");
        file.sign_with_both(&key, &ml_dsa).expect("sign");
        let out = dir.path().join("signed.json");
        file.write(&out).expect("write");

        let signed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&out).expect("read")).expect("json");
        assert_eq!(signed["format"], FORMAT_V2);
        let statement_of = |hash: &str| {
            fleet_protocol::package::statement(
                "supervisor",
                "0.5.1",
                &hex::decode(hash).expect("hex"),
            )
        };
        for (index, hash) in [HASH_A, HASH_B].iter().enumerate() {
            let entry = &signed["entries"][index];
            let mut pair = hex::decode(entry["signature"].as_str().expect("ed25519")).expect("hex");
            pair.extend(
                hex::decode(entry["signature_ml_dsa"].as_str().expect("ml-dsa")).expect("hex"),
            );
            fleet_protocol::package::pair::verify_pair(
                &statement_of(hash),
                &pair,
                key.public_key().as_ref(),
                &ml_dsa_public,
            )
            .expect("the Client's pair check accepts it");
            let other = if index == 0 { HASH_B } else { HASH_A };
            assert!(
                fleet_protocol::package::pair::verify_pair(
                    &statement_of(other),
                    &pair,
                    key.public_key().as_ref(),
                    &ml_dsa_public,
                )
                .is_err(),
                "a pair holds for its own entry alone"
            );
        }

        let mut again = read_for_both_keys(&out).expect("a v2 file reads with both keys");
        again.sign_with_both(&key, &ml_dsa).expect("sign again");
        assert!(
            read(&out).is_err(),
            "a v2 file is not signed with the Ed25519 key alone"
        );
    }

    /// A v2 file whose `signature_ml_dsa` is not the hex of an ML-DSA-65 signature, or a v1 file
    /// that carries one, is refused at reading, naming the entry — nothing in it reaches a key.
    /// Without the ML-DSA-65 key, a v2 file is refused naming `--ml-dsa-key`.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn a_malformed_ml_dsa_signature_is_refused_naming_the_entry_before_anything_is_signed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let signed_v2 = |ml_dsa: &str| {
            let mut v = downloaded();
            v["format"] = FORMAT_V2.into();
            v["entries"][1]["signature_ml_dsa"] = ml_dsa.into();
            v
        };
        let length = hivevm_pki::ML_DSA_65_SIGNATURE_LEN * 2;
        for (case, body) in [
            ("not hex", signed_v2(&"zz".repeat(length / 2))),
            ("short", signed_v2(&"ab".repeat(64))),
            ("long", signed_v2(&"ab".repeat(length / 2 + 1))),
            ("in a v1 file", {
                let mut v = signed_v2(&"ab".repeat(length / 2));
                v["format"] = FORMAT_V1.into();
                v
            }),
        ] {
            let path = file_with(dir.path(), &body);
            let error = read_for_both_keys(&path).expect_err(case);
            assert!(
                error.contains("linux/arm64") && error.contains("signature_ml_dsa"),
                "{case}: {error}"
            );
        }

        let well_formed = file_with(dir.path(), &signed_v2(&"ab".repeat(length / 2)));
        read_for_both_keys(&well_formed).expect("a well-formed v2 file reads");
        let error = read(&well_formed).expect_err("not with the Ed25519 key alone");
        assert!(error.contains("--ml-dsa-key"), "{error}");
    }
}
