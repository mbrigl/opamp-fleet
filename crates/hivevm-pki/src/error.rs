//! Why a key, a request or a certificate is not read, verified, built or encoded: the one error
//! type of the crate. Each variant's message says what was refused, so a program may print it as
//! it stands or match the variant and word it its own way. A variant that has a cause carries it
//! as its [`source`](std::error::Error::source) and leaves it out of its message, so that a chain
//! of errors names it once.

// DEV-libraries-packaged-before-published §11.

use crate::ml_dsa::SEED_LEN;
use crate::ML_DSA_65_PUBLIC_KEY_LEN as PUBLIC_KEY_LEN;

/// The PEM label a certificate signing request is taken under.
pub(crate) const REQUEST_LABEL: &str = "CERTIFICATE REQUEST";

/// Why a key, a request or a certificate is not read, verified, built or encoded.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// A request is not exactly one PEM block labelled `CERTIFICATE REQUEST` with nothing but
    /// whitespace around it.
    #[error(
        "the certificate signing request is not exactly one PEM block labelled {REQUEST_LABEL} \
         with nothing but whitespace around it"
    )]
    RequestNotOneBlock,
    /// A request does not parse, or is not in the one DER encoding its content has.
    #[error("the certificate signing request does not parse")]
    RequestUnparsed,
    /// An ML-DSA-65 request's self-signature does not verify.
    #[error("the certificate signing request's signature")]
    RequestSignature(#[source] Box<Error>),
    /// An ML-DSA-65 request is signed with another algorithm, or with parameters.
    #[error("an ML-DSA-65 request must be signed with ML-DSA-65")]
    RequestNotSignedWithMlDsa65,
    /// A certificate does not parse.
    #[error("the certificate does not parse")]
    CertificateUnparsed(#[source] x509_parser::nom::Err<x509_parser::error::X509Error>),
    /// A CA's certificate does not parse; the message is the parser's alone.
    #[error(transparent)]
    CaUnparsed(x509_parser::nom::Err<x509_parser::error::X509Error>),
    /// A certificate whose end is read does not parse; the message is the parser's alone.
    #[error(transparent)]
    EndUnparsed(x509_parser::nom::Err<x509_parser::error::X509Error>),
    /// A certificate's serial is longer than RFC 5280's 20 octets.
    #[error("{}", crate::read::SERIAL_TOO_LONG)]
    SerialTooLong,
    /// What `what` names is of ML-DSA-44 or ML-DSA-87, `set`, where ML-DSA-65 alone is taken.
    #[error("{what} is {set}; only ML-DSA-65 is taken")]
    ParameterSet {
        /// What was refused, such as "the key".
        what: String,
        /// The parameter set it is of.
        set: &'static str,
    },
    /// A key's algorithm, by its dotted identifier, is not one a signature is verified with.
    #[error("a key of the algorithm {0} is not taken")]
    KeyAlgorithm(String),
    /// A classical signature does not verify.
    #[error("the signature does not verify")]
    SignatureInvalid,
    /// An ML-DSA-65 signature does not verify.
    #[error("the ML-DSA-65 signature does not verify")]
    MlDsaSignatureInvalid,
    /// The system has no secure random source for a serial.
    #[error("no secure random source for a serial number")]
    NoRandomForSerial,
    /// The system has no secure random source for an ML-DSA-65 key.
    #[error("no secure random source for an ML-DSA-65 key")]
    NoRandomForKey,
    /// A certificate cannot serve as the CA that signs.
    #[error("cannot use the certificate as a CA")]
    NotACa(#[source] rcgen::Error),
    /// A classical private key does not parse.
    #[error("the key does not parse")]
    KeyUnparsed(#[source] rcgen::Error),
    /// A classical key cannot sign.
    #[error("cannot sign with the key")]
    Sign(#[source] rcgen::Error),
    /// An ML-DSA-65 key cannot sign.
    #[error("cannot sign with the ML-DSA-65 key")]
    MlDsaSign,
    /// The build carries no ML-DSA-65: it is built without the `post-quantum` feature.
    #[error("this build carries no ML-DSA-65: it is built without the post-quantum feature")]
    MlDsaAbsent,
    /// A public key's hex form is not hex.
    #[error("not valid hex")]
    NotHex(#[source] hex::FromHexError),
    /// An ML-DSA-65 public key of another length than FIPS 204's.
    #[error(
        "an ML-DSA-65 public key is {PUBLIC_KEY_LEN} bytes ({hex} hex characters), not {0}",
        hex = PUBLIC_KEY_LEN * 2
    )]
    PublicKeyLength(usize),
    /// A SubjectPublicKeyInfo does not parse.
    #[error("the public key does not parse")]
    PublicKeyUnparsed,
    /// A SubjectPublicKeyInfo holds a key of another algorithm than ML-DSA-65.
    #[error("the public key is no ML-DSA-65 key")]
    PublicKeyNotMlDsa65,
    /// A SubjectPublicKeyInfo of ML-DSA-65 whose key does not decode.
    #[error("the public key is no valid ML-DSA-65 key")]
    PublicKeyInvalid,
    /// A seed of another length than FIPS 204's.
    #[error("a seed is {SEED_LEN} bytes, not {0}")]
    SeedLength(usize),
    /// A private key that is no PKCS#8 document.
    #[error("the key is no PKCS#8 key")]
    NotPkcs8,
    /// A PKCS#8 key of another algorithm than ML-DSA-65.
    #[error("the key is no ML-DSA-65 key")]
    KeyNotMlDsa65,
    /// An ML-DSA-65 private key that is not in the PKCS#8 `seed` form.
    #[error("the ML-DSA-65 key is not in the PKCS#8 seed form")]
    NotSeedForm,
    /// A value of a subject that a `PrintableString` cannot hold.
    #[error("{0:?} is no PrintableString")]
    NotPrintable(String),
    /// A URI of a request that an `IA5String` cannot hold.
    #[error("the URI {0:?} is no IA5 string")]
    UriNotIa5(String),
    /// A name that cannot be encoded; the message is the encoder's alone.
    #[error(transparent)]
    Name(Box<dyn std::error::Error + Send + Sync>),
    /// What `what` names cannot be encoded, built or assembled.
    #[error("cannot {what}")]
    Encode {
        /// What failed, such as "encode the request".
        what: &'static str,
        /// The encoder's error.
        #[source]
        error: Box<dyn std::error::Error + Send + Sync>,
    },
    /// An ML-DSA-65 CA's certificate does not parse.
    #[error("the CA certificate does not parse")]
    CaCertificateUnparsed,
    /// An ML-DSA-65 key that is not the key of the CA certificate it is given with.
    #[error("the ML-DSA-65 key is not the CA certificate's key")]
    NotTheCaKey,
    /// A certificate's start, its skew before now, is out of range.
    #[error("the certificate's start is out of range")]
    StartOutOfRange,
    /// The private key to seal in a PKCS#12 file cannot be read.
    #[error("the key")]
    Pkcs12Key(#[source] Box<dyn std::error::Error + Send + Sync>),
    /// The certificate to seal in a PKCS#12 file cannot be read.
    #[error("the certificate")]
    Pkcs12Certificate(#[source] Box<dyn std::error::Error + Send + Sync>),
    /// A certificate's life is out of the range a certificate can state.
    #[error("the certificate's life is out of range")]
    LifeOutOfRange(#[source] Box<dyn std::error::Error + Send + Sync>),
}

impl Error {
    /// The [`Error::Encode`] of `what` failing with `error`.
    #[cfg_attr(
        not(any(feature = "post-quantum", feature = "pkcs12")),
        allow(dead_code)
    )]
    pub(crate) fn encode(
        what: &'static str,
        error: impl std::error::Error + Send + Sync + 'static,
    ) -> Self {
        Self::Encode {
            what,
            error: Box::new(error),
        }
    }
}
