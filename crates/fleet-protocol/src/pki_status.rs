//! What `pki status` says of a certificate's end (OPS-operator-program-fleetctl §6, §21 and §22):
//! how many days ahead an end is announced, the line each certificate is listed in, and the exit
//! code of the command. The rule of an end and its reading are `hivevm_pki::ending`'s; the program
//! reads the file and hands in the time, so this reads no clock.

use std::path::PathBuf;

use hivevm_pki::ending::{End, Standing};
use time::OffsetDateTime;

/// How far ahead an end is announced, in days — or, for a certificate whose whole life is shorter
/// than three times this, the last third of its life.
pub const WARN_DAYS: i64 = 30;

/// When one certificate of a file ends, as `pki status` lists it and the running Server watches
/// it.
#[derive(Debug, Clone)]
pub struct Ending {
    /// The file the certificate was read from.
    pub file: PathBuf,
    /// Its end.
    pub end: End,
}

impl Ending {
    /// Where this end stands at `now`, announced [`WARN_DAYS`] ahead.
    #[must_use]
    pub fn standing(&self, now: OffsetDateTime) -> Standing {
        self.end.standing(now, WARN_DAYS)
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
            self.end.days_left(now),
            self.end.not_after.date(),
            self.end.serial,
            self.end.subject,
            self.file.display()
        )
    }
}

/// The exit code of a `pki status` command (OPS-operator-program-fleetctl §22): `0` when nothing is
/// ending, `1` when something is, `2` when something has ended.
#[must_use]
pub fn exit_code(standings: impl IntoIterator<Item = Standing>) -> i32 {
    standings
        .into_iter()
        .map(|standing| match standing {
            Standing::Fine => 0,
            Standing::Ending => 1,
            Standing::Ended => 2,
        })
        .max()
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fixed certificate, valid from 2026-01-01 to 2036-01-01, read from the file the example
    /// names.
    fn example() -> Ending {
        let der =
            crate::test_support::der_of(include_str!("../examples/bootstrap-certificate.pem"));
        Ending {
            file: PathBuf::from("bootstrap-certificate.pem"),
            end: End::read(&der).expect("the fixed certificate"),
        }
    }

    fn at(unix: i64) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(unix).expect("a time")
    }

    /// The line of the fixed certificate at 2035-12-20, twelve days before its end, is the
    /// example, byte for byte (DEV-libraries-packaged-before-published §16).
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn the_fixed_certificate_s_line_is_the_example() {
        assert_eq!(
            example().line(at(2_081_721_600)),
            include_str!("../examples/pki-status-line.txt")
        );
    }

    /// Valid, ending and ended are said in their column, and the command exits by the worst end.
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn a_certificate_s_end_is_read_and_put_in_one_line() {
        let ending = example();
        let (fine, soon, ended) = (at(1_893_456_000), at(2_081_721_600), at(2_082_931_200));
        // Raw, as the column holds a run of spaces
        // (`crates/fleet-protocol/tests/string_literals.rs`).
        assert!(ending.line(fine).starts_with(r"ok        2191 days  "));
        assert!(ending.line(soon).starts_with("ENDS SOON 12 days  "));
        // Raw, as the column holds a run of spaces
        // (`crates/fleet-protocol/tests/string_literals.rs`).
        assert!(ending.line(ended).starts_with(r"ENDED     -2 days  "));
        assert_eq!(exit_code([ending.standing(fine)]), 0);
        assert_eq!(exit_code([fine, soon].map(|now| ending.standing(now))), 1);
        assert_eq!(exit_code([soon, ended].map(|now| ending.standing(now))), 2);
        assert_eq!(exit_code([]), 0);
    }
}
