//! When a certificate counts as ending: one rule, plain date arithmetic on Unix seconds, and the
//! reading of a certificate's end with `x509-parser`. How many days ahead an end is announced is
//! the caller's to hand in.
//!
//! Built only with the feature `ending`.

// OPS-operator-program-fleetctl §21, DEV-libraries-packaged-before-published §4.

use time::OffsetDateTime;
use x509_parser::prelude::{FromDer as _, X509Certificate};

use crate::Error;

const DAY: i64 = 86_400;

/// Where an end stands against a moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// More left than the warning reaches.
    Fine,
    /// Ends within the warning's days, or within the last third of a shorter life.
    Ending,
    /// Has ended.
    Ended,
}

/// Where a certificate valid from `not_before` to `not_after` stands at `now`, all in Unix
/// seconds, when its end is announced `warn_days` ahead, or, for a certificate whose whole life is
/// shorter than three times that, in the last third of its life.
#[must_use]
pub fn standing(not_before: i64, not_after: i64, now: i64, warn_days: i64) -> Standing {
    let warning = warn_days
        .saturating_mul(DAY)
        .min(not_after.saturating_sub(not_before) / 3);
    if not_after <= now {
        Standing::Ended
    } else if not_after - now <= warning {
        Standing::Ending
    } else {
        Standing::Fine
    }
}

/// When one certificate ends: its subject and serial, which name it, and its validity.
#[derive(Debug, Clone)]
pub struct End {
    /// The subject, as `x509-parser` writes a name.
    pub subject: String,
    /// The serial, lowercase hex as it is encoded.
    pub serial: String,
    /// The start of its validity.
    pub not_before: OffsetDateTime,
    /// The end of its validity.
    pub not_after: OffsetDateTime,
}

impl End {
    /// The end of the certificate `der`.
    ///
    /// # Errors
    /// Returns [`Error::EndUnparsed`] when the certificate does not parse.
    pub fn read(der: &[u8]) -> Result<Self, Error> {
        let (_, cert) = X509Certificate::from_der(der).map_err(Error::EndUnparsed)?;
        Ok(End {
            subject: cert.subject().to_string(),
            serial: hex::encode(cert.raw_serial()),
            not_before: cert.validity().not_before.to_datetime(),
            not_after: cert.validity().not_after.to_datetime(),
        })
    }

    /// Where this end stands at `now`, announced `warn_days` ahead, by the rule of [`standing`].
    #[must_use]
    pub fn standing(&self, now: OffsetDateTime, warn_days: i64) -> Standing {
        standing(
            self.not_before.unix_timestamp(),
            self.not_after.unix_timestamp(),
            now.unix_timestamp(),
            warn_days,
        )
    }

    /// Whole days left at `now`, negative once ended.
    #[must_use]
    pub fn days_left(&self, now: OffsetDateTime) -> i64 {
        (self.not_after - now).whole_days()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn lived(lived: i64, left: i64) -> Standing {
        standing(NOW - lived * DAY, NOW + left * DAY, NOW, 30)
    }

    /// Thirty days ahead, or the last third of a shorter life.
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn thirty_days_ahead_or_the_last_third_of_a_shorter_life() {
        assert_eq!(lived(0, 400), Standing::Fine);
        assert_eq!(lived(380, 20), Standing::Ending);
        assert_eq!(lived(30, -1), Standing::Ended);
        // A fresh 10-day certificate is not ending; its last third is.
        assert_eq!(lived(0, 10), Standing::Fine);
        assert_eq!(lived(7, 3), Standing::Ending);
        // The days are the caller's: seven days ahead, twenty days left is fine.
        assert_eq!(
            standing(NOW - 380 * DAY, NOW + 20 * DAY, NOW, 7),
            Standing::Fine
        );
    }

    /// A certificate's end is read with its subject and serial; one that does not parse is
    /// refused in the parser's words.
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn a_certificate_s_end_is_read() {
        use rcgen::{CertificateParams, DnType, KeyPair};
        let now = OffsetDateTime::now_utc()
            .replace_nanosecond(0)
            .expect("a whole second");
        let mut params = CertificateParams::default();
        params.distinguished_name.push(DnType::CommonName, "fleet");
        params.not_before = now - time::Duration::days(1);
        params.not_after = now + time::Duration::days(400);
        let key = KeyPair::generate().expect("key");
        let der = params.self_signed(&key).expect("sign").der().to_vec();
        let end = End::read(&der).expect("read");
        assert_eq!(end.subject, "CN=fleet");
        assert_eq!(end.days_left(now), 400);
        assert_eq!(end.standing(now, 30), Standing::Fine);
        assert_eq!(
            end.standing(now + time::Duration::days(390), 30),
            Standing::Ending
        );
        let error = End::read(b"not a certificate").expect_err("refused");
        assert!(matches!(error, Error::EndUnparsed(_)), "{error:?}");
        assert!(error.to_string().starts_with("Parsing Error: "), "{error}");
    }
}
