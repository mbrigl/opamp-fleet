//! The check of a package signature pair (PKG-signatures-hybrid-ml-dsa §3 and §8): the Ed25519
//! half with `ring`, the ML-DSA-65 half with RustCrypto's `ml-dsa`, both over the same statement.
//! The one place the Client, its self-update and the Server verify a pair; the sizes, the
//! attribute and the statement are the core's ([`super`]).

use ml_dsa::{EncodedSignature, EncodedVerifyingKey, MlDsa65};

use super::{split_pair, ML_DSA_65_PUBLIC_KEY_LEN, ML_DSA_65_SIGNATURE_LEN};

// The sizes above are FIPS 204's, held to the crate's own encodings at compile time.
const _: () = assert!(size_of::<EncodedSignature<MlDsa65>>() == ML_DSA_65_SIGNATURE_LEN);
const _: () = assert!(size_of::<EncodedVerifyingKey<MlDsa65>>() == ML_DSA_65_PUBLIC_KEY_LEN);

/// An ML-DSA-65 public key, decoded once (PKG-signatures-hybrid-ml-dsa §5 and §6).
#[derive(Clone)]
pub struct MlDsa65Key(Box<ml_dsa::VerifyingKey<MlDsa65>>);

impl MlDsa65Key {
    /// Decodes the hex form `verification_key_ml_dsa` takes.
    ///
    /// # Errors
    /// Returns what is wrong with it: not hex, or not the 1 952 bytes of an ML-DSA-65 key.
    pub fn from_hex(text: &str) -> Result<Self, String> {
        Self::from_bytes(&super::ml_dsa_public_key(text)?)
    }

    /// Decodes the raw encoding of FIPS 204 (`pkEncode`).
    ///
    /// # Errors
    /// Returns an error when `bytes` is not 1 952 bytes long. Every encoding of that length is a
    /// key.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let encoded = EncodedVerifyingKey::<MlDsa65>::try_from(bytes).map_err(|_| {
            format!(
                "an ML-DSA-65 public key is {ML_DSA_65_PUBLIC_KEY_LEN} bytes \
                 ({} hex characters), not {}",
                ML_DSA_65_PUBLIC_KEY_LEN * 2,
                bytes.len()
            )
        })?;
        Ok(MlDsa65Key(Box::new(ml_dsa::VerifyingKey::decode(&encoded))))
    }

    /// The raw encoding, as [`from_bytes`](Self::from_bytes) reads it.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        self.0.encode().to_vec()
    }

    /// Whether `signature` is an ML-DSA-65 signature over `statement` by this key: the pure
    /// variant with an empty context string (PKG-signatures-hybrid-ml-dsa §1).
    #[must_use]
    pub fn verifies(&self, statement: &[u8], signature: &[u8]) -> bool {
        ml_dsa::Signature::<MlDsa65>::try_from(signature)
            .is_ok_and(|signature| self.0.verify_with_context(statement, b"", &signature))
    }
}

/// The key is public, and nearly 2 KB of hex says nothing in a log line.
impl std::fmt::Debug for MlDsa65Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MlDsa65Key(..)")
    }
}

/// Why a pair is not valid (PKG-signatures-hybrid-ml-dsa §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairRefusal {
    /// The signature is not the [`PAIR_LEN`](super::PAIR_LEN) bytes of a pair; this is its length.
    Length(usize),
    /// One or both halves do not verify: `true` names the half that fails.
    Invalid { ed25519: bool, ml_dsa_65: bool },
}

