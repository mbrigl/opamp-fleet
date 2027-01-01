//! The route an artifact is downloaded on, and the range a broken download is resumed with.
//!
//! A Server offers each artifact as a path on [`ROUTE`], which a Client resolves against its own
//! endpoint, and a Gateway serves the same route to the hosts behind it. A download that broke off
//! asks for the bytes it lacks with [`range`]; the answer names them in its `Content-Range`, which
//! [`content_range`] writes and [`read_content_range`] reads.

// PKG-signed-packages-and-delivery, PKG-resume-bound-counts-waits §2 and §5
// (DEV-libraries-packaged-before-published §12).

/// The download route, as a router names it: an Agent type, a version, and the platform in the
/// query.
pub const ROUTE: &str = "/api/v1/packages/{agent_type}/{version}/file";

/// What every path on [`ROUTE`] begins with.
const PREFIX: &str = "/api/v1/packages/";

/// What the path of [`ROUTE`] ends with, before its query.
const FILE: &str = "/file";

/// The path on [`ROUTE`] an artifact of `agent_type` at `version` for `os` and `arch` is offered
/// on.
#[must_use]
pub fn path(agent_type: &str, version: &str, os: &str, arch: &str) -> String {
    format!("{PREFIX}{agent_type}/{version}{FILE}?os={os}&arch={arch}")
}

/// Whether `url` is a path on [`ROUTE`]: it begins with the route's prefix, and its path, before
/// any query, ends as the route does. An absolute URL is none.
#[must_use]
pub fn is_path(url: &str) -> bool {
    let path = url.split('?').next().unwrap_or_default();
    url.starts_with(PREFIX) && path.ends_with(FILE)
}

/// The `Range` a download that holds `offset` bytes asks for the rest with.
#[must_use]
pub fn range(offset: u64) -> String {
    format!("bytes={offset}-")
}

/// How a download route answers the `Range` headers of a request for an artifact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ranged {
    /// `200` and the whole artifact: no range, or a form other than `bytes=<n>-`.
    Whole,
    /// `206` and the bytes from this offset on.
    From(u64),
    /// `416`: the range starts at or past the end.
    PastTheEnd,
}

/// The answer to the `Range` header values of a request, for an artifact of `size` bytes. Only one
/// value of the form `bytes=<n>-`, at most 20 digits, asks for a range; any other form, several
/// values included, asks for the whole artifact.
#[must_use]
pub fn ranged<'a>(values: impl IntoIterator<Item = &'a [u8]>, size: u64) -> Ranged {
    let mut values = values.into_iter();
    let (Some(value), None) = (values.next(), values.next()) else {
        return Ranged::Whole;
    };
    let Some(digits) = value
        .strip_prefix(b"bytes=")
        .and_then(|rest| rest.strip_suffix(b"-"))
    else {
        return Ranged::Whole;
    };
    if digits.is_empty() || digits.len() > 20 || !digits.iter().all(u8::is_ascii_digit) {
        return Ranged::Whole;
    }
    let Some(start) = std::str::from_utf8(digits)
        .ok()
        .and_then(|digits| digits.parse::<u64>().ok())
    else {
        return Ranged::Whole;
    };
    if start >= size {
        Ranged::PastTheEnd
    } else {
        Ranged::From(start)
    }
}

/// The `Content-Range` of a `206` that carries an artifact of `size` bytes from `start` on, or of
/// a `416` when `start` is `None`.
#[must_use]
pub fn content_range(start: Option<u64>, size: u64) -> String {
    match start {
        Some(start) => format!("bytes {start}-{}/{size}", size.saturating_sub(1)),
        None => format!("bytes */{size}"),
    }
}

/// The start, the end and the total of a `206`'s `Content-Range`, `bytes <start>-<end>/<total>`,
/// digits only and `start <= end < total`; `None` for anything else.
#[must_use]
pub fn read_content_range(value: &str) -> Option<(u64, u64, u64)> {
    let (range, total) = value.strip_prefix("bytes ")?.split_once('/')?;
    let (start, end) = range.split_once('-')?;
    let number = |text: &str| {
        (!text.is_empty() && text.len() <= 20 && text.bytes().all(|b| b.is_ascii_digit()))
            .then(|| text.parse::<u64>().ok())
            .flatten()
    };
    let (start, end, total) = (number(start)?, number(end)?, number(total)?);
    (start <= end && end < total).then_some((start, end, total))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RANGE: &str = include_str!("../examples/range.txt");
    const CONTENT_RANGE: &str = include_str!("../examples/content-range.txt");

    /// The path of an artifact writes its example, and is a path on the route; an absolute URL, a
    /// path on another route and the route's prefix alone are none.
    /// Verifies: DEV-libraries-packaged-before-published, PKG-signed-packages-and-delivery
    #[test]
    fn the_path_writes_its_example_and_is_read_as_the_route() {
        let example = include_str!("../examples/download-path.txt");
        assert_eq!(path("otelcol", "1.2.3", "linux", "amd64"), example);
        assert!(is_path(example));
        assert!(is_path("/api/v1/packages/otelcol/1.2.3/file"));
        for other in [
            "https://fleet.example/api/v1/packages/otelcol/1.2.3/file",
            "/api/v1/packages/otelcol/1.2.3/entries/linux/amd64",
            "/api/v1/packages/",
            "/v1/packages/otelcol/1.2.3/file",
        ] {
            assert!(!is_path(other), "{other}");
        }
    }

    /// The range of a resumed download writes its example, and the route reads that example as
    /// the bytes from its offset on, past the end as such, and any other form as the whole.
    /// Verifies: DEV-libraries-packaged-before-published, PKG-resume-bound-counts-waits
    #[test]
    fn the_range_writes_its_example_and_reads_as_the_bytes_from_its_offset() {
        assert_eq!(range(100), RANGE);
        assert_eq!(ranged([RANGE.as_bytes()], 1000), Ranged::From(100));
        assert_eq!(ranged([RANGE.as_bytes()], 100), Ranged::PastTheEnd);
        for whole in [
            &[][..],
            &[&b"bytes=1-2"[..]],
            &[&b"bytes=-5"[..]],
            &[&b"bytes=1-"[..], &b"bytes=2-"[..]],
            &[&b"bytes=123456789012345678901-"[..]],
        ] {
            assert_eq!(
                ranged(whole.iter().copied(), 1000),
                Ranged::Whole,
                "{whole:?}"
            );
        }
    }

    /// The `Content-Range` of a `206` and of a `416` write their examples, and the first reads
    /// back as the range it names; one that does not hold together reads as none.
    /// Verifies: DEV-libraries-packaged-before-published, PKG-resume-bound-counts-waits
    #[test]
    fn the_content_range_writes_and_reads_its_example() {
        assert_eq!(content_range(Some(100), 1000), CONTENT_RANGE);
        assert_eq!(
            content_range(None, 1000),
            include_str!("../examples/content-range-past-the-end.txt")
        );
        assert_eq!(read_content_range(CONTENT_RANGE), Some((100, 999, 1000)));
        for broken in [
            "bytes */1000",
            "bytes 5-4/1000",
            "bytes 0-1000/1000",
            "bytes 0-+1/1000",
            "items 0-1/2",
        ] {
            assert_eq!(read_content_range(broken), None, "{broken}");
        }
    }
}
