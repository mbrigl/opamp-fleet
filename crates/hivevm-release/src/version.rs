//! A version string taken apart, held to Semantic Versioning 2.0.0, and ordered by it.
//!
//! Three questions get asked of a version such as `1.2.3`, `1.2.3+a1b2c3d` or `1.2.3-dev+a1b2c3d`,
//! and they do not want the same answer:
//!
//! - *Which release is this?* — the base and, when present, the pre-release. A `-dev` build is not
//!   the release it is heading for, so the marker belongs to the answer.
//! - *Which build is this?* — the whole string, build metadata included.
//! - *What goes in a column headed "Version"?* — the first answer; the second belongs on hover.
//!
//! [`identity`] is the first answer. The build metadata is dropped from it because SemVer itself
//! says metadata is ignored when versions are compared, and because a commit hash is the one part
//! a person neither knows nor types.

// The grammar of OPS-each-program-stamps-its-version §9 and §10, generic and so in a `hivevm-`
// library (DEV-libraries-packaged-before-published §4). The Client writes these strings and the
// Servers
// display them, so one implementation keeps them from drifting.

/// A version string taken apart. Borrowed from the input — nothing here allocates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Version<'a> {
    /// `MAJOR.MINOR.PATCH`, always three numeric components.
    pub base: &'a str,
    /// The pre-release without its `-`, e.g. `dev`; `None` when the version is a release.
    pub prerelease: Option<&'a str>,
    /// The build metadata without its `+`, e.g. the commit short-hash; `None` when absent.
    pub build: Option<&'a str>,
    /// The input up to the build metadata — what [`identity`](Version::identity) returns. Private
    /// so that the only way to hold a `Version` is to have parsed one.
    identity: &'a str,
}

impl<'a> Version<'a> {
    /// What identifies the release: the base, plus the pre-release when there is one.
    ///
    /// A slice of the input rather than a rebuilt string, so it cannot differ from what was parsed.
    #[must_use]
    pub fn identity(&self) -> &'a str {
        self.identity
    }
}

/// Splits a version string into base, pre-release, and build metadata.
///
/// Returns `None` when the string does not begin with three dot-separated numeric components —
/// which is a refusal, not a fallback: a value that is not a version cannot be compared to one.
/// Leading zeros are rejected the way SemVer rejects them, so `01.2.3` is not a version.
///
/// The pre-release and build metadata are held to the SemVer character set — dot-separated,
/// non-empty identifiers of `[0-9A-Za-z-]`. That is not pedantry: a program may join a version to a
/// directory, so a value carrying `/`, `\`, or a bare `..` is both not a version *and* a
/// path-traversal waiting to happen. Refusing it here is the gate a caller can trust.
#[must_use]
pub fn parse(raw: &str) -> Option<Version<'_>> {
    let (without_build, build) = match raw.split_once('+') {
        Some((left, right)) if !right.is_empty() => (left, Some(right)),
        Some(_) => return None, // a trailing `+` with nothing after it
        None => (raw, None),
    };
    let (base, prerelease) = match without_build.split_once('-') {
        Some((left, right)) if !right.is_empty() => (left, Some(right)),
        Some(_) => return None, // a trailing `-` with nothing after it
        None => (without_build, None),
    };

    let mut components = base.split('.');
    for _ in 0..3 {
        let component = components.next()?;
        if component.is_empty() || !component.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        if component.len() > 1 && component.starts_with('0') {
            return None;
        }
    }
    if components.next().is_some() {
        return None;
    }

    if prerelease.is_some_and(|pre| !is_dot_identifiers(pre))
        || build.is_some_and(|meta| !is_dot_identifiers(meta))
    {
        return None;
    }

    Some(Version {
        base,
        prerelease,
        build,
        identity: without_build,
    })
}

