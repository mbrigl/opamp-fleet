//! ML-DSA-65 on the TLS side. What a product asks of every build stands here in every build, with
//! the same signatures:
//!
//! - [`available`] answers whether the provider verifies and loads ML-DSA-65;
//! - [`issuer_of`] reads the issuer of a certificate from its DER, which a listener's choice of its
//!   ML-DSA chain names;
//! - [`PUBLIC_KEY_LEN`] and [`SIGNATURE_LEN`] are FIPS 204's lengths.
//!
//! Only a build with `post-quantum` carries the rest: a signature verification algorithm mapped to
//! the codepoint `0x0905` beside `ring`'s, a key provider that loads an ML-DSA-65 key in the PKCS#8
//! `seed` form and hands every other key to `ring`, and the strict anchor rule of a client whose
//! trust holds an ML-DSA CA. Without it the provider verifies and loads no ML-DSA-65, and an ML-DSA
//! CA is trusted as any other CA of its file.

// SEC-agent-plane-ml-dsa-chains §1, §3; DEV-post-quantum-in-tls-pki §4;
// SEC-agent-plane-ml-dsa-chains §9; SEC-agent-plane-ml-dsa-chains §11.

#[cfg(feature = "post-quantum")]
mod linked;
#[cfg(all(feature = "post-quantum", feature = "client"))]
pub(crate) use linked::anchored_verifier;
#[cfg(feature = "post-quantum")]
pub(crate) use linked::{algorithms, KEYS};

// A copy of `hivevm-pki`'s lengths, as this crate names `hivevm-pki` only behind `post-quantum`;
// a test of a build with it holds the two equal (DEV-ten-crates-drivers-apart §25).

/// The length of an ML-DSA-65 public key (FIPS 204, Table 2).
pub const PUBLIC_KEY_LEN: usize = 1952;

/// The length of an ML-DSA-65 signature (FIPS 204, Table 2).
pub const SIGNATURE_LEN: usize = 3309;

/// Whether the provider of [`crate::provider`] verifies ML-DSA-65 under `0x0905` and loads an
/// ML-DSA-65 key: `true` only with `post-quantum`. A product passes this answer to each check that
/// differs with it, such as a listener's second, ML-DSA identity.
// DEV-post-quantum-in-tls-pki §4.
#[must_use]
pub const fn available() -> bool {
    cfg!(feature = "post-quantum")
}

/// The issuer of the certificate `der`, as the DER of its name, outer SEQUENCE included: the form
/// in which a ClientHello names a CA in `certificate_authorities`. `None` when `der` is not a
/// certificate this reader can walk.
#[must_use]
pub fn issuer_of(der: &[u8]) -> Option<Vec<u8>> {
    let rest = from_issuer(der)?;
    let (_, after) = element(rest, 0x30)?; // issuer
    Some(rest[..rest.len() - after.len()].to_vec())
}

/// The fields of the certificate `der`'s TBSCertificate from its issuer on.
fn from_issuer(der: &[u8]) -> Option<&[u8]> {
    let (certificate, _) = element(der, 0x30)?;
    let (tbs, _) = element(certificate, 0x30)?;
    let mut rest = tbs;
    // `[0] EXPLICIT Version`, absent in a version 1 certificate.
    if rest.first() == Some(&0xa0) {
        rest = element(rest, 0xa0)?.1;
    }
    let (_, rest) = element(rest, 0x02)?; // serialNumber
    let (_, rest) = element(rest, 0x30)?; // signature
    Some(rest)
}

/// The content of the DER element at the start of `input` when its tag is `tag`, and what follows
/// it. A length is read in up to four octets.
fn element(input: &[u8], tag: u8) -> Option<(&[u8], &[u8])> {
    let (&found, rest) = input.split_first()?;
    if found != tag {
        return None;
    }
    let (&first, rest) = rest.split_first()?;
    let (length, rest) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let octets = usize::from(first & 0x7f);
        if octets == 0 || octets > 4 || rest.len() < octets {
            return None;
        }
        let length = rest[..octets]
            .iter()
            .fold(0usize, |length, &octet| (length << 8) | usize::from(octet));
        (length, &rest[octets..])
    };
    (rest.len() >= length).then(|| rest.split_at(length))
}
