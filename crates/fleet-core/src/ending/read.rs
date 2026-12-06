//! A certificate's end read with `x509-parser` and `time`
//! (OPS-operator-program-fleetctl §6): what the Server's and the operator
//! tool's `pki status` list, and what the running Server watches, read and put in words once.
//! Each program reads the file's certificates through `opamp::tls`; this module reads the end of
//! one. The Server reads every certificate of a file, each CA of a bundle included
//! (SEC-agent-plane-ml-dsa-chains §4).

use std::path::{Path, PathBuf};

use time::OffsetDateTime;
use x509_parser::prelude::{FromDer as _, X509Certificate};

use super::Standing;

/// When one certificate ends, as `pki status` lists it and the running Server watches it.
#[derive(Debug, Clone)]
pub struct Ending {
    pub file: PathBuf,
    pub subject: String,
    pub serial: String,
    pub not_before: OffsetDateTime,
    pub not_after: OffsetDateTime,
}

impl Ending {
    /// The end of the certificate `der`, read from `file`, which the error names.
    ///
    /// # Errors
    /// Returns the message to print when the certificate does not parse.
    pub fn read(file: &Path, der: &[u8]) -> Result<Self, String> {
        let (_, cert) = X509Certificate::from_der(der)
            .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        Ok(Ending {
            file: file.to_path_buf(),
            subject: cert.subject().to_string(),
            serial: hex::encode(cert.raw_serial()),
            not_before: cert.validity().not_before.to_datetime(),
            not_after: cert.validity().not_after.to_datetime(),
        })
    }

    /// Where this end stands at `now`, by the rule of [`standing`](super::standing).
    #[must_use]
    pub fn standing(&self, now: OffsetDateTime) -> Standing {
        super::standing(
            self.not_before.unix_timestamp(),
            self.not_after.unix_timestamp(),
            now.unix_timestamp(),
        )
    }

    /// Whole days left at `now`, negative once ended.
    #[must_use]
    pub fn days_left(&self, now: OffsetDateTime) -> i64 {
        (self.not_after - now).whole_days()
    }

    /// The line `pki status` prints for it: standing, days left, end, serial, subject and file.
    #[must_use]
    pub fn line(&self, now: OffsetDateTime) -> String {
        let standing = match self.standing(now) {
            Standing::Fine => "ok",
            Standing::Ending => "ENDS SOON",
            Standing::Ended => "ENDED",
        };
        format!(
            "{standing:9} {} days  {}  serial {}  {}  ({})",
            self.days_left(now),
            self.not_after.date(),
            self.serial,
            self.subject,
            self.file.display()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{CertificateParams, DnType, KeyPair};
    use time::Duration;

    fn certificate(now: OffsetDateTime, lived: i64, left: i64) -> Vec<u8> {
        let mut params = CertificateParams::default();
        params.distinguished_name.push(DnType::CommonName, "fleet");
        params.not_before = now - Duration::days(lived);
        params.not_after = now + Duration::days(left);
        let key = KeyPair::generate().expect("key");
        params.self_signed(&key).expect("sign").der().to_vec()
    }

    /// One reading of a certificate's end, and one line for it: what both `pki status` commands
    /// print over the same certificate. `now` is a whole second, as a certificate's times are,
    /// so the days left are the days the certificate was made to have.
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn a_certificate_s_end_is_read_and_put_in_one_line() {
        let now = OffsetDateTime::now_utc()
            .replace_nanosecond(0)
            .expect("a whole second");
        let file = Path::new("/etc/fleet/ca.pem");
        let fine = Ending::read(file, &certificate(now, 1, 400)).expect("read");
        assert_eq!(fine.subject, "CN=fleet");
        assert_eq!(fine.days_left(now), 400);
        let line = fine.line(now);
        // Raw, as the column holds a run of spaces (`crates/fleet-core/tests/string_literals.rs`).
        assert!(line.starts_with(r"ok        400 days  "), "{line}");
        assert!(
            line.ends_with(&format!("  CN=fleet  ({})", file.display())),
            "{line}"
        );
        assert!(line.contains(&format!("serial {}", fine.serial)), "{line}");

        let ending = Ending::read(file, &certificate(now, 380, 20)).expect("read");
        assert!(
            ending.line(now).starts_with("ENDS SOON 20 days  "),
            "{}",
            ending.line(now)
        );
        let ended = Ending::read(file, &certificate(now, 30, -2)).expect("read");
        // Raw, as the column holds a run of spaces (`crates/fleet-core/tests/string_literals.rs`).
        assert!(
            ended.line(now).starts_with(r"ENDED     -2 days  "),
            "{}",
            ended.line(now)
        );
        let exit = |endings: &[&Ending]| {
            super::super::exit_code(endings.iter().map(|ending| ending.standing(now)))
        };
        assert_eq!(exit(&[&fine, &ending]), 1);
        assert_eq!(exit(&[&fine, &ended]), 2);

        let error = Ending::read(file, b"not a certificate").expect_err("refused");
        assert!(
            error.starts_with("cannot read /etc/fleet/ca.pem: "),
            "{error}"
        );
    }
}
