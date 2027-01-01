//! What a program's build script stamps its version with: the number the caller hands in, and what
//! git says around it.
//!
//! - HEAD carries the tag `version/<base>`: a release build, `<base>+<hash>`.
//! - HEAD carries no `version/*` tag: a development build heading for that release,
//!   `<base>-dev+<hash>`.
//! - HEAD carries a `version/*` tag naming another version: the stamp fails, since the number and
//!   the tag disagree and neither wins.
//!
//! `<hash>` is the first 7 hex characters of HEAD's commit, so the same commit always reproduces
//! the byte-identical string. Nothing time-dependent enters it. A build outside a git repository
//! fails: it can neither cite a commit nor tell a release from a development build.
//!
//! Only a tag that points at HEAD itself counts, lightweight or annotated. Its name is `version/`
//! and three components separated by `.` or `/`, mixed if need be. The repository is found upward
//! from the directory the caller names, and read without a `git` binary.

// OPS-each-program-stamps-its-version §1 to §4, the rules the shared crate's build script held
// before: the one resolution every program's build script calls, and no build script restates.

use std::fmt::Write as _;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use git2::Repository;

const TAG_PREFIX: &str = "version/";

/// Why a version cannot be stamped.
#[derive(Debug, thiserror::Error)]
pub enum StampError {
    /// The number handed in is not a strict `MAJOR.MINOR.PATCH`.
    #[error(
        "the version {raw:?} is not a strict MAJOR.MINOR.PATCH version (three integers, no \
         pre-release, no metadata)"
    )]
    Base { raw: String },
    /// The variable that overrides the number holds no strict `MAJOR.MINOR.PATCH`.
    #[error(
        "{variable} {raw:?} is not a strict MAJOR.MINOR.PATCH version (three integers, no \
         pre-release, no metadata)"
    )]
    Override { variable: String, raw: String },
    /// No git repository holds the directory, so the build can cite no commit.
    #[error(
        "{} is in no git repository, so the build can neither cite a commit nor tell a release \
         from a development build",
        dir.display()
    )]
    NoRepository { dir: PathBuf },
    /// HEAD carries a `version/*` tag that names another version than the one to stamp.
    #[error(
        "HEAD carries the tag {tag:?} but the version is {version}: a release tag and the version \
         it releases must be the same"
    )]
    Disagreement { tag: String, version: String },
    /// The repository could not be read.
    #[error("cannot read {what} of the git repository at {}", repository.display())]
    Repository {
        what: &'static str,
        repository: PathBuf,
        #[source]
        source: git2::Error,
    },
}

/// Stamps the version of the program whose build script calls it, and returns the string.
///
/// - `base` is the number, such as Cargo's `CARGO_PKG_VERSION`.
/// - `dir` is the directory the number's file stands in. The repository is found upward from it.
/// - `override_variable` names the environment variable that overrides `base` where it is set. The
///   same grammar holds for it.
/// - `emit_variable` names the variable the string is compiled in as, which the program reads with
///   `env!`.
///
/// It prints to standard output what Cargo reads of a build script: the variable, a rerun when
/// the override changes, and a rerun when HEAD, a ref or the packed refs change. In a linked
/// worktree, HEAD is the worktree's and the refs are the common ones.
///
/// # Errors
/// Returns a [`StampError`] when the number or the override breaks the grammar, when no git
/// repository holds `dir`, when HEAD carries a `version/*` tag of another version, or when the
/// repository cannot be read.
pub fn stamp(
    base: &str,
    dir: impl AsRef<Path>,
    override_variable: &str,
    emit_variable: &str,
) -> Result<String, StampError> {
    let overriding =
        std::env::var_os(override_variable).map(|raw| raw.to_string_lossy().into_owned());
    let stamped = resolve(base, dir.as_ref(), override_variable, overriding.as_deref())?;
    let mut lines = format!("cargo:rerun-if-env-changed={override_variable}\n");
    for path in &stamped.watched {
        // The paths are the repository's, so a non-UTF-8 one is shown lossily rather than lost.
        let _ = writeln!(lines, "cargo:rerun-if-changed={}", path.display());
    }
    let _ = writeln!(lines, "cargo:rustc-env={emit_variable}={}", stamped.version);
    // A build script that cannot write to Cargo has nothing else to tell it.
    let _ = io::stdout().write_all(lines.as_bytes());
    Ok(stamped.version)
}

/// What a stamp resolved: the string, and the paths whose change makes it stale.
#[derive(Debug, PartialEq, Eq)]
struct Stamped {
    version: String,
    watched: Vec<PathBuf>,
}

