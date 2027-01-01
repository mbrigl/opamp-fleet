//! The spellings of an operating system and an architecture that mean one canonical `os.type` /
//! `host.arch` value of the OpenTelemetry semantic conventions.
//!
//! The canonical tokens are the semantic conventions'; the alias table is a leniency, so that a
//! release file name and what a program reports of its host meet. Whoever writes a platform and
//! whoever matches against it read the same table, because they are two halves of one comparison.

// The platform vocabulary of PKG-signed-packages-and-delivery §6, generic and so in a `hivevm-`
// library (DEV-libraries-packaged-before-published §4).

use std::fmt;

/// Spellings of an operating system that mean a canonical `os.type` value.
///
/// Deliberately short: it exists for what a program does **not** control — an older release file
/// name, a foreign build system, a reporter that predates the convention — not as a general
/// vocabulary.
const OS_ALIASES: &[(&str, &str)] = &[
    ("macos", "darwin"),
    ("osx", "darwin"),
    ("win", "windows"),
    ("win32", "windows"),
    ("win64", "windows"),
];

/// Spellings of an architecture that mean a canonical `host.arch` value. Rust's own
/// `std::env::consts::ARCH` is among them, which is why a program reporting its platform reads the
/// same table its platform is matched against.
const ARCH_ALIASES: &[(&str, &str)] = &[
    ("x86_64", "amd64"),
    ("x86-64", "amd64"),
    ("x64", "amd64"),
    ("aarch64", "arm64"),
    // A 32-bit ARM build: what Go and Rust call it, and what a Collector release names it.
    // `armv6` is not folded, since an `armv7` build does not run on an ARMv6 host.
    ("arm", "arm32"),
    ("armv7", "arm32"),
];

/// The canonical `os.type` for a spelling of it — the input unchanged when the table has never
/// heard of it.
///
/// One table for both halves of one comparison: a program writes this value into its `os.type`
/// attribute and another matches an artifact's platform against it. Two tables that disagreed
/// would not fail — they would offer a host the wrong binary, or none, and say nothing.
#[must_use]
pub fn canonical_os(raw: &str) -> &str {
    canonical(raw, OS_ALIASES)
}

/// The canonical `host.arch` for a spelling of it — the input unchanged when the table has never
/// heard of it. See [`canonical_os`] for why this is shared.
#[must_use]
pub fn canonical_arch(raw: &str) -> &str {
    canonical(raw, ARCH_ALIASES)
}

/// The canonical `os.type` token for a spelling of it: trimmed, lower-cased, folded by the alias
/// table.
///
/// # Errors
/// Returns a [`TokenError`] when the token is empty, longer than 16 characters, or carries anything
/// but lowercase letters, digits, and `_`.
pub fn os_token(raw: &str) -> Result<String, TokenError> {
    token(raw, Part::Os, canonical_os)
}

/// The canonical `host.arch` token for a spelling of it. See [`os_token`].
///
/// # Errors
/// As [`os_token`].
pub fn arch_token(raw: &str) -> Result<String, TokenError> {
    token(raw, Part::Arch, canonical_arch)
}

/// Which half of a platform a token is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The operating system, `os.type`.
    Os,
    /// The architecture, `host.arch`.
    Arch,
}

impl fmt::Display for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Part::Os => "os",
            Part::Arch => "arch",
        })
    }
}

/// Why a token is refused. The token is the one handed in, before it was trimmed or folded.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TokenError {
    /// The folded token is empty or longer than 16 characters.
    #[error("{part} {raw:?} must be 1–16 characters")]
    Length { part: Part, raw: String },
    /// The folded token holds another character than a lowercase letter, a digit or `_`.
    #[error("{part} {raw:?} may hold only lowercase letters, digits, and '_'")]
    Characters { part: Part, raw: String },
}

/// Unknown tokens are not refused, only checked for shape: what is refused is a token that could
/// not be half of a file name.
// A Server stores an entry under it, and the Server and the operator tool both read this rule, so
// an artifact the tool fetches is one the Server takes (PKG-signed-packages-and-delivery §6).
fn token(raw: &str, part: Part, canonicalise: fn(&str) -> &str) -> Result<String, TokenError> {
    let lowered = raw.trim().to_ascii_lowercase();
    let canonical = canonicalise(&lowered).to_string();
    if canonical.is_empty() || canonical.len() > 16 {
        return Err(TokenError::Length {
            part,
            raw: raw.to_string(),
        });
    }
    if !canonical
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return Err(TokenError::Characters {
            part,
            raw: raw.to_string(),
        });
    }
    Ok(canonical)
}