/// Whether `pair` is valid over `statement`: the Ed25519 half verifies against `ed25519_key` and
/// the ML-DSA-65 half against `ml_dsa_key`. Neither alone is enough (PKG-signatures-hybrid-ml-dsa
/// §3), and both are checked, so a refusal names each half that fails.
///
/// # Errors
/// Returns the [`PairRefusal`] that says why the pair is not valid.
pub fn verify_pair(
    statement: &[u8],
    pair: &[u8],
    ed25519_key: &[u8],
    ml_dsa_key: &MlDsa65Key,
) -> Result<(), PairRefusal> {
    let (ed25519, ml_dsa_65) = split_pair(pair).ok_or(PairRefusal::Length(pair.len()))?;
    let ed25519_fails =
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, ed25519_key)
            .verify(statement, ed25519)
            .is_err();
    let ml_dsa_fails = !ml_dsa_key.verifies(statement, ml_dsa_65);
    if ed25519_fails || ml_dsa_fails {
        return Err(PairRefusal::Invalid {
            ed25519: ed25519_fails,
            ml_dsa_65: ml_dsa_fails,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::{floor_statement, statement, ED25519_SIGNATURE_LEN};

    /// A fresh ML-DSA-65 key pair from a random seed, and a fresh Ed25519 one.
    fn keys() -> (
        ml_dsa::ExpandedSigningKey<MlDsa65>,
        MlDsa65Key,
        ring::signature::Ed25519KeyPair,
        Vec<u8>,
    ) {
        use ring::rand::SecureRandom as _;
        use ring::signature::KeyPair as _;
        let rng = ring::rand::SystemRandom::new();
        let mut seed = [0u8; 32];
        rng.fill(&mut seed).expect("seed");
        let signing = ml_dsa::SigningKey::<MlDsa65>::from_seed(&seed.into());
        let public = MlDsa65Key::from_bytes(&signing.expanded_key().verifying_key().encode())
            .expect("public key");
        let pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).expect("keygen");
        let ed25519 = ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("key");
        let ed25519_public = ed25519.public_key().as_ref().to_vec();
        (
            signing.expanded_key().clone(),
            public,
            ed25519,
            ed25519_public,
        )
    }

    fn ml_dsa_sign(key: &ml_dsa::ExpandedSigningKey<MlDsa65>, statement: &[u8]) -> Vec<u8> {
        key.sign_randomized(statement, b"", &mut ml_dsa::common::getrandom::SysRng)
            .expect("sign")
            .encode()
            .to_vec()
    }

    /// A pair is valid only when both halves verify over the statement; a refusal names each half
    /// that fails, and anything but the 3 373 bytes of a pair, an Ed25519 signature alone
    /// included, is refused by its length.
    /// Verifies: PKG-signatures-hybrid-ml-dsa
    #[test]
    fn a_pair_is_valid_only_when_both_halves_verify() {
        let (ml_dsa, ml_dsa_public, ed25519, ed25519_public) = keys();
        let statement = statement("otelcol", "1.0.0", &[7; 32]);
        let ed = ed25519.sign(&statement).as_ref().to_vec();
        let ml = ml_dsa_sign(&ml_dsa, &statement);
        assert_eq!(ml.len(), ML_DSA_65_SIGNATURE_LEN);
        let pair = [ed.clone(), ml.clone()].concat();
        assert_eq!(pair.len(), 3373);
        assert_eq!(
            verify_pair(&statement, &pair, &ed25519_public, &ml_dsa_public),
            Ok(())
        );

        let mut bad_ed = pair.clone();
        bad_ed[0] ^= 1;
        assert_eq!(
            verify_pair(&statement, &bad_ed, &ed25519_public, &ml_dsa_public),
            Err(PairRefusal::Invalid {
                ed25519: true,
                ml_dsa_65: false
            })
        );
        let mut bad_ml = pair.clone();
        bad_ml[ED25519_SIGNATURE_LEN + 100] ^= 1;
        assert_eq!(
            verify_pair(&statement, &bad_ml, &ed25519_public, &ml_dsa_public),
            Err(PairRefusal::Invalid {
                ed25519: false,
                ml_dsa_65: true
            })
        );
        let other = self::statement("otelcol", "1.0.1", &[7; 32]);
        assert_eq!(
            verify_pair(&other, &pair, &ed25519_public, &ml_dsa_public),
            Err(PairRefusal::Invalid {
                ed25519: true,
                ml_dsa_65: true
            }),
            "both cover the statement"
        );
        assert_eq!(
            verify_pair(&statement, &ed, &ed25519_public, &ml_dsa_public),
            Err(PairRefusal::Length(64)),
            "an Ed25519 signature alone is no pair"
        );
        let swapped = [ml, ed].concat();
        assert!(verify_pair(&statement, &swapped, &ed25519_public, &ml_dsa_public).is_err());

        // A floor statement signed with both keys is no package pair.
        let floor = floor_statement("otelcol", "1.0.0");
        let floor_pair = [
            ed25519.sign(&floor).as_ref().to_vec(),
            ml_dsa_sign(&ml_dsa, &floor),
        ]
        .concat();
        assert!(verify_pair(&statement, &floor_pair, &ed25519_public, &ml_dsa_public).is_err());
    }

    /// Signing twice gives two signatures, both valid: the hedged variant of FIPS 204
    /// (PKG-signatures-hybrid-ml-dsa §1).
    /// Verifies: PKG-signatures-hybrid-ml-dsa
    #[test]
    fn hedged_signatures_differ_and_both_verify() {
        let (ml_dsa, public, _, _) = keys();
        let statement = statement("otelcol", "1.0.0", &[1; 32]);
        let first = ml_dsa_sign(&ml_dsa, &statement);
        let second = ml_dsa_sign(&ml_dsa, &statement);
        assert_ne!(first, second);
        assert!(public.verifies(&statement, &first));
        assert!(public.verifies(&statement, &second));
    }

    /// A public key is the 1 952 bytes of FIPS 204's encoding in hex; anything else is refused,
    /// naming what is wrong.
    /// Verifies: PKG-signatures-hybrid-ml-dsa
    #[test]
    fn a_public_key_is_1952_bytes_of_hex() {
        let (_, public, _, _) = keys();
        let hex = hex::encode(public.to_bytes());
        assert_eq!(hex.len(), 3904);
        assert_eq!(
            MlDsa65Key::from_hex(&hex).expect("key").to_bytes(),
            public.to_bytes()
        );
        assert!(MlDsa65Key::from_hex("zz")
            .expect_err("not hex")
            .contains("hex"));
        let short = MlDsa65Key::from_hex(&hex[..64]).expect_err("short");
        assert!(short.contains("1952"), "{short}");
    }
}