fn resolve(
    base: &str,
    dir: &Path,
    override_variable: &str,
    overriding: Option<&str>,
) -> Result<Stamped, StampError> {
    let base = match overriding {
        Some(raw) => parse_components(raw).ok_or_else(|| StampError::Override {
            variable: override_variable.to_string(),
            raw: raw.to_string(),
        })?,
        None => parse_components(base).ok_or_else(|| StampError::Base {
            raw: base.to_string(),
        })?,
    };
    let repo = Repository::discover(dir).map_err(|_| StampError::NoRepository {
        dir: dir.to_path_buf(),
    })?;
    // A linked worktree keeps its HEAD in its own git directory and the refs in the common one.
    // A path that does not exist would make Cargo rerun the script on every build.
    let watched = [
        repo.path().join("HEAD"),
        repo.commondir().join("refs"),
        repo.commondir().join("packed-refs"),
    ]
    .into_iter()
    .filter(|path| path.exists())
    .collect();
    let failed = |what: &'static str| {
        let repository = repo.path().to_path_buf();
        move |source| StampError::Repository {
            what,
            repository,
            source,
        }
    };
    let head = repo
        .head()
        .and_then(|head| head.peel_to_commit())
        .map_err(failed("HEAD"))?
        .id();
    let hash = head.to_string()[..7].to_string();
    let version = match release_tag_on(&repo, head).map_err(failed("the version tags"))? {
        Some(tag) if parse_tag(&tag).as_deref() == Some(base.as_str()) => format!("{base}+{hash}"),
        Some(tag) => return Err(StampError::Disagreement { tag, version: base }),
        None => format!("{base}-dev+{hash}"),
    };
    Ok(Stamped { version, watched })
}

/// A `version/*` tag that points at `head`, by its name without `refs/tags/`.
fn release_tag_on(repo: &Repository, head: git2::Oid) -> Result<Option<String>, git2::Error> {
    for reference in repo.references_glob(&format!("refs/tags/{TAG_PREFIX}*"))? {
        let reference = reference?;
        // Peeling covers a lightweight and an annotated tag alike.
        if reference.peel_to_commit().map(|commit| commit.id()) == Ok(head) {
            if let Ok(name) = reference.name() {
                return Ok(Some(name.trim_start_matches("refs/tags/").to_string()));
            }
        }
    }
    Ok(None)
}

/// A `version/*` tag's name as a `MAJOR.MINOR.PATCH` with dots.
fn parse_tag(tag: &str) -> Option<String> {
    parse_components(tag.strip_prefix(TAG_PREFIX)?)
}

