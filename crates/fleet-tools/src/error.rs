//! A library's error as the operator tool prints it: its message, then each cause the library
//! leaves to `source()`, down to the first error that is no library's
//! (DEV-libraries-packaged-before-published §11).

use std::error::Error;

use fleet_protocol::identity::pkcs12::OpenError as IdentityOpenError;
use fleet_protocol::package::pair::DecodeError;
use fleet_protocol::package::KeyError;
use fleet_protocol::pkcs12::file::{OpenError, SealError};
use hivevm_pki::pkcs12::OpenError as PkiOpenError;
use hivevm_pki::Error as Pki;

/// `error`'s message followed by the causes its libraries leave out of their messages: each after
/// `": "`, for as long as [`leaves_cause`] claims the error that holds the next one. The first
/// cause it does not claim, a dependency's error, ends the message with its own text.
pub fn with_causes(error: &(dyn Error + 'static)) -> String {
    causes_while(error, leaves_cause)
}

/// `error`'s message followed by its causes for as long as `claims` holds for the error that holds
/// the next one.
fn causes_while(
    error: &(dyn Error + 'static),
    claims: impl Fn(&(dyn Error + 'static)) -> bool,
) -> String {
    let mut message = error.to_string();
    let mut holder = error;
    while claims(holder) {
        let Some(cause) = holder.source() else {
            break;
        };
        message.push_str(": ");
        message.push_str(&cause.to_string());
        holder = cause;
    }
    message
}

/// Whether `error` is a library's that leaves its cause to `source()`.
fn leaves_cause(error: &(dyn Error + 'static)) -> bool {
    pki_leaves_cause(error)
        || error.is::<hivevm_tls::PemError>()
        || error.is::<hivevm_tls::client::ClientTlsError>()
        || error.is::<hivevm_nofollow::PrivateDirError>()
        || error.is::<hivevm_nofollow::password::PasswordError>()
        || error.is::<hivevm_archive::ArchiveError>()
        || error.is::<hivevm_archive::pack::PackError>()
        || error.is::<hivevm_transport::response::ReadError>()
        || error.is::<OpenError>()
        || error.is::<IdentityOpenError>()
        || error
            .downcast_ref::<SealError>()
            .is_some_and(|SealError::Pki(pki)| pki_leaves_cause(pki))
        || error
            .downcast_ref::<KeyError>()
            .is_some_and(key_leaves_cause)
        || error
            .downcast_ref::<DecodeError>()
            .is_some_and(|e| match e {
                DecodeError::Form(key) => key_leaves_cause(key),
                DecodeError::Pki(pki) => pki_leaves_cause(pki),
            })
}

/// Whether `error` is one of `hivevm-pki`'s that leaves its cause to `source()`: all but the
/// variants that are the parser's or the encoder's error itself, which print it as their own.
fn pki_leaves_cause(error: &(dyn Error + 'static)) -> bool {
    error
        .downcast_ref::<Pki>()
        .is_some_and(|e| !matches!(e, Pki::CaUnparsed(_) | Pki::EndUnparsed(_) | Pki::Name(_)))
        || error.is::<PkiOpenError>()
}

/// Whether a key's text leaves its cause: the hex error it is not.
fn key_leaves_cause(error: &KeyError) -> bool {
    matches!(error, KeyError::Hex(_))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An error of `text` with `source` as its cause, which it prints or leaves out by `prints`.
    #[derive(Debug)]
    struct Link {
        text: &'static str,
        source: Option<Box<Link>>,
        prints: bool,
    }

    impl std::fmt::Display for Link {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match (&self.source, self.prints) {
                (Some(source), true) => write!(f, "{}: {source}", self.text),
                _ => f.write_str(self.text),
            }
        }
    }

    impl Error for Link {
        fn source(&self) -> Option<&(dyn Error + 'static)> {
            self.source.as_deref().map(|e| e as &(dyn Error + 'static))
        }
    }

    fn link(text: &'static str, source: Option<Link>, prints: bool) -> Link {
        Link {
            text,
            source: source.map(Box::new),
            prints,
        }
    }

    /// The causes a library leaves out are appended, down to the first dependency's error, whose
    /// own text ends the message: the cause it prints is not repeated.
    #[test]
    fn the_causes_end_at_the_first_dependency() {
        let dependency = link("bad base64", Some(link("at byte 3", None, false)), true);
        let error = link(
            "the CA",
            Some(link("cannot parse a certificate", Some(dependency), false)),
            false,
        );
        let leaves_cause =
            |e: &(dyn Error + 'static)| e.downcast_ref::<Link>().is_some_and(|link| !link.prints);
        assert_eq!(
            causes_while(&error, leaves_cause),
            "the CA: cannot parse a certificate: bad base64: at byte 3"
        );
        assert_eq!(causes_while(&error, |_| false), "the CA");
    }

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

    /// A program that cannot be read names the file and the system's complaint.
    #[test]
    fn the_causes_of_a_pack_are_shown() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("missing");
        let error = hivevm_archive::pack::tar_gz(&missing, "agent", &dir.path().join("out"))
            .expect_err("nothing to pack");
        let cause = error.source().expect("the system's error");
        assert_eq!(
            with_causes(&error),
            format!("cannot read {}: {cause}", missing.display())
        );
    }
}
