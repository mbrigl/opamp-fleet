//! What a client reads of an HTTP response, behind the `response` feature
//! (DEV-nine-crates-transport-apart §29).

use std::time::Duration;

/// A `Retry-After` value in delta-seconds, the form a server that throttles sends; an HTTP date or
/// anything else unparsable is `None`, and the caller falls back to its own wait.
///
/// A client's drivers read the header with it, and so may an application that asks the same
/// server for something else — a package download, say.
#[must_use]
pub fn retry_after_seconds(value: &str) -> Option<Duration> {
    value.trim().parse::<u64>().ok().map(Duration::from_secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Delta-seconds are read, surrounding blanks and all; an HTTP date, a negative or a fraction
    /// is not, and the caller falls back to its own wait.
    #[test]
    fn retry_after_is_read_in_delta_seconds_only() {
        assert_eq!(retry_after_seconds("0"), Some(Duration::ZERO));
        assert_eq!(retry_after_seconds(" 30 "), Some(Duration::from_secs(30)));
        for unreadable in ["Wed, 21 Oct 2015 07:28:00 GMT", "-1", "1.5", "soon", ""] {
            assert_eq!(retry_after_seconds(unreadable), None, "{unreadable:?}");
        }
    }
}
