//! A library's error as the Server prints it: its message, then each cause the library leaves to
//! `source()`, down to the first error that is no library's
//! (DEV-client-server-own-repositories §11).

use std::error::Error;

use fleet_protocol::identity::pkcs12::OpenError as IdentityOpenError;
use fleet_protocol::package::pair::DecodeError;
use fleet_protocol::package::KeyError;
use fleet_protocol::pkcs12::file::{OpenError, SealError};

/// `error`'s message followed by the causes its libraries leave out of their messages.
pub fn with_causes(error: &(dyn Error + 'static)) -> String {
    fleet_core::error::with_causes(error, leaves_cause)
}

/// Whether `error` is a library's that leaves its cause to `source()`.
fn leaves_cause(error: &(dyn Error + 'static)) -> bool {
    fleet_core::error::pki_leaves_cause(error)
        || error.is::<hivevm_tls::PemError>()
        || error.is::<hivevm_transport::server::listen::ServerTlsError>()
        || error.is::<hivevm_nofollow::PrivateDirError>()
        || error.is::<hivevm_nofollow::password::PasswordError>()
        || error.is::<OpenError>()
        || error.is::<IdentityOpenError>()
        || error
            .downcast_ref::<SealError>()
            .is_some_and(|SealError::Pki(pki)| fleet_core::error::pki_leaves_cause(pki))
        || error
            .downcast_ref::<KeyError>()
            .is_some_and(key_leaves_cause)
        || error
            .downcast_ref::<DecodeError>()
            .is_some_and(|e| match e {
                DecodeError::Form(key) => key_leaves_cause(key),
                DecodeError::Pki(pki) => fleet_core::error::pki_leaves_cause(pki),
            })
        || error
            .downcast_ref::<fleet_protocol::csr::ProofError>()
            .is_some_and(|e| match e {
                fleet_protocol::csr::ProofError::Request(pki) => {
                    fleet_core::error::pki_leaves_cause(pki)
                }
                _ => false,
            })
}

/// Whether a key's text leaves its cause: the hex error it is not.
fn key_leaves_cause(error: &KeyError) -> bool {
    matches!(error, KeyError::Hex(_))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `hivevm-pki` error with a cause is printed with it once, after its own message, in the
    /// words of today.
    #[test]
    fn a_pki_error_shows_its_cause() {
        let error = hivevm_pki::ml_dsa::PublicKey::from_hex("zz").expect_err("no hex");
        assert_eq!(
            with_causes(&error),
            "not valid hex: Invalid character 'z' at position 0"
        );
    }

    /// A PEM that holds no key names the part and the PEM's own complaint.
    #[test]
    fn the_causes_of_the_tls_are_shown() {
        let error = hivevm_tls::private_key(b"not pem").expect_err("no key in it");
        assert_eq!(
            with_causes(&error),
            match error.source() {
                Some(cause) => format!("cannot parse a private key: {cause}"),
                None => error.to_string(),
            }
        );
    }
}