/// Whether `field` is one or more dot-separated, non-empty SemVer identifiers — each drawn only
/// from ASCII letters, digits, and `-`. A `/`, `\`, `.`-only, or empty identifier fails, which is
/// what keeps a parsed version from ever naming a path outside its layout.
fn is_dot_identifiers(field: &str) -> bool {
    field
        .split('.')
        .all(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

/// The longest version [`is_semver`] takes.
// The bound a Package's identity tokens carry (PKG-versions-high-water-mark-floor §1), so a version
// that passes here also fits a Package.
pub const MAX_SEMVER_LEN: usize = 64;

/// Whether `raw` is a SemVer 2.0.0 version of at most [`MAX_SEMVER_LEN`] characters.
///
/// [`parse`] already holds the core and both identifier sets to SemVer. The one rule it does not
/// check is added here: a numeric pre-release identifier has no leading zero (SemVer 2.0.0 §9).
// The one predicate every end asks of a Package version (PKG-versions-high-water-mark-floor §2).
// `parse` keeps its shape, because OPS-each-program-stamps-its-version §9 defines it.
#[must_use]
pub fn is_semver(raw: &str) -> bool {
    let leading_zero =
        |id: &str| id.len() > 1 && id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit());
    raw.len() <= MAX_SEMVER_LEN
        && parse(raw).is_some_and(|version| {
            version
                .prerelease
                .is_none_or(|pre| !pre.split('.').any(leading_zero))
        })
}

/// Another project's number written as SemVer: fewer than three numeric components are completed
/// with `.0` (`1.19` becomes `1.19.0`), and a leading zero is dropped from a numeric component
/// (`24.04.1` becomes `24.4.1`). Both keep the number's own order. A pre-release or build suffix is
/// carried as it is. `None` when the number cannot be written so.
// The way a Package is numbered (PKG-versions-high-water-mark-floor §6): the operator tool's
// `package fetch` names a Package by it, and a kind whose program prints such a number reports its
// version by it, so the two agree.
#[must_use]
pub fn written_as_semver(upstream: &str) -> Option<String> {
    let split = upstream.find(['-', '+']).unwrap_or(upstream.len());
    let (core, rest) = upstream.split_at(split);
    let components: Vec<&str> = core.split('.').collect();
    let numeric = |c: &&str| !c.is_empty() && c.bytes().all(|b| b.is_ascii_digit());
    (components.len() <= 3 && components.iter().all(numeric))
        .then(|| {
            let mut parts: Vec<&str> = components
                .iter()
                .map(|c| match c.trim_start_matches('0') {
                    "" => "0",
                    trimmed => trimmed,
                })
                .collect();
            parts.resize(3, "0");
            format!("{}{rest}", parts.join("."))
        })
        .filter(|version| is_semver(version))
}

/// The identifying part of a version string — everything except the build metadata — or `None`
/// when the value is not a version.
// OPS-each-program-stamps-its-version §10.
///
/// `1.2.3+a1b2c3d` yields `1.2.3`; `1.2.3-dev+a1b2c3d` yields `1.2.3-dev`.
#[must_use]
pub fn identity(raw: &str) -> Option<&str> {
    parse(raw).map(|v| v.identity())
}

/// Whether two version strings name the same release, ignoring which build produced each.
///
/// `false` when either side is not a version, so a check built on it fails closed.
// The self-update probe compares by it (OPS-each-program-stamps-its-version §10).
#[must_use]
pub fn same_release(a: &str, b: &str) -> bool {
    match (identity(a), identity(b)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Orders two versions by SemVer precedence (SemVer §11): the numeric base first, then the
/// pre-release rules — a pre-release has lower precedence than the release it heads for, and
/// pre-release identifiers compare field by field. Build metadata is ignored (SemVer §10), so two
/// builds of the same release compare `Equal`.
///
/// `None` when either side is not a version: a value that cannot be ordered is no newer and no
/// older than another.
// The self-update's refusal of a downgrade relies on this (CLT-self-update-one-lifecycle): a value
// it cannot order is one it must not install over what is running.
#[must_use]
pub fn precedence(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    Some(compare(&parse(a)?, &parse(b)?))
}

fn compare(a: &Version, b: &Version) -> std::cmp::Ordering {
    use std::cmp::Ordering;

    // The base is three numeric identifiers; parse() already proved each is digits with no leading
    // zero, so "longer is larger, equal length compares lexically" orders them without parsing into
    // an integer that a pathologically long component could overflow.
    for (x, y) in a.base.split('.').zip(b.base.split('.')) {
        match cmp_numeric(x, y) {
            Ordering::Equal => {}
            other => return other,
        }
    }
    match (a.prerelease, b.prerelease) {
        (None, None) => Ordering::Equal,
        // A release outranks any pre-release of the same base (1.0.0 > 1.0.0-rc.1).
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => compare_prerelease(x, y),
    }
}

fn compare_prerelease(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;

    let (mut ai, mut bi) = (a.split('.'), b.split('.'));
    loop {
        return match (ai.next(), bi.next()) {
            (None, None) => Ordering::Equal,
            // Fewer fields loses when all the shared ones are equal (rc < rc.1).
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (Some(x), Some(y)) => match compare_identifier(x, y) {
                Ordering::Equal => continue,
                other => other,
            },
        };
    }
}

/// One pre-release identifier: numeric ones compare numerically and rank below alphanumeric ones;
/// alphanumeric ones compare in ASCII order (SemVer §11.4).
fn compare_identifier(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;

    match (is_numeric(a), is_numeric(b)) {
        (true, true) => cmp_numeric(a, b),
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => a.cmp(b),
    }
}

fn is_numeric(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())
}

/// Two digit strings with no leading zeros: the longer is the larger, and equal lengths compare
/// lexically — a numeric compare that cannot overflow.
fn cmp_numeric(a: &str, b: &str) -> std::cmp::Ordering {
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Verifies: OPS-each-program-stamps-its-version
    #[test]
    fn takes_apart_the_shapes_this_project_produces() {
        let release = parse("1.2.3").expect("a release");
        assert_eq!(release.base, "1.2.3");
        assert_eq!(release.prerelease, None);
        assert_eq!(release.build, None);
        assert_eq!(release.identity(), "1.2.3");

        let tagged = parse("1.2.3+a1b2c3d").expect("a release build");
        assert_eq!(tagged.build, Some("a1b2c3d"));
        assert_eq!(tagged.identity(), "1.2.3");

        let dev = parse("0.1.1-dev+799e36a").expect("a development build");
        assert_eq!(dev.base, "0.1.1");
        assert_eq!(dev.prerelease, Some("dev"));
        assert_eq!(dev.build, Some("799e36a"));
        assert_eq!(dev.identity(), "0.1.1-dev");
    }

    /// What prompted OPS-cargo-decides-product-version, now OPS-each-program-stamps-its-version: a
    /// package uploaded as the release number against a binary that reports the commit it was built
    /// from.
    // Verifies: OPS-each-program-stamps-its-version
    #[test]
    fn a_release_matches_the_build_that_carries_it() {
        assert!(same_release("0.1.1", "0.1.1+799e36a"));
        assert!(same_release("0.1.1+799e36a", "0.1.1"));
        // Two builds of the same release are the same release; which bytes arrived is the content
        // hash's question, not this one.
        assert!(same_release("0.1.1+799e36a", "0.1.1+deadbee"));
    }

    /// SemVer precedence (§11), the ordering the self-update's anti-downgrade check reads.
    // Verifies: OPS-each-program-stamps-its-version
    #[test]
    fn precedence_orders_versions_by_semver_rules() {
        use std::cmp::Ordering;

        // Numeric base, component by component.
        assert_eq!(precedence("1.0.0", "2.0.0"), Some(Ordering::Less));
        assert_eq!(precedence("1.2.0", "1.10.0"), Some(Ordering::Less));
        assert_eq!(precedence("1.0.10", "1.0.2"), Some(Ordering::Greater));
        assert_eq!(precedence("1.2.3", "1.2.3"), Some(Ordering::Equal));

        // Build metadata is ignored: two builds of a release are equal.
        assert_eq!(
            precedence("1.2.3+aaaaaaa", "1.2.3+bbbbbbb"),
            Some(Ordering::Equal)
        );

        // A pre-release ranks below the release it heads for, and pre-releases order field by
        // field.
        assert_eq!(precedence("1.0.0-rc.1", "1.0.0"), Some(Ordering::Less));
        assert_eq!(
            precedence("1.0.0-alpha", "1.0.0-beta"),
            Some(Ordering::Less)
        );
        assert_eq!(precedence("1.0.0-rc", "1.0.0-rc.1"), Some(Ordering::Less));
        assert_eq!(
            precedence("1.0.0-alpha.2", "1.0.0-alpha.10"),
            Some(Ordering::Less)
        );
        assert_eq!(precedence("1.0.0-2", "1.0.0-alpha"), Some(Ordering::Less));

        // A value that is not a version cannot be ordered.
        assert_eq!(precedence("1.0.0", "latest"), None);
        assert_eq!(precedence("", "1.0.0"), None);
    }

    /// The distinction the pre-release exists for (OPS-each-program-stamps-its-version), kept at
    /// the
    /// gate that can enforce it.
    // Verifies: OPS-each-program-stamps-its-version
    #[test]
    fn a_development_build_is_not_the_release_it_heads_for() {
        assert!(!same_release("0.1.1", "0.1.1-dev+799e36a"));
        assert!(!same_release("0.1.1-dev", "0.1.1"));
        assert!(same_release("0.1.1-dev+799e36a", "0.1.1-dev+deadbee"));
    }

    // Verifies: OPS-each-program-stamps-its-version
    #[test]
    fn different_releases_never_match() {
        assert!(!same_release("0.1.1", "0.1.2"));
        assert!(!same_release("1.0.0", "0.1.0"));
    }

    /// A Server, or a program reporting about itself, can send values that are not versions at
    /// all. This parser says so rather than guessing.
    // Verifies: OPS-each-program-stamps-its-version
    #[test]
    fn what_is_not_a_version_is_refused() {
        for not_a_version in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "v1.2.3",
            "1.2.x",
            "latest",
            "1.2.-3",
            "1.2.3-",
            "1.2.3+",
            " 1.2.3",
            "1.2.3 799e36a", // the `+` a query string turned into a space
        ] {
            assert!(parse(not_a_version).is_none(), "{not_a_version:?} parsed");
            assert!(identity(not_a_version).is_none(), "{not_a_version:?}");
        }
        // And a comparison against one is false rather than an accident.
        assert!(!same_release("0.1.1", "0.1.1 799e36a"));
        assert!(!same_release("latest", "latest"));
    }

    /// The self-update turns this string into a directory name
    /// (CLT-service-accounts-sysusers-network), so a pre-release or
    /// build metadata that smuggles a path separator or `..` is not a version. Parsing it away is
    /// the gate that stops a crafted Server offer from escaping `versions/`.
    // Verifies: OPS-each-program-stamps-its-version
    #[test]
    fn a_version_that_would_escape_a_path_is_refused() {
        for traversal in [
            "1.0.0+../../../evil",
            "1.0.0-../x",
            "1.0.0+a/b",
            r"1.0.0+a\b",
            "1.0.0+..",
            "1.0.0-.",
            "1.0.0+a..b",
            "1.0.0+a.",
        ] {
            assert!(
                parse(traversal).is_none(),
                "{traversal:?} parsed as a version"
            );
            assert!(identity(traversal).is_none(), "{traversal:?}");
        }
        // The shapes this project actually produces still parse — the tightening rejects only what
        // was never a valid identifier to begin with.
        assert!(parse("1.2.3+a1b2c3d").is_some());
        assert!(parse("0.1.1-dev+799e36a").is_some());
        assert!(parse("1.2.3-rc.1+build.7").is_some());
    }

    /// An upstream number is written as SemVer in its own order: completed with `.0`, a leading
    /// zero dropped, a suffix carried, and a number that cannot be written so refused
    /// (PKG-versions-high-water-mark-floor §6).
    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn an_upstream_number_is_written_as_semver_in_its_own_order() {
        assert_eq!(written_as_semver("1.19").as_deref(), Some("1.19.0"));
        assert_eq!(written_as_semver("24.04.1").as_deref(), Some("24.4.1"));
        assert_eq!(written_as_semver("2").as_deref(), Some("2.0.0"));
        assert_eq!(
            written_as_semver("1.19-rc.1").as_deref(),
            Some("1.19.0-rc.1")
        );
        assert_eq!(written_as_semver("0.158.0").as_deref(), Some("0.158.0"));
        for unwritable in ["nightly", "1.2.3.4", "1.x", "", "1.0.0-01", "v1.2.3"] {
            assert_eq!(written_as_semver(unwritable), None, "{unwritable:?}");
        }
    }

    /// The one predicate every end asks of a Package version
    /// (PKG-versions-high-water-mark-floor §2).
    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn a_package_version_is_semver() {
        for semver in ["1.2.3", "1.19.0", "1.2.3-rc.1+abc", "0.110.0", "1.0.0-0"] {
            assert!(is_semver(semver), "{semver:?} refused");
        }
        let longest = format!("1.0.0-{}", "a".repeat(58));
        assert_eq!(longest.len(), 64);
        assert!(is_semver(&longest), "64 characters refused");
        let too_long = format!("{longest}a");
        for not_semver in [
            "1.19",
            "24.04.1",
            "v1.2.3",
            "1.0.0-01",
            "nightly",
            too_long.as_str(),
            "",
        ] {
            assert!(!is_semver(not_semver), "{not_semver:?} taken");
        }
    }

    /// SemVer rejects leading zeros, and so does the version `build.rs` produces.
    // Verifies: OPS-each-program-stamps-its-version
    #[test]
    fn leading_zeros_are_not_a_version() {
        assert!(parse("01.2.3").is_none());
        assert!(parse("1.02.3").is_none());
        assert!(parse("0.1.1").is_some(), "a bare zero component is fine");
    }
}