/// Exactly three non-negative integers without leading zeros, separated by `.` or `/`, mixed if
/// need be, written with dots. No pre-release, no build metadata, no whitespace.
fn parse_components(raw: &str) -> Option<String> {
    let parts: Vec<&str> = raw.split(['.', '/']).collect();
    if parts.len() != 3 {
        return None;
    }
    for part in &parts {
        let numeric = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        let no_leading_zero = *part == "0" || !part.starts_with('0');
        if !numeric || !no_leading_zero {
            return None;
        }
    }
    Some(parts.join("."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    const OVERRIDE: &str = "TEST_PRODUCT_VERSION";

    /// A repository with one commit, and that commit's short hash.
    fn repository(dir: &Path) -> (Repository, String) {
        let repo = Repository::init(dir).expect("init");
        let id = commit(&repo, "first");
        (repo, id.to_string()[..7].to_string())
    }

    fn commit(repo: &Repository, message: &str) -> git2::Oid {
        let signature = git2::Signature::now("t", "t@example.invalid").expect("signature");
        let tree = repo
            .find_tree(repo.index().unwrap().write_tree().unwrap())
            .unwrap();
        let parent = repo.head().ok().and_then(|h| h.peel_to_commit().ok());
        let parents: Vec<&git2::Commit> = parent.iter().collect();
        repo.commit(
            Some("HEAD"),
            &signature,
            &signature,
            message,
            &tree,
            &parents,
        )
        .expect("commit")
    }

    fn tag(repo: &Repository, name: &str) {
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        repo.tag_lightweight(name, head.as_object(), false)
            .expect("tag");
    }

    /// The three answers of git around the number: a release, a development build, and a tag of
    /// another version, which fails naming both.
    /// Verifies: OPS-each-program-stamps-its-version
    #[test]
    fn the_tag_on_head_decides_a_release_a_development_build_or_a_failure() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (repo, hash) = repository(dir.path());
        let stamped = |base: &str| resolve(base, dir.path(), OVERRIDE, None);

        assert_eq!(
            stamped("1.2.3").unwrap().version,
            format!("1.2.3-dev+{hash}")
        );

        tag(&repo, "version/1.2.3");
        assert_eq!(stamped("1.2.3").unwrap().version, format!("1.2.3+{hash}"));

        let error = stamped("1.2.4").expect_err("a tag of another version");
        assert!(
            matches!(error, StampError::Disagreement { .. }),
            "{error:?}"
        );
        let message = error.to_string();
        assert!(
            message.contains("version/1.2.3") && message.contains("1.2.4"),
            "{message}"
        );
    }

    /// A tag's components may be separated by `/`, and an annotated tag counts as a lightweight
    /// one does.
    /// Verifies: OPS-each-program-stamps-its-version
    #[test]
    fn a_tag_is_read_with_slashes_and_annotated() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (repo, hash) = repository(dir.path());
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let signature = git2::Signature::now("t", "t@example.invalid").unwrap();
        repo.tag(
            "version/2/0.1",
            head.as_object(),
            &signature,
            "release",
            false,
        )
        .expect("annotated tag");
        assert_eq!(
            resolve("2.0.1", dir.path(), OVERRIDE, None)
                .unwrap()
                .version,
            format!("2.0.1+{hash}")
        );
    }

    /// The override replaces the number and is held to the same grammar.
    /// Verifies: OPS-each-program-stamps-its-version
    #[test]
    fn the_override_replaces_the_number_under_the_same_grammar() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_repo, hash) = repository(dir.path());
        assert_eq!(
            resolve("1.2.3", dir.path(), OVERRIDE, Some("9.9.9"))
                .unwrap()
                .version,
            format!("9.9.9-dev+{hash}")
        );
        let error = resolve("1.2.3", dir.path(), OVERRIDE, Some("9.9")).expect_err("no version");
        assert_eq!(
            error.to_string(),
            "TEST_PRODUCT_VERSION \"9.9\" is not a strict MAJOR.MINOR.PATCH version (three \
             integers, no pre-release, no metadata)"
        );
    }

    /// A number that breaks the grammar fails, named.
    /// Verifies: OPS-each-program-stamps-its-version
    #[test]
    fn a_number_that_breaks_the_grammar_fails() {
        let dir = tempfile::tempdir().expect("tempdir");
        repository(dir.path());
        for bad in [
            "1.2",
            "1.2.3.4",
            "01.2.3",
            "1.2.3-rc.1",
            "1.2.3+abc",
            " 1.2.3",
            "",
        ] {
            let error = resolve(bad, dir.path(), OVERRIDE, None).expect_err(bad);
            assert!(
                matches!(error, StampError::Base { .. }),
                "{bad:?}: {error:?}"
            );
            assert!(error.to_string().contains(&format!("{bad:?}")), "{error}");
        }
    }

    /// Outside a repository the stamp fails and names the directory. The message offers no way
    /// out, since an override does not make the build citable: with one set, it still fails.
    /// Verifies: OPS-each-program-stamps-its-version
    #[test]
    fn outside_a_repository_the_stamp_fails_and_the_override_does_not_help() {
        let dir = tempfile::tempdir().expect("tempdir");
        let inner = dir.path().join("crate");
        std::fs::create_dir(&inner).unwrap();
        for overriding in [None, Some("1.2.3")] {
            let error = resolve("1.2.3", &inner, OVERRIDE, overriding).expect_err("no repository");
            assert!(
                matches!(error, StampError::NoRepository { .. }),
                "{error:?}"
            );
            let message = error.to_string();
            assert!(message.contains(&inner.display().to_string()), "{message}");
            assert!(!message.contains(OVERRIDE), "{message}");
        }
    }

    /// The newest modification under the watched paths, as Cargo compares them with the last run.
    fn newest(paths: &[PathBuf]) -> SystemTime {
        fn walk(path: &Path, newest: &mut SystemTime) {
            if let Ok(meta) = std::fs::metadata(path) {
                *newest = (*newest).max(meta.modified().unwrap());
                if meta.is_dir() {
                    for entry in std::fs::read_dir(path).unwrap() {
                        walk(&entry.unwrap().path(), newest);
                    }
                }
            }
        }
        let mut newest = SystemTime::UNIX_EPOCH;
        for path in paths {
            walk(path, &mut newest);
        }
        newest
    }

    /// Dates every file and directory under the paths back to a second after the epoch, so a
    /// write after it is newer however coarse the filesystem's clock is.
    fn age(paths: &[PathBuf]) {
        fn walk(path: &Path) {
            let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1);
            if let Ok(file) = std::fs::File::open(path) {
                file.set_modified(old).expect("date a watched path back");
            }
            if path.is_dir() {
                for entry in std::fs::read_dir(path).unwrap() {
                    walk(&entry.unwrap().path());
                }
            }
        }
        for path in paths {
            walk(path);
        }
    }

    /// In a linked worktree, a commit and a tag each change a path the stamp watches, so Cargo
    /// runs the build script again.
    /// Verifies: OPS-each-program-stamps-its-version
    #[test]
    fn a_commit_and_a_tag_in_a_linked_worktree_rerun_the_stamp() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (main, _) = repository(&dir.path().join("main"));
        let linked = dir.path().join("linked");
        main.worktree("linked", &linked, None).expect("worktree");
        let worktree = Repository::open(&linked).expect("open the worktree");

        let watched = resolve("1.0.0", &linked, OVERRIDE, None).unwrap().watched;
        assert!(
            watched.contains(&worktree.path().join("HEAD")),
            "the worktree's own HEAD: {watched:?}"
        );
        age(&watched);
        let before = newest(&watched);
        commit(&worktree, "second");
        assert!(
            newest(&watched) > before,
            "a commit changes no watched path"
        );

        age(&watched);
        let before = newest(&watched);
        tag(&worktree, "version/1.0.0");
        assert!(newest(&watched) > before, "a tag changes no watched path");
        assert!(resolve("1.0.0", &linked, OVERRIDE, None)
            .unwrap()
            .version
            .starts_with("1.0.0+"));
    }
}
