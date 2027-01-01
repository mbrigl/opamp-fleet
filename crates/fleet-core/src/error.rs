//! A library's error as the programs print it: its message, then each cause the library leaves to
//! `source()`, down to the first error that is no library's. A library's error leaves its cause
//! out of its message (DEV-client-server-own-repositories §11), so a program that printed the
//! message
//! alone would drop the cause; a dependency's error ends the line with its own text, as the
//! libraries printed it before they left it out.

use std::error::Error;

/// `error`'s message followed by its causes, each after `": "`, for as long as `leaves_cause`
/// claims the error that holds the next one: a library's, whose message leaves its cause out. The
/// first cause it does not claim, a dependency's error, ends the message with its own text.
pub fn with_causes(
    error: &(dyn Error + 'static),
    leaves_cause: impl Fn(&(dyn Error + 'static)) -> bool,
) -> String {
    let mut message = error.to_string();
    let mut holder = error;
    while leaves_cause(holder) {
        let Some(cause) = holder.source() else {
            break;
        };
        message.push_str(": ");
        message.push_str(&cause.to_string());
        holder = cause;
    }
    message
}

/// Whether `error` is one of `hivevm-pki`'s that leaves its cause to `source()`: all but the
/// variants that are the parser's or the encoder's error itself, which print it as their own.
pub fn pki_leaves_cause(error: &(dyn Error + 'static)) -> bool {
    use hivevm_pki::pkcs12::OpenError;
    use hivevm_pki::Error as Pki;
    error
        .downcast_ref::<Pki>()
        .is_some_and(|e| !matches!(e, Pki::CaUnparsed(_) | Pki::EndUnparsed(_) | Pki::Name(_)))
        || error.is::<OpenError>()
}

/// `error`'s message with its causes, where `error` is one of `hivevm-pki`'s.
pub fn pki(error: &(dyn Error + 'static)) -> String {
    with_causes(error, pki_leaves_cause)
}

#[cfg(test)]
mod tests {
    use std::fmt;

    use super::*;

    /// An error of `text` with `source` as its cause, which it prints or leaves out by `prints`.
    #[derive(Debug)]
    struct Link {
        text: &'static str,
        source: Option<Box<Link>>,
        prints: bool,
    }

    impl fmt::Display for Link {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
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
            with_causes(&error, leaves_cause),
            "the CA: cannot parse a certificate: bad base64: at byte 3"
        );
        assert_eq!(with_causes(&error, |_| false), "the CA");
    }

    /// A pki error with a source shows it once, after its own message.
    #[test]
    fn a_pki_error_shows_its_cause() {
        let error = hivevm_pki::ml_dsa::PublicKey::from_hex("zz").expect_err("no hex");
        assert_eq!(
            pki(&error),
            format!("not valid hex: {}", error.source().expect("the cause"))
        );
    }
}