/// Unknown tokens pass through rather than being refused: a host may run a system this table has
/// never heard of, and serving it under its own name is a better failure than not serving it.
fn canonical<'a>(raw: &'a str, aliases: &[(&'static str, &'static str)]) -> &'a str {
    aliases
        .iter()
        .find(|(from, _)| from.eq_ignore_ascii_case(raw))
        .map_or(raw, |(_, to)| *to)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pairs both ends depend on agreeing: the Client writes the left, the Server matches an
    /// artifact's platform against the right (PKG-signed-packages-and-delivery).
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn folds_the_spellings_this_project_does_not_control() {
        assert_eq!(canonical_os("macos"), "darwin");
        assert_eq!(canonical_os("osx"), "darwin");
        for win in ["win", "win32", "win64"] {
            assert_eq!(canonical_os(win), "windows");
        }
        assert_eq!(canonical_arch("x86_64"), "amd64");
        assert_eq!(canonical_arch("x86-64"), "amd64");
        assert_eq!(canonical_arch("x64"), "amd64");
        assert_eq!(canonical_arch("aarch64"), "arm64");
    }

    /// Rust names the host one way and the semantic conventions another, and this is the table that
    /// bridges them — so what a Client compiled by rustc reports is a token the Server knows.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn what_rust_calls_this_machine_folds_onto_a_canonical_token() {
        assert_eq!(
            canonical_os(std::env::consts::OS),
            canonical_os(canonical_os(std::env::consts::OS)),
            "canonicalising twice is canonicalising once"
        );
        assert_eq!(
            canonical_arch("x86_64"),
            canonical_arch("amd64"),
            "rustc's spelling and the convention's are one machine"
        );
        assert_eq!(canonical_os("macos"), canonical_os("darwin"));
    }

    /// A token is trimmed, lower-cased and folded, and one that cannot be half of a file name is
    /// refused (PKG-signed-packages-and-delivery §6).
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_token_is_folded_and_held_to_its_shape() {
        assert_eq!(os_token(" MacOS ").as_deref(), Ok("darwin"));
        assert_eq!(arch_token("X86_64").as_deref(), Ok("amd64"));
        assert_eq!(arch_token("s390x").as_deref(), Ok("s390x"));
        for bad in ["", "arm-v7", "a/b", "seventeen_letters"] {
            assert!(arch_token(bad).is_err(), "{bad:?}");
        }
    }

    /// A system the table has never heard of is served under its own name rather than refused: a
    /// fleet may run one, and offering it nothing would be the worse failure.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn an_unknown_token_passes_through_unchanged() {
        assert_eq!(canonical_os("plan9"), "plan9");
        assert_eq!(canonical_arch("riscv64"), "riscv64");
        assert_eq!(canonical_os(""), "");
        // Already canonical stays put — the table never folds a token onto another canonical one.
        for os in ["linux", "darwin", "windows"] {
            assert_eq!(canonical_os(os), os);
        }
        for arch in ["amd64", "arm64", "arm32"] {
            assert_eq!(canonical_arch(arch), arch);
        }
    }

    /// A refused token is the library's own error, and its message names the part and the token as
    /// it was handed in. A token is trimmed, lowered and folded before its shape is judged, so
    /// `Linux` passes.
    /// Verifies: DEV-libraries-packaged-before-published
    #[test]
    fn a_refused_token_is_the_librarys_error() {
        assert_eq!(
            arch_token("a/b"),
            Err(TokenError::Characters {
                part: Part::Arch,
                raw: "a/b".to_string()
            })
        );
        assert_eq!(
            os_token(" ").unwrap_err().to_string(),
            "os \" \" must be 1–16 characters"
        );
        assert_eq!(
            arch_token("arm-v7").unwrap_err().to_string(),
            "arch \"arm-v7\" may hold only lowercase letters, digits, and '_'"
        );
        assert_eq!(os_token("Linux").as_deref(), Ok("linux"));
    }

    /// A Collector release names its 32-bit ARM build `armv7`, an Agent reports `arm`, and the
    /// semantic conventions say `arm32`: all three meet there, so the build is offered to the host
    /// it runs on. `armv6` keeps its own token (PKG-signed-packages-and-delivery §6).
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_32_bit_arm_build_is_spelled_arm32() {
        assert_eq!(arch_token("armv7").as_deref(), Ok("arm32"));
        assert_eq!(arch_token("arm").as_deref(), Ok("arm32"));
        assert_eq!(arch_token("ARMv7").as_deref(), Ok("arm32"));
        assert_eq!(arch_token("armv6").as_deref(), Ok("armv6"));
    }
}
