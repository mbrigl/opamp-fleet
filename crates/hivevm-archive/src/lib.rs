//! Unpacking a program's archive: a `.tar.gz`, a `.7z`, encrypted with a key or not, and a `.zip`,
//! told apart by their leading bytes ([`detect`]).
//!
//! An upstream release is often an archive — `opentelemetry-collector-releases` publishes
//! `.tar.gz` and never a bare binary — so the artifact a program is handed is often a container
//! holding the program rather than the program itself. Taking the archive as its author published
//! it is what lets the receiving end verify the very hash the release published; the price is that
//! the receiving end has to open it.
//!
//! Two rules keep opening someone else's archive from becoming a way in:
//!
//! - **The archive chooses as little as it can.** For a single member ([`extract`]) it chooses
//!   nothing: exactly one member is extracted, to a file the caller opened, so a member named
//!   `../../etc/cron.d/x` writes to that file like any other and there is no traversal to defend
//!   against. Nor does its order choose: an archive holding the member twice is refused. A tree
//!   ([`extract_tree`]) cannot work that way — its members keep their own relative paths — so
//!   every path is validated by `safe_member_path` *before a byte is written*, and one member
//!   that is not written refuses the whole archive. A `.tar.gz` tree may hold the absolute links
//!   the caller names by exact path and target ([`tree::KeptLink`]), and nothing beneath them;
//!   every other link refuses it.
//! - **The output is bounded.** Extraction stops at `MAX_UNPACKED_BYTES` — for a tree, across all
//!   its members, and at `MAX_TREE_MEMBERS` members — so an archive that expands without end
//!   fills a temporary file up to that limit and then fails, rather than a disk. A `.tar.gz` is
//!   also read no further than that limit and `TAR_OVERHEAD_BYTES`, records the tar parser
//!   consumes on its own included.
//!
//! Behind the feature `pack`, the module `pack` writes the archives these unpackers open.

// PKG-signed-packages-and-delivery, its §55, §57 and §62; OPS-operator-program-fleetctl §27;
// DEV-ten-crates-drivers-apart §17, §27 and §31.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![forbid(unsafe_code)]

use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

use crate::tree::KeptLink;
use tracing::debug;

#[cfg(feature = "pack")]
#[cfg_attr(docsrs, doc(cfg(feature = "pack")))]
pub mod pack;
pub mod tree;

/// Why an archive is not unpacked.
///
/// A message names what failed and, where it can, the member. None names how the caller chose the
/// key, so a program that reads it from its configuration says so in its own words.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ArchiveError {
    /// The file is the program itself, which the caller installs as it is.
    #[error("{} is the program itself, not an archive", .0.display())]
    NotAnArchive(std::path::PathBuf),
    /// The archive, a member, or a destination cannot be read or written. `what` says which, such
    /// as "cannot read the archive"; the reader's or the file system's error is the
    /// [`source`](std::error::Error::source).
    #[error("{what}")]
    Unreadable {
        /// What failed.
        what: String,
        /// The reader's or the file system's error.
        #[source]
        error: Box<dyn std::error::Error + Send + Sync>,
    },
    /// The archive holds what is not written: a path that leaves the tree, a link, no or several
    /// members of the name asked for, or more than the bounds allow. It is refused whole.
    #[error("{0}")]
    Refused(String),
    /// The `.7z` is encrypted, and no key was given.
    #[error("the archive is encrypted, and no key was given")]
    KeyRequired,
    /// The key given does not open the `.7z`, or the archive is damaged. Carries the reader's own
    /// complaint where the failure did not say "wrong key" itself.
    #[error(
        "cannot open the archive — the key is wrong, or the archive is damaged{}",
        .0.as_ref().map(|e| format!(" ({e})")).unwrap_or_default()
    )]
    WrongKey(Option<String>),
    /// A `.zip` member is encrypted. Encryption is the `.7z`'s, so a `.zip` is taken unencrypted.
    #[error(
        "the archive holds an encrypted member ({0:?}) — an encrypted artifact is a .7z, not a zip"
    )]
    EncryptedZipMember(String),
}

impl ArchiveError {
    /// The [`ArchiveError::Unreadable`] of `what`, for `error`.
    fn unreadable(
        what: impl Into<String>,
        error: impl std::error::Error + Send + Sync + 'static,
    ) -> Self {
        Self::Unreadable {
            what: what.into(),
            error: Box::new(error),
        }
    }
}

/// The largest member this module writes out of an archive. An agent binary is hundreds of
/// megabytes; anything past this is not a program but a way to fill a disk.
const MAX_UNPACKED_BYTES: u64 = 2 * 1024 * 1024 * 1024; // 2 GiB

/// The most members a tree may hold. An agent with its libraries and plugins is a few hundred
/// files; a hundred thousand empty ones is a way to spend an afternoon creating inodes.
// PKG-signed-packages-and-delivery.
const MAX_TREE_MEMBERS: usize = 10_000;

/// What a `.tar.gz` may decompress to beyond its members' own bytes: the tar's headers and
/// padding — at most a KiB a member, so ten megabytes for a tree at `MAX_TREE_MEMBERS` — and
/// the records the tar parser reads on its own, GNU long names and PAX headers, which a real
/// archive keeps to a few hundred bytes each.
const TAR_OVERHEAD_BYTES: u64 = 64 * 1024 * 1024;

/// Adds one member's declared (uncompressed) size to a running total and refuses the archive if the
/// total passes `limit`. The point is *when* it is checked: from the tar header, before the entries
/// iterator advances past the member and so before that member's data is decompressed. A `.tar.gz`
/// is capped only by its compressed size on download (`max_artifact_size_bytes`), and gzip reaches
/// ~1000×, so listing or skipping members to find one — which decompresses each member in full —
/// is a decompression bomb unless the *read* is bounded too. `copy_within` bounds what is written;
/// this bounds what is read to reach a member or to validate the tree. Checked with the same
/// `MAX_UNPACKED_BYTES` ceiling, so a member whose header alone claims more is rejected before a
/// byte of it inflates.
fn accrue_within(total: &mut u64, member_size: u64, limit: u64) -> Result<(), ArchiveError> {
    *total = total.saturating_add(member_size);
    if *total > limit {
        return Err(ArchiveError::Refused(format!(
            "the archive decompresses to more than {limit} bytes — refusing it as a decompression bomb"
        )));
    }
    Ok(())
}

/// How a `.7z` says "Unix mode" — 7-Zip's own convention, which this module both reads and writes.
///
/// The format carries *Windows* attributes. p7zip stashed the Unix `st_mode` in the high 16 bits
/// and set bit 15 to say it had done so, and 7-Zip on Linux and macOS still writes exactly that
/// (`Attrib = (a << 16) | FILE_ATTRIBUTE_UNIX_EXTENSION`) while the Windows build does not. Reading
/// it is how [`list_7z`] spots a symbolic link that the Windows bits alone would not reveal; writing
/// it is how the packer marks a program executable, so `7z x` yields something that runs.
mod unix_attributes {
    /// Bit 15: the high half carries a Unix mode. On Windows the same bit means
    /// `FILE_ATTRIBUTE_INTEGRITY_STREAM`, which is why 7-Zip only ever writes it off Windows.
    pub const EXTENSION: u32 = 0x8000;
    /// A symbolic link by another name — a Windows reparse point.
    pub const REPARSE_POINT: u32 = 0x400;
    /// The file-type field of a Unix mode.
    pub const S_IFMT: u32 = 0o170000;
    /// The file-type value saying "symbolic link".
    pub const S_IFLNK: u32 = 0o120000;
    /// The file-type value saying "regular file".
    pub const S_IFREG: u32 = 0o100000;
}

/// The `windows_attributes` value that carries `mode` as a regular file's Unix mode.
///
/// The full `st_mode` goes in, file-type bits and all, because that is what `stat` hands 7-Zip and
/// what the link check on the way back out reads. Used by `pack`'s `.7z` packer; kept here
/// beside the code that decodes it, so the convention has one definition rather than two that can
/// drift apart.
#[must_use]
pub const fn unix_mode_attributes(mode: u32) -> u32 {
    ((unix_attributes::S_IFREG | mode) << 16) | unix_attributes::EXTENSION
}

/// Whether a member's path may be written at all.
///
/// Unpacking a whole tree is the point where an archive starts having a say in *where* bytes land —
/// the single-member path has no traversal to defend against because it never uses an archive's
/// path at all. So every path is checked before anything is written, and one bad member refuses the
/// whole archive rather than the member: a half-unpacked agent is worse than none, and an archive
/// that tried is not one to take the rest of on trust.
///
/// Rejected: an absolute path, a root or drive prefix, and any `..` component. `.` components are
/// dropped, which is what `Path::components` does anyway.
// PKG-signed-packages-and-delivery.
fn safe_member_path(raw: &Path) -> Result<std::path::PathBuf, ArchiveError> {
    use std::path::Component;
    let mut safe = std::path::PathBuf::new();
    for component in raw.components() {
        match component {
            Component::Normal(part) => safe.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(ArchiveError::Refused(format!(
                    "{} climbs out of the archive",
                    raw.display()
                )))
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(ArchiveError::Refused(format!(
                    "{} is an absolute path",
                    raw.display()
                )))
            }
        }
    }
    if safe.as_os_str().is_empty() {
        return Err(ArchiveError::Refused(format!(
            "{} names nothing",
            raw.display()
        )));
    }
    Ok(safe)
}

/// Whether `path` ends with all of `suffix`'s components — how `program_path` finds its member.
///
/// A release archive wraps its tree in a version-named directory, so matching from the root would
/// mean writing that version into the configuration and having it be wrong at the next release.
/// `bin/fluent-bit` matches `fluent-bit-3.1.0/bin/fluent-bit` and keeps being right.
// PKG-signed-packages-and-delivery.
fn ends_with_components(path: &Path, suffix: &Path) -> bool {
    let mut left: Vec<_> = path.components().collect();
    let right: Vec<_> = suffix.components().collect();
    if right.is_empty() || left.len() < right.len() {
        return false;
    }
    left.split_off(left.len() - right.len()) == right
}

/// The directory prefix that `program_path`'s match sits under — everything before it, which is
/// what gets dropped so the unpacked tree starts where the configuration says it does.
fn tree_prefix(matched: &Path, program_path: &Path) -> std::path::PathBuf {
    let components: Vec<_> = matched.components().collect();
    let keep = components.len() - program_path.components().count();
    components[..keep].iter().collect()
}

/// How a member is quoted back in an error: the way the *archive* spells it, with `/`
/// separators, and not the way this host would spell a path of its own.
///
/// `safe_member_path` rebuilds the path from its components, so on Windows it comes back out with
/// backslashes — which is what a path on that host looks like and not what the artifact holds. The
/// difference matters because these messages are read while writing `program_path`, and that value
/// describes a place inside an archive: `bin/fluent-bit` there is `bin/fluent-bit` on every host
/// it runs on, and a configuration shared by several hosts must not need one spelling per
/// platform.
fn as_member(path: &Path) -> String {
    path.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Picks the one member matching `program_path` and returns the prefix to strip, or says why it
/// cannot: nothing matched (naming what the archive holds), or several did (naming them, so the
/// operator can write more of the path).
fn locate_program(
    members: &[std::path::PathBuf],
    program_path: &Path,
) -> Result<std::path::PathBuf, ArchiveError> {
    let matches: Vec<&std::path::PathBuf> = members
        .iter()
        .filter(|m| ends_with_components(m, program_path))
        .collect();
    match matches.as_slice() {
        [one] => Ok(tree_prefix(one, program_path)),
        [] => {
            let mut seen: Vec<String> = members.iter().take(8).map(|m| as_member(m)).collect();
            if members.len() > seen.len() {
                seen.push(format!("… and {} more", members.len() - seen.len()));
            }
            Err(ArchiveError::Refused(format!(
                "the archive holds no member at {} (it holds: {})",
                program_path.display(),
                if seen.is_empty() {
                    "nothing".to_string()
                } else {
                    seen.join(", ")
                }
            )))
        }
        several => Err(ArchiveError::Refused(format!(
            "{} matches {} members ({}) — write more of the path to say which",
            program_path.display(),
            several.len(),
            several
                .iter()
                .map(|m| as_member(m))
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

/// Whether an archive entry at `path` is a single-file package's `member`: its trailing path
/// components are the member's, `/`-separated. A bare name is one component, so it matches the
/// entry's file name wherever the archive keeps it; a longer one says where. The path is only
/// compared, never written to, so what it climbs to does not matter.
// PKG-signed-packages-and-delivery §55.
fn is_member(path: &Path, member: &str) -> bool {
    ends_with_components(path, Path::new(member))
}

/// The error for a single-file package whose member is not in the archive, naming what the archive
/// does hold: an operator who named the wrong member is best served by being told.
fn no_member_named(member: &str, seen: &[String]) -> ArchiveError {
    ArchiveError::Refused(format!(
        "the archive holds no member named {member:?} (it holds: {})",
        if seen.is_empty() {
            "nothing".to_string()
        } else {
            seen.join(", ")
        }
    ))
}

/// The error for a single-file package whose member the archive holds more than once. Which one
/// would be installed is the archive's order, which nobody chose, so none is.
// PKG-signed-packages-and-delivery §55.
fn several_members_named(member: &str, matched: &[String]) -> ArchiveError {
    ArchiveError::Refused(format!(
        "{member:?} matches {} members of the archive ({}) — refusing to choose between them",
        matched.len(),
        matched.join(", ")
    ))
}

/// Remembers one entry that is not the member, for [`no_member_named`] — the first eight.
fn note_seen(seen: &mut Vec<String>, path: &Path) {
    if seen.len() < 8 && path.file_name().is_some() {
        seen.push(as_member(path));
    }
}

/// Validates one listed member and adds it, refusing the archive past `MAX_TREE_MEMBERS`.
fn push_member(members: &mut Vec<std::path::PathBuf>, raw: &Path) -> Result<(), ArchiveError> {
    members.push(safe_member_path(raw)?);
    if members.len() > MAX_TREE_MEMBERS {
        return Err(ArchiveError::Refused(format!(
            "the archive holds more than {MAX_TREE_MEMBERS} members"
        )));
    }
    Ok(())
}

/// The refusal of a member that is a link: it names a path outside itself, which is the one thing
/// `safe_member_path` cannot judge by looking at where the member goes.
fn link_refused(name: &str) -> ArchiveError {
    ArchiveError::Refused(format!(
        "the archive holds a link ({name:?}), which names a path outside itself — refusing the \
         whole archive"
    ))
}

/// Creates `dest`'s parent directories, refusing to leave `root`.
fn prepare_parent(root: &Path, dest: &Path) -> Result<(), ArchiveError> {
    let Some(parent) = dest.parent() else {
        return Ok(());
    };
    debug_assert!(parent.starts_with(root));
    std::fs::create_dir_all(parent)
        .map_err(|e| ArchiveError::unreadable(format!("cannot create {}", parent.display()), e))
}

/// What a downloaded artifact turns out to be, decided by its leading bytes rather than by a file
/// name — an artifact may arrive under any name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The program itself; install it as it is.
    Raw,
    /// A gzip stream — in practice a `.tar.gz` holding the program.
    TarGz,
    /// A 7z container, which may be encrypted.
    // PKG-signed-packages-and-delivery.
    SevenZ,
    /// A zip container — the form some agents publish their portable Windows build in, taken as
    /// published so the hash its receiver verifies stays upstream's own. Read-only here, and never
    /// encrypted: a confidential artifact is a `.7z`.
    // PKG-signed-packages-and-delivery §62.
    Zip,
}

/// Reads the first bytes of `path` and says what it is.
///
/// # Errors
/// Returns an error when the file cannot be read.
pub fn detect(path: &Path) -> Result<Kind, ArchiveError> {
    let mut head = [0u8; 6];
    let mut file = File::open(path)
        .map_err(|e| ArchiveError::unreadable(format!("cannot read {}", path.display()), e))?;
    let read = read_up_to(&mut file, &mut head)
        .map_err(|e| ArchiveError::unreadable(format!("cannot read {}", path.display()), e))?;
    // 1f 8b is the gzip magic; every `.tar.gz` starts with it.
    if read >= 2 && head[..2] == [0x1f, 0x8b] {
        return Ok(Kind::TarGz);
    }
    // "7z" followed by the rest of the 7z signature.
    if read == 6 && head == [0x37, 0x7a, 0xbc, 0xaf, 0x27, 0x1c] {
        return Ok(Kind::SevenZ);
    }
    // "PK" and a local-file header — every non-empty zip starts with it. The empty-archive
    // marker ("PK\x05\x06") counts too: an empty zip answered "holds no member" is a better
    // message than the broken install that treating it as the program would produce.
    if read >= 4 && (head[..4] == [0x50, 0x4b, 0x03, 0x04] || head[..4] == [0x50, 0x4b, 0x05, 0x06])
    {
        return Ok(Kind::Zip);
    }
    Ok(Kind::Raw)
}

/// Extracts the member called `member` from the archive at `archive`, writing it to `out`, in
/// whatever container [`detect`] finds. `key` opens an encrypted `.7z`; the other containers are
/// never encrypted and ignore it.
///
/// # Errors
/// Returns an error when `archive` is no archive but the program itself — the caller installs a
/// [`Kind::Raw`] artifact as it is — or as the container's own reader refuses it: no such member,
/// one held twice, a member past the limit, or a wrong or missing key.
pub fn extract(
    archive: &Path,
    member: &str,
    out: &mut File,
    key: Option<&str>,
) -> Result<u64, ArchiveError> {
    match detect(archive)? {
        Kind::TarGz => extract_tar_gz(archive, member, out),
        Kind::SevenZ => extract_7z(archive, member, out, key),
        Kind::Zip => extract_zip(archive, member, out),
        Kind::Raw => Err(not_an_archive(archive)),
    }
}

/// Extracts the archive at `archive` **whole** into `dest`, in whatever container [`detect`] finds,
/// dropping the directory prefix the match of `program_path` sits under. Only a `.tar.gz` keeps a
/// link, and only one `kept` names; a `.7z` or a `.zip` keeps none. `key` opens an encrypted `.7z`.
///
/// # Errors
/// Returns an error when `archive` is no archive but the program itself, or as the container's
/// own reader refuses it: no or several members matching `program_path`, a member this module does
/// not write, the size or member bounds, or a wrong or missing key.
// PKG-signed-packages-and-delivery; PKG-signed-packages-and-delivery §57.
pub fn extract_tree(
    archive: &Path,
    program_path: &Path,
    kept: &[KeptLink],
    dest: &Path,
    key: Option<&str>,
) -> Result<TreeSummary, ArchiveError> {
    match detect(archive)? {
        Kind::TarGz => extract_tree_tar_gz(archive, program_path, kept, dest),
        Kind::SevenZ => extract_tree_7z(archive, program_path, dest, key),
        Kind::Zip => extract_tree_zip(archive, program_path, dest),
        Kind::Raw => Err(not_an_archive(archive)),
    }
}

fn not_an_archive(archive: &Path) -> ArchiveError {
    ArchiveError::NotAnArchive(archive.to_path_buf())
}

/// Extracts the member called `member` from the `.7z` at `archive`, writing it to `out`. `key`
/// opens an encrypted archive; `None` is for one that is not encrypted.
///
/// Member selection and the output bound work exactly as for a `.tar.gz`: the archive names no
/// destination, and nothing past `MAX_UNPACKED_BYTES` is written.
///
/// # Errors
/// Returns an error when the archive cannot be opened — a wrong or missing key lands here — holds
/// no such member, or the member exceeds the limit.
fn extract_7z(
    archive: &Path,
    member: &str,
    out: &mut File,
    key: Option<&str>,
) -> Result<u64, ArchiveError> {
    extract_7z_within(archive, member, out, key, MAX_UNPACKED_BYTES)
}

fn extract_7z_within(
    archive: &Path,
    member: &str,
    out: &mut File,
    key: Option<&str>,
    limit: u64,
) -> Result<u64, ArchiveError> {
    let mut reader = open_7z(archive, key)?;

    // Reaching the wanted member decodes the ones before it in a solid archive, so bound the total
    // decompression from the header's declared sizes before any decoding starts — a bomb hidden
    // ahead of the target is refused here rather than inflated to find it.
    let mut declared: u64 = 0;
    for entry in &reader.archive().files {
        accrue_within(&mut declared, entry.size, limit)?;
    }
    // The header names every entry, so a member held twice is refused before anything decodes.
    let mut seen: Vec<String> = Vec::new();
    let mut matched: Vec<String> = Vec::new();
    for entry in &reader.archive().files {
        let path = Path::new(&entry.name);
        if is_7z_file(entry) && is_member(path, member) {
            matched.push(as_member(path));
        } else {
            note_seen(&mut seen, path);
        }
    }
    match matched.len() {
        0 => return Err(no_member_named(member, &seen)),
        1 => {}
        _ => return Err(several_members_named(member, &matched)),
    }

    // The callback's error type is the crate's, and a member past the limit is no fault of the
    // archive format — so the outcome travels out here instead of being dressed as a 7z error.
    let mut outcome: Option<Result<u64, ArchiveError>> = None;
    reader
        .for_each_entries(|entry, entry_reader| {
            if !is_7z_file(entry) || !is_member(Path::new(&entry.name), member) {
                return Ok(true);
            }
            outcome = Some(copy_within(entry_reader, out, limit).map_err(|e| {
                ArchiveError::unreadable(format!("cannot unpack {member:?} from the archive"), e)
            }));
            Ok(false) // found it; stop reading
        })
        .map_err(|e| ArchiveError::unreadable("cannot read the archive", e))?;

    outcome.unwrap_or_else(|| Err(no_member_named(member, &seen)))
}

/// Extracts the member called `member` from the `.tar.gz` at `archive`, writing it to `out`.
///
/// `member` is matched against each entry's **trailing path components**, so `otelcol-contrib`
/// finds the program whether the archive stores it at the root or under a directory — which is the
/// difference between how one project and the next lays out a release — and `usr/bin/agent` finds
/// the one file of that name the caller means among several. Only files are members. An archive
/// holding the member more than once is refused rather than left to its order.
///
/// # Errors
/// Returns an error when the archive cannot be read, holds no such member, or the member exceeds
/// `MAX_UNPACKED_BYTES`.
// PKG-signed-packages-and-delivery §55.
fn extract_tar_gz(archive: &Path, member: &str, out: &mut File) -> Result<u64, ArchiveError> {
    extract_tar_gz_within(archive, member, out, MAX_UNPACKED_BYTES)
}

fn extract_tar_gz_within(
    archive: &Path,
    member: &str,
    out: &mut File,
    limit: u64,
) -> Result<u64, ArchiveError> {
    let mut tar = open_tar_gz(archive, limit)?;
    let entries = tar
        .entries()
        .map_err(|e| ArchiveError::unreadable("cannot read the archive", e))?;

    // Kept for the error message: an operator who named the wrong member is best served by being
    // told what the archive actually holds.
    let mut seen: Vec<String> = Vec::new();
    // Every entry that is the member. The archive is read to its end even after the first, because
    // a second one means the archive's order would be choosing the program
    // (PKG-signed-packages-and-delivery §55).
    let mut matched: Vec<String> = Vec::new();
    let mut written: u64 = 0;
    let mut decompressed: u64 = 0;
    for entry in entries {
        let mut entry =
            entry.map_err(|e| ArchiveError::unreadable("cannot read the archive", e))?;
        let path = entry
            .path()
            .map_err(|e| ArchiveError::unreadable("cannot read an archive entry", e))?
            .into_owned();
        // A directory of the program's name — a release's `etc/<program>/` — is never the program.
        let candidate = entry.header().entry_type().is_file() && is_member(&path, member);
        if !candidate || !matched.is_empty() {
            // Reading past this entry decompresses it in full to find the next header. Bound that
            // read from the header before it inflates, so a bomb hidden around the target cannot
            // spend the CPU it hoped to. The member itself is bounded by `copy_within` as it is
            // written, which also catches a header that lies small and then streams big.
            accrue_within(&mut decompressed, entry.header().size().unwrap_or(0), limit)?;
            if candidate {
                matched.push(as_member(&path));
            } else {
                note_seen(&mut seen, &path);
            }
            continue;
        }
        written = copy_within(&mut entry, out, limit).map_err(|e| {
            ArchiveError::unreadable(format!("cannot unpack {member:?} from the archive"), e)
        })?;
        accrue_within(&mut decompressed, written, limit)?;
        matched.push(as_member(&path));
    }
    match matched.len() {
        0 => Err(no_member_named(member, &seen)),
        1 => Ok(written),
        _ => Err(several_members_named(member, &matched)),
    }
}

/// What unpacking a tree wrote — for the log line, because members outside the program's own
/// directory are dropped and silently dropping files is how an install becomes a mystery.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TreeSummary {
    /// Files written (directories are not counted).
    pub files: usize,
    /// Total bytes written.
    pub bytes: u64,
    /// Members outside the program's own directory, left unwritten.
    pub skipped: usize,
}

/// Counts one member that is not written, and names it.
///
/// The count alone is what the install line reports, and a count answers "how many files did this
/// archive have that the tree does not" — not "which one is missing", which is the question asked
/// when the program runs and cannot find its plugin. The name goes to `debug!` rather than to the
/// summary: an archive may hold thousands of members outside the prefix, and a level nobody has
/// turned on costs nothing while an operator chasing a missing file can turn it on for one install.
///
/// The reason is not carried because there is exactly one: the member does not sit under the
/// directory the program was found in. Every other refusal — a traversing path, a member past the
/// size or count ceiling, an encrypted entry — fails the whole archive with an error, and none of
/// them reaches here.
// PKG-signed-packages-and-delivery.
fn skipped(member: &Path, summary: &mut TreeSummary) {
    summary.skipped += 1;
    debug!(member = %as_member(member), "member outside the program's directory; not unpacked");
}

/// Extracts a `.tar.gz` **whole** into `dest`, keeping each member's relative path and dropping the
/// directory prefix that `program_path`'s match sits under — so `fluent-bit-3.1.0/bin/fluent-bit`
/// with `program_path = bin/fluent-bit` lands at `dest/bin/fluent-bit`, and the tree beside it
/// comes along unchanged.
///
/// Every member is validated before anything is written; one that cannot be written safely refuses
/// the whole archive. A symbolic link is created only where `kept` names its path in the tree and
/// its target exactly, and nothing else may sit at or beneath it, so no member is written through
/// it; any other link refuses the archive.
///
/// # Errors
/// Returns an error when the archive cannot be read, holds no or several members matching
/// `program_path`, carries a member this module does not write, or exceeds the size or member
/// bounds.
// PKG-signed-packages-and-delivery; PKG-signed-packages-and-delivery §57.
fn extract_tree_tar_gz(
    archive: &Path,
    program_path: &Path,
    kept: &[KeptLink],
    dest: &Path,
) -> Result<TreeSummary, ArchiveError> {
    extract_tree_tar_gz_within(archive, program_path, kept, dest, MAX_UNPACKED_BYTES)
}

/// The same, with the total budget spelled out — the bound is across *all* members, so a tree of
/// harmless-looking files still stops somewhere.
fn extract_tree_tar_gz_within(
    archive: &Path,
    program_path: &Path,
    kept: &[KeptLink],
    dest: &Path,
    limit: u64,
) -> Result<TreeSummary, ArchiveError> {
    let (members, links) = list_tar_gz(archive, limit)?;
    let prefix = locate_program(&members, program_path)?;
    check_kept_links(&members, &links, &prefix, kept)?;

    let mut tar = open_tar_gz(archive, limit)?;
    let mut summary = TreeSummary::default();
    for entry in tar
        .entries()
        .map_err(|e| ArchiveError::unreadable("cannot read the archive", e))?
    {
        let mut entry =
            entry.map_err(|e| ArchiveError::unreadable("cannot read the archive", e))?;
        let raw = entry
            .path()
            .map_err(|e| ArchiveError::unreadable("cannot read an archive entry", e))?
            .into_owned();
        let member = safe_member_path(&raw)?;
        if entry.header().entry_type().is_symlink() {
            // Checked against `kept` above, before anything was written.
            write_kept_link(&member, &entry, &prefix, dest)?;
            continue;
        }
        let is_dir = entry.header().entry_type().is_dir();
        let written = write_member(
            &member,
            is_dir,
            &mut entry,
            &prefix,
            dest,
            limit,
            &mut summary,
        )?;
        // A tar carries its own modes, and a tree needs them: the program is made executable by
        // its caller either way, but a helper beside it is only executable if the archive said so.
        // Never with write for group or others, on every host, so no account but the Client's can
        // rewrite what a Supervisor runs (CLT-accounts-network-and-sysusers §23).
        #[cfg(unix)]
        if let (Some(out_path), Ok(mode)) = (written, entry.header().mode()) {
            use std::os::unix::fs::PermissionsExt;
            let _ =
                std::fs::set_permissions(&out_path, std::fs::Permissions::from_mode(mode & 0o755));
        }
        #[cfg(not(unix))]
        let _ = written;
    }
    Ok(summary)
}

/// Holds every link of a tree against the caller's `kept` links before anything is written: each
/// link sits under `prefix` at a path `kept` names with exactly that target, no two links share a
/// path, and no other member sits at or beneath a link, so nothing is written through one.
fn check_kept_links(
    members: &[std::path::PathBuf],
    links: &[(std::path::PathBuf, std::path::PathBuf)],
    prefix: &Path,
    kept: &[KeptLink],
) -> Result<(), ArchiveError> {
    for (n, (link, target)) in links.iter().enumerate() {
        let named = link
            .strip_prefix(prefix)
            .is_ok_and(|relative| crate::tree::is_kept(kept, relative, target));
        if !named {
            return Err(ArchiveError::Refused(format!(
                "the archive holds a link ({:?} -> {target:?}) its kind does not name with that \
                 target — refusing the whole archive",
                as_member(link)
            )));
        }
        let beneath = members
            .iter()
            .chain(links[..n].iter().map(|(other, _)| other))
            .find(|other| other.starts_with(link));
        if let Some(other) = beneath {
            return Err(ArchiveError::Refused(format!(
                "the archive holds {:?} at or beneath the link {:?} — refusing the whole archive",
                as_member(other),
                as_member(link)
            )));
        }
    }
    Ok(())
}

/// Creates one link [`check_kept_links`] admitted at its place under `dest`, with `prefix`
/// stripped. Its mode is not set: setting it would follow the link.
fn write_kept_link<R: Read>(
    member: &Path,
    entry: &tar::Entry<'_, R>,
    prefix: &Path,
    dest: &Path,
) -> Result<(), ArchiveError> {
    let relative = member
        .strip_prefix(prefix)
        .map_err(|_| link_refused(&as_member(member)))?;
    let target = entry
        .link_name()
        .map_err(|e| {
            ArchiveError::unreadable(format!("cannot read the link {}", as_member(member)), e)
        })?
        .ok_or_else(|| link_refused(&as_member(member)))?;
    let out_path = dest.join(relative);
    prepare_parent(dest, &out_path)?;
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&target, &out_path).map_err(|e| {
            ArchiveError::unreadable(format!("cannot create the link {}", out_path.display()), e)
        })
    }
    #[cfg(not(unix))]
    {
        let _ = target;
        Err(ArchiveError::Refused(format!(
            "the tree keeps the link {} its kind names, and this host keeps no link in a tree",
            as_member(relative)
        )))
    }
}

/// Writes one member of a tree to its place under `dest`, with `prefix` stripped — the step every
/// container format shares once it has a validated member path and a reader for its bytes.
///
/// Returns the file written, or `None` when nothing was: the member sits outside the program's
/// directory (counted as skipped), is that directory itself, or is a directory (created). `limit`
/// is the budget across the whole tree, so what this member may write is what is left of it.
fn write_member(
    member: &Path,
    is_dir: bool,
    reader: &mut (impl Read + ?Sized),
    prefix: &Path,
    dest: &Path,
    limit: u64,
    summary: &mut TreeSummary,
) -> Result<Option<std::path::PathBuf>, ArchiveError> {
    let Ok(relative) = member.strip_prefix(prefix) else {
        skipped(member, summary);
        return Ok(None);
    };
    if relative.as_os_str().is_empty() {
        return Ok(None);
    }
    let out_path = dest.join(relative);
    if is_dir {
        std::fs::create_dir_all(&out_path).map_err(|e| {
            ArchiveError::unreadable(format!("cannot create {}", out_path.display()), e)
        })?;
        return Ok(None);
    }
    prepare_parent(dest, &out_path)?;
    let mut out = File::create(&out_path)
        .map_err(|e| ArchiveError::unreadable(format!("cannot write {}", out_path.display()), e))?;
    let written = copy_within(reader, &mut out, limit - summary.bytes).map_err(|e| {
        ArchiveError::unreadable(format!("cannot unpack {}", as_member(relative)), e)
    })?;
    summary.files += 1;
    summary.bytes += written;
    Ok(Some(out_path))
}

/// Opens a `.tar.gz` whose decompressed stream is cut off past `limit` and `TAR_OVERHEAD_BYTES`.
/// [`accrue_within`] bounds the members the entries iterator yields; the tar parser also reads
/// records it never yields — GNU long names, PAX headers — whole into memory, and only a bound
/// under the parser reaches those.
fn open_tar_gz(
    archive: &Path,
    limit: u64,
) -> Result<tar::Archive<ReadWithin<flate2::read::GzDecoder<File>>>, ArchiveError> {
    let file = File::open(archive)
        .map_err(|e| ArchiveError::unreadable(format!("cannot read {}", archive.display()), e))?;
    Ok(tar::Archive::new(ReadWithin {
        inner: flate2::read::GzDecoder::new(file),
        left: limit.saturating_add(TAR_OVERHEAD_BYTES),
    }))
}

/// A reader that fails, rather than ends, once it has passed on `left` bytes and more follow: a
/// tar cut short by a mere end of input would read as a shorter, valid archive.
struct ReadWithin<R> {
    inner: R,
    left: u64,
}

impl<R: Read> Read for ReadWithin<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.left == 0 {
            let mut probe = [0u8; 1];
            return match self.inner.read(&mut probe)? {
                0 => Ok(0),
                _ => Err(std::io::Error::other(
                    "the archive decompresses past its bound — refusing it as a decompression bomb",
                )),
            };
        }
        let wanted = usize::try_from(self.left).map_or(buf.len(), |left| left.min(buf.len()));
        let read = self.inner.read(&mut buf[..wanted])?;
        self.left -= read as u64;
        Ok(read)
    }
}

/// What [`list_tar_gz`] reads: the files and directories, and apart from them the symbolic links,
/// each with its target.
type Listing = (
    Vec<std::path::PathBuf>,
    Vec<(std::path::PathBuf, std::path::PathBuf)>,
);

/// Reads every member path of a `.tar.gz`, validating each — the pass that decides whether the
/// archive may be unpacked at all, before a byte of it is written. A symbolic link is listed apart,
/// for [`check_kept_links`] to hold against the caller's, and never as a member the program could
/// be found at.
fn list_tar_gz(archive: &Path, limit: u64) -> Result<Listing, ArchiveError> {
    let mut tar = open_tar_gz(archive, limit)?;
    let mut members = Vec::new();
    let mut links = Vec::new();
    let mut decompressed: u64 = 0;
    for entry in tar
        .entries()
        .map_err(|e| ArchiveError::unreadable("cannot read the archive", e))?
    {
        let entry = entry.map_err(|e| ArchiveError::unreadable("cannot read the archive", e))?;
        // Bound the decompression this listing forces before advancing past the member, so a bomb
        // cannot inflate to fill CPU while the tree is merely being validated.
        accrue_within(&mut decompressed, entry.header().size().unwrap_or(0), limit)?;
        let kind = entry.header().entry_type();
        if kind.is_symlink() {
            let raw = entry
                .path()
                .map_err(|e| ArchiveError::unreadable("cannot read an archive entry", e))?
                .into_owned();
            let target = entry
                .link_name()
                .map_err(|e| ArchiveError::unreadable("cannot read an archive entry", e))?
                .map(std::borrow::Cow::into_owned)
                .unwrap_or_default();
            links.push((safe_member_path(&raw)?, target));
            if members.len() + links.len() > MAX_TREE_MEMBERS {
                return Err(ArchiveError::Refused(format!(
                    "the archive holds more than {MAX_TREE_MEMBERS} members"
                )));
            }
            continue;
        }
        // A hard link, or anything else that is no file and no directory, names a path *outside*
        // itself or is read from outside the tree, which the sanitizer above cannot check by
        // looking at where the member goes.
        if !kind.is_file() && !kind.is_dir() {
            return Err(ArchiveError::Refused(format!(
                "the archive holds {:?}, which is not a file or a directory ({:?}) — refusing the \
                 whole archive",
                entry
                    .path()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
                kind
            )));
        }
        let raw = entry
            .path()
            .map_err(|e| ArchiveError::unreadable("cannot read an archive entry", e))?
            .into_owned();
        push_member(&mut members, &raw)?;
        if members.len() + links.len() > MAX_TREE_MEMBERS {
            return Err(ArchiveError::Refused(format!(
                "the archive holds more than {MAX_TREE_MEMBERS} members"
            )));
        }
    }
    Ok((members, links))
}

/// Extracts a `.7z` **whole** into `dest`, exactly as [`extract_tree_tar_gz`] does for a `.tar.gz`.
/// `key` opens an encrypted archive.
///
/// Modes are not taken from the archive here: 7z carries Windows attributes, and a Unix mode
/// survives in them only by a convention a program's executability is not bet on here. The
/// program is made executable by its caller; anything beside it that must be executable is a reason
/// to ship the tree as a `.tar.gz`.
///
/// # Errors
/// As [`extract_tree_tar_gz`], plus a wrong or missing `key`.
// PKG-signed-packages-and-delivery.
fn extract_tree_7z(
    archive: &Path,
    program_path: &Path,
    dest: &Path,
    key: Option<&str>,
) -> Result<TreeSummary, ArchiveError> {
    let members = list_7z(archive, key, MAX_UNPACKED_BYTES)?;
    let prefix = locate_program(&members, program_path)?;

    let mut reader = open_7z(archive, key)?;
    let mut summary = TreeSummary::default();
    let mut failure: Option<ArchiveError> = None;
    reader
        .for_each_entries(|entry, entry_reader| {
            let member = match safe_member_path(Path::new(&entry.name)) {
                Ok(member) => member,
                Err(e) => {
                    failure = Some(e);
                    return Ok(false);
                }
            };
            match write_member(
                &member,
                entry.is_directory,
                entry_reader,
                &prefix,
                dest,
                MAX_UNPACKED_BYTES,
                &mut summary,
            ) {
                Ok(_) => Ok(true),
                Err(e) => {
                    failure = Some(e);
                    Ok(false)
                }
            }
        })
        .map_err(|e| ArchiveError::unreadable("cannot read the archive", e))?;
    match failure {
        Some(reason) => Err(reason),
        None => Ok(summary),
    }
}

/// Whether a `.zip` entry is a link. Zip has no entry type of its own; a link shows up as a Unix
/// mode a unix-side packer stored in the external attributes — the same convention the `.7z`
/// check reads.
fn is_zip_link<R: std::io::Read>(entry: &zip::read::ZipFile<'_, R>) -> bool {
    use unix_attributes::{S_IFLNK, S_IFMT};
    entry
        .unix_mode()
        .is_some_and(|mode| mode & S_IFMT == S_IFLNK)
}

/// Whether a `.7z` entry is a link, by the attribute bits a member may not carry. A reparse point
/// is a symbolic link by another name; the unix-extension bit puts a mode in the high half, and a
/// mode may say link too.
fn is_7z_link(entry: &sevenz_rust2::ArchiveEntry) -> bool {
    use unix_attributes::{EXTENSION, REPARSE_POINT, S_IFLNK, S_IFMT};
    let attributes = entry.windows_attributes;
    entry.has_windows_attributes
        && (attributes & REPARSE_POINT != 0
            || (attributes & EXTENSION != 0 && (attributes >> 16) & S_IFMT == S_IFLNK))
}

/// Whether a `.7z` entry is a regular file, the only kind of entry that can be a single-file
/// package's member: not a directory, not a link, and not an anti-item, which deletes rather than
/// installs.
// PKG-signed-packages-and-delivery §55.
fn is_7z_file(entry: &sevenz_rust2::ArchiveEntry) -> bool {
    !entry.is_directory && !entry.is_anti_item && !is_7z_link(entry)
}

/// Reads every member of a `.7z`, validating each — the counterpart to [`list_tar_gz`].
fn list_7z(
    archive: &Path,
    key: Option<&str>,
    limit: u64,
) -> Result<Vec<std::path::PathBuf>, ArchiveError> {
    let reader = open_7z(archive, key)?;
    let mut members = Vec::new();
    let mut decompressed: u64 = 0;
    for entry in &reader.archive().files {
        // The declared uncompressed sizes come from the 7z header, read here without decompressing
        // anything — so a bomb is refused before the extraction that follows this listing decodes a
        // byte of it.
        accrue_within(&mut decompressed, entry.size, limit)?;
        if entry.is_anti_item {
            return Err(ArchiveError::Refused(format!(
                "the archive holds an anti-item ({:?}), which deletes rather than installs",
                entry.name
            )));
        }
        if is_7z_link(entry) {
            return Err(link_refused(&entry.name));
        }
        push_member(&mut members, Path::new(&entry.name))?;
    }
    Ok(members)
}

/// Extracts the member called `member` from the `.zip` at `archive`, writing it to `out` —
/// [`extract_tar_gz`] for the third container. Matching is by **trailing path components**, and a
/// member held twice is refused, exactly as there; the bound is `MAX_UNPACKED_BYTES` on what is
/// written. Unlike a tar, a zip is read through its central directory, so members before the match
/// are never decompressed and there is no skip budget to spend.
///
/// # Errors
/// Returns an error when the archive cannot be read, holds no such member, holds it encrypted, or
/// the member exceeds the limit.
// PKG-signed-packages-and-delivery §62.
fn extract_zip(archive: &Path, member: &str, out: &mut File) -> Result<u64, ArchiveError> {
    extract_zip_within(archive, member, out, MAX_UNPACKED_BYTES)
}

fn extract_zip_within(
    archive: &Path,
    member: &str,
    out: &mut File,
    limit: u64,
) -> Result<u64, ArchiveError> {
    let file = File::open(archive)
        .map_err(|e| ArchiveError::unreadable(format!("cannot read {}", archive.display()), e))?;
    let mut zip = zip::ZipArchive::new(file).map_err(zip_error)?;

    // Find the member by metadata alone — `by_index_raw` reads the central directory and
    // decompresses nothing — and every entry of it, so one held twice is refused
    // (PKG-signed-packages-and-delivery §55).
    let mut found: Vec<(usize, String)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for index in 0..zip.len() {
        let entry = zip.by_index_raw(index).map_err(zip_error)?;
        if entry.is_dir() || is_zip_link(&entry) {
            continue;
        }
        let path = std::path::PathBuf::from(&*entry.name().map_err(zip_error)?);
        if is_member(&path, member) {
            refuse_encrypted(&entry)?;
            found.push((index, as_member(&path)));
        } else {
            note_seen(&mut seen, &path);
        }
    }
    let index = match found.as_slice() {
        [] => return Err(no_member_named(member, &seen)),
        [(index, _)] => *index,
        several => {
            let matched: Vec<String> = several.iter().map(|(_, name)| name.clone()).collect();
            return Err(several_members_named(member, &matched));
        }
    };
    let mut entry = zip.by_index(index).map_err(zip_error)?;
    copy_within(&mut entry, out, limit).map_err(|e| {
        ArchiveError::unreadable(format!("cannot unpack {member:?} from the archive"), e)
    })
}

/// Extracts a `.zip` **whole** into `dest`, exactly as [`extract_tree_tar_gz`] does for a
/// `.tar.gz`.
///
/// Modes are not taken from the archive, as for a `.7z`: zip carries host attributes a Windows
/// packer never fills with Unix modes. The program is made executable by its caller; a tree with
/// more executables than the program is a reason to ship a `.tar.gz`.
///
/// # Errors
/// As [`extract_tree_tar_gz`], plus an encrypted member — encryption is the `.7z` format's job
/// , and a zip travels as its author published it or not at all.
// PKG-signed-packages-and-delivery §62; PKG-signed-packages-and-delivery.
fn extract_tree_zip(
    archive: &Path,
    program_path: &Path,
    dest: &Path,
) -> Result<TreeSummary, ArchiveError> {
    extract_tree_zip_within(archive, program_path, dest, MAX_UNPACKED_BYTES)
}

fn extract_tree_zip_within(
    archive: &Path,
    program_path: &Path,
    dest: &Path,
    limit: u64,
) -> Result<TreeSummary, ArchiveError> {
    let file = File::open(archive)
        .map_err(|e| ArchiveError::unreadable(format!("cannot read {}", archive.display()), e))?;
    let mut zip = zip::ZipArchive::new(file).map_err(zip_error)?;

    let members = list_zip(&mut zip, limit)?;
    let prefix = locate_program(&members, program_path)?;

    let mut summary = TreeSummary::default();
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(zip_error)?;
        let member = safe_member_path(Path::new(&*entry.name().map_err(zip_error)?))?;
        let is_dir = entry.is_dir();
        write_member(
            &member,
            is_dir,
            &mut entry,
            &prefix,
            dest,
            limit,
            &mut summary,
        )?;
    }
    Ok(summary)
}

/// Reads every member of a `.zip` from its central directory, validating each — the counterpart to
/// [`list_tar_gz`] and [`list_7z`], and like them it decompresses nothing.
fn list_zip(
    zip: &mut zip::ZipArchive<File>,
    limit: u64,
) -> Result<Vec<std::path::PathBuf>, ArchiveError> {
    let mut members = Vec::new();
    let mut declared: u64 = 0;
    for index in 0..zip.len() {
        let entry = zip.by_index_raw(index).map_err(zip_error)?;
        // The declared uncompressed sizes come from the central directory; a bomb is refused
        // before the extraction that follows decodes a byte of it.
        accrue_within(&mut declared, entry.size(), limit)?;
        refuse_encrypted(&entry)?;
        let name = entry.name().map_err(zip_error)?;
        if is_zip_link(&entry) {
            return Err(link_refused(&name));
        }
        push_member(&mut members, Path::new(&*name))?;
    }
    Ok(members)
}

/// An encrypted zip member is refused by policy, not by inability: encryption is what `.7z` is for,
/// where the key handling already exists — a second scheme with the same key would be one more way
/// to hold it wrong.
// PKG-signed-packages-and-delivery.
fn refuse_encrypted(entry: &zip::read::ZipFile<'_, File>) -> Result<(), ArchiveError> {
    if entry.encrypted() {
        return Err(ArchiveError::EncryptedZipMember(
            String::from_utf8_lossy(entry.name_raw()).into_owned(),
        ));
    }
    Ok(())
}

fn zip_error(e: zip::result::ZipError) -> ArchiveError {
    ArchiveError::unreadable("cannot read the archive", e)
}

/// Opens the `.7z` at `archive` with `key`, naming the two failures an operator actually causes —
/// no key, or the wrong one — as such rather than as a codec complaint.
///
/// A wrong key does not always fail as one. `sevenz-rust2` 0.27 checks no CRC over the header it
/// decrypts: 7-Zip writes that CRC in the substreams info, and the crate reads it only from the
/// folder. About one wrong key in four thousand decrypts the header to bytes that decompress
/// without an error, and the crate then reports a broken header instead of a bad password. So a
/// failure with a key is tried once more without one. An archive that then asks for a key has an
/// encrypted header, and the key given does not open it.
fn open_7z(
    archive: &Path,
    key: Option<&str>,
) -> Result<sevenz_rust2::ArchiveReader<File>, ArchiveError> {
    let password = key.map(sevenz_rust2::Password::from).unwrap_or_default();
    sevenz_rust2::ArchiveReader::open(archive, password).map_err(|e| match e {
        sevenz_rust2::Error::PasswordRequired => ArchiveError::KeyRequired,
        sevenz_rust2::Error::MaybeBadPassword(_) => ArchiveError::WrongKey(None),
        ref e
            if key.is_some()
                && matches!(
                    sevenz_rust2::ArchiveReader::open(archive, Default::default()),
                    Err(sevenz_rust2::Error::PasswordRequired)
                ) =>
        {
            ArchiveError::WrongKey(Some(e.to_string()))
        }
        other => ArchiveError::unreadable("cannot read the archive", other),
    })
}

/// Copies at most `limit` bytes, failing rather than writing past it.
fn copy_within(
    source: &mut (impl Read + ?Sized),
    out: &mut File,
    limit: u64,
) -> std::io::Result<u64> {
    let mut buffer = vec![0u8; 64 * 1024];
    let mut written = 0u64;
    loop {
        let read = source.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        written += read as u64;
        if written > limit {
            return Err(std::io::Error::other(format!(
                "the member exceeds the {limit}-byte unpacking limit"
            )));
        }
        out.write_all(&buffer[..read])?;
    }
    out.flush()?;
    Ok(written)
}

/// Reads until the buffer is full or the file ends, returning how much was read. A short artifact
/// is not an error here — it simply is not gzip.
fn read_up_to(file: &mut File, buffer: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match file.read(&mut buffer[filled..])? {
            0 => break,
            n => filled += n,
        }
    }
    Ok(filled)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Seek;

    /// `error`'s message with every cause in its chain of sources, as a program prints it.
    fn chain(error: &dyn std::error::Error) -> String {
        let mut causes = error.to_string();
        let mut source = error.source();
        while let Some(cause) = source {
            causes.push_str(&format!(": {cause}"));
            source = cause.source();
        }
        causes
    }

    /// Builds a `.tar.gz` holding `members` — (path inside the archive, contents).
    fn tar_gz(dir: &Path, members: &[(&str, &[u8])]) -> std::path::PathBuf {
        tar_gz_at(&dir.join("release.tar.gz"), members)
    }

    /// The same, at a path of the caller's choosing — several archives in one temporary directory.
    fn tar_gz_at(path: &Path, members: &[(&str, &[u8])]) -> std::path::PathBuf {
        let file = File::create(path).expect("create");
        let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
        let mut builder = tar::Builder::new(encoder);
        for (name, content) in members {
            let mut header = tar::Header::new_gnu();
            header.set_size(content.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            builder
                .append_data(&mut header, name, *content)
                .expect("append");
        }
        builder
            .into_inner()
            .expect("finish tar")
            .finish()
            .expect("finish gzip");
        path.to_path_buf()
    }

    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn detects_gzip_by_its_leading_bytes_and_anything_else_as_raw() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = tar_gz(dir.path(), &[("otelcol", b"binary")]);
        assert_eq!(detect(&archive).expect("detect"), Kind::TarGz);

        let raw = dir.path().join("plain");
        std::fs::write(&raw, b"#!/bin/sh\nexec sleep 1\n").expect("write");
        assert_eq!(detect(&raw).expect("detect"), Kind::Raw);

        // A file too short to carry a magic number is not an archive, and not an error either.
        let tiny = dir.path().join("tiny");
        std::fs::write(&tiny, b"x").expect("write");
        assert_eq!(detect(&tiny).expect("detect"), Kind::Raw);
    }

    /// The case this exists for: an upstream release lays the program under a directory, and the
    /// member is found by its file name rather than by a path someone has to know.
    #[test]
    fn extracts_the_named_member_wherever_the_archive_keeps_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = tar_gz(
            dir.path(),
            &[
                ("LICENSE", b"text"),
                ("otelcol-contrib_0.157.0/otelcol-contrib", b"the-program"),
            ],
        );
        let out_path = dir.path().join("out");
        let mut out = File::create(&out_path).expect("create");
        let written = extract_tar_gz(&archive, "otelcol-contrib", &mut out).expect("extract");
        assert_eq!(written, b"the-program".len() as u64);
        assert_eq!(std::fs::read(&out_path).expect("read"), b"the-program");
    }

    #[test]
    fn a_missing_member_names_what_the_archive_does_hold() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = tar_gz(dir.path(), &[("LICENSE", b"text"), ("README", b"text")]);
        let mut out = File::create(dir.path().join("out")).expect("create");
        let err = extract_tar_gz(&archive, "otelcol", &mut out)
            .expect_err("no such member")
            .to_string();
        assert!(err.contains("otelcol"), "{err}");
        assert!(err.contains("LICENSE") && err.contains("README"), "{err}");
    }

    /// Builds a `.tar.gz` of directories (a name ending in `/`) and files, in the order given —
    /// the order is what a single-file install must not depend on.
    fn tar_gz_with_dirs(dir: &Path, members: &[(&str, &[u8])]) -> std::path::PathBuf {
        let path = dir.join("release.tar.gz");
        let file = File::create(&path).expect("create");
        let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
        let mut builder = tar::Builder::new(encoder);
        for (name, content) in members {
            let mut header = tar::Header::new_gnu();
            if name.ends_with('/') {
                header.set_entry_type(tar::EntryType::Directory);
                header.set_size(0);
                header.set_mode(0o755);
            } else {
                header.set_size(content.len() as u64);
                header.set_mode(0o644);
            }
            header.set_cksum();
            builder
                .append_data(&mut header, name, *content)
                .expect("append");
        }
        builder
            .into_inner()
            .expect("finish tar")
            .finish()
            .expect("finish gzip");
        path
    }

    /// A member given as a path is the one file whose trailing components are that path, wherever
    /// the archive puts it in its order: a directory of the program's name and another file of it
    /// ahead of the program change nothing
    /// (PKG-signed-packages-and-delivery §55).
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_member_path_picks_its_file_among_others_of_the_same_name() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = tar_gz_with_dirs(
            dir.path(),
            &[
                ("./agent-1.0.0/etc/agent/", b""),
                ("./agent-1.0.0/etc/logrotate.d/agent", b"a logrotate rule"),
                ("./agent-1.0.0/usr/bin/agent", b"the-program"),
            ],
        );
        let out_path = dir.path().join("out");
        let mut out = File::create(&out_path).expect("create");
        extract_tar_gz(&archive, "usr/bin/agent", &mut out).expect("extract");
        assert_eq!(std::fs::read(&out_path).expect("read"), b"the-program");
    }

    /// A member the archive holds more than once is refused, naming every place it holds it,
    /// in each container — and a directory of that name is not one of them
    /// (PKG-signed-packages-and-delivery §55).
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_member_held_twice_refuses_the_archive_in_every_container() {
        let dir = tempfile::tempdir().expect("tempdir");
        let members: &[(&str, &[u8])] = &[
            ("agent-1.0.0/etc/logrotate.d/agent", b"a logrotate rule"),
            ("agent-1.0.0/usr/bin/agent", b"the-program"),
        ];
        let mut out = File::create(dir.path().join("out")).expect("create");
        let refusals = [
            extract_tar_gz(&tar_gz(dir.path(), members), "agent", &mut out),
            extract_zip(&zip_archive(dir.path(), members), "agent", &mut out),
            extract_7z(&seven_z(dir.path(), members, None), "agent", &mut out, None),
        ];
        for refusal in refusals {
            let err = refusal.expect_err("ambiguous").to_string();
            assert!(err.contains("matches 2 members"), "{err}");
            assert!(
                err.contains("agent-1.0.0/etc/logrotate.d/agent")
                    && err.contains("agent-1.0.0/usr/bin/agent"),
                "{err}"
            );
        }

        // A directory of the program's name, ahead of it, is no candidate at all.
        let archive = tar_gz_with_dirs(
            dir.path(),
            &[
                ("agent-1.0.0/agent/", b""),
                ("agent-1.0.0/bin/agent", b"the-program"),
            ],
        );
        let out_path = dir.path().join("only");
        let mut only = File::create(&out_path).expect("create");
        extract_tar_gz(&archive, "agent", &mut only).expect("one file of that name");
        assert_eq!(std::fs::read(&out_path).expect("read"), b"the-program");
    }

    /// Only a regular file is a member in a `.zip` and a `.7z` too: a link or an anti-item of the
    /// program's name, ahead of the program, is no candidate, so it neither installs its target
    /// text nor makes the archive ambiguous; and an archive holding only such an entry has no
    /// member (PKG-signed-packages-and-delivery §55).
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_link_or_an_anti_item_is_no_member_in_a_zip_or_a_7z() {
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        let dir = tempfile::tempdir().expect("tempdir");

        // A zip whose first entry is a symbolic link named `agent`, then the program.
        let linked_zip = |name: &str, with_program: bool| {
            let path = dir.path().join(name);
            let mut writer = zip::ZipWriter::new(File::create(&path).expect("create"));
            let options = zip::write::SimpleFileOptions::default();
            writer
                .add_symlink("agent-1.0.0/agent", "/etc/passwd", options)
                .expect("link");
            if with_program {
                writer
                    .start_file("agent-1.0.0/bin/agent", options)
                    .expect("start");
                writer.write_all(b"the-program").expect("write");
            }
            writer.finish().expect("finish");
            path
        };
        // A 7z whose first entry is `agent` marked by `mark`, then the program.
        let marked_7z = |name: &str, mark: fn(&mut sevenz_rust2::ArchiveEntry), program: bool| {
            let path = dir.path().join(name);
            let mut writer = sevenz_rust2::ArchiveWriter::create(&path).expect("create");
            let mut suspect = sevenz_rust2::ArchiveEntry::new_file("agent-1.0.0/agent");
            suspect.has_stream = false;
            mark(&mut suspect);
            writer
                .push_archive_entry(suspect, None::<std::io::Cursor<&[u8]>>)
                .expect("push the suspect entry");
            if program {
                writer
                    .push_archive_entry(
                        sevenz_rust2::ArchiveEntry::new_file("agent-1.0.0/bin/agent"),
                        Some(std::io::Cursor::new(&b"the-program"[..])),
                    )
                    .expect("push the program");
            }
            writer.finish().expect("finish");
            path
        };
        let reparse: fn(&mut sevenz_rust2::ArchiveEntry) = |entry| {
            entry.has_windows_attributes = true;
            entry.windows_attributes = FILE_ATTRIBUTE_REPARSE_POINT;
        };
        let anti: fn(&mut sevenz_rust2::ArchiveEntry) = |entry| entry.is_anti_item = true;

        let extracted = |result: Result<u64, ArchiveError>, out: &Path| {
            result.expect("the one regular file is the member");
            std::fs::read(out).expect("read")
        };
        let out = dir.path().join("out");
        assert_eq!(
            extracted(
                extract_zip(
                    &linked_zip("link.zip", true),
                    "agent",
                    &mut File::create(&out).expect("create")
                ),
                &out
            ),
            b"the-program"
        );
        for (name, mark) in [("link.7z", reparse), ("anti.7z", anti)] {
            assert_eq!(
                extracted(
                    extract_7z(
                        &marked_7z(name, mark, true),
                        "agent",
                        &mut File::create(&out).expect("create"),
                        None
                    ),
                    &out
                ),
                b"the-program",
                "{name}"
            );
        }

        // Without the program, nothing of that name is a member.
        let mut sink = File::create(&out).expect("create");
        let refusals = [
            extract_zip(&linked_zip("only-link.zip", false), "agent", &mut sink),
            extract_7z(
                &marked_7z("only-link.7z", reparse, false),
                "agent",
                &mut sink,
                None,
            ),
            extract_7z(
                &marked_7z("only-anti.7z", anti, false),
                "agent",
                &mut sink,
                None,
            ),
        ];
        for refusal in refusals {
            let err = refusal
                .expect_err("no regular file of that name")
                .to_string();
            assert!(
                !err.contains("matches"),
                "no member, not an ambiguous one: {err}"
            );
        }
    }

    /// Builds a `.tar.gz` whose member name is written straight into the header, bypassing the
    /// `tar` crate's own refusal to *create* a `..` path — which is exactly what an archive from
    /// somewhere else may contain.
    fn tar_gz_with_raw_name(dir: &Path, name: &str, content: &[u8]) -> std::path::PathBuf {
        let path = dir.join("hostile.tar.gz");
        let file = File::create(&path).expect("create");
        let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
        let mut builder = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_size(content.len() as u64);
        header.set_mode(0o755);
        header.set_entry_type(tar::EntryType::Regular);
        {
            let raw = header.as_gnu_mut().expect("gnu header");
            raw.name[..name.len()].copy_from_slice(name.as_bytes());
        }
        header.set_cksum();
        builder.append(&header, content).expect("append");
        builder
            .into_inner()
            .expect("finish tar")
            .finish()
            .expect("finish gzip");
        path
    }

    /// A member whose stored path climbs out of any directory is written to *our* destination like
    /// any other: the archive never chooses where bytes land, so there is nothing to escape.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn an_escaping_member_path_still_lands_only_where_we_put_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let outside = dir.path().join("outside-marker");
        let archive = tar_gz_with_raw_name(dir.path(), "../../outside-marker", b"evil");

        let out_path = dir.path().join("out");
        let mut out = File::create(&out_path).expect("create");
        extract_tar_gz(&archive, "outside-marker", &mut out).expect("extract");

        assert_eq!(std::fs::read(&out_path).expect("read"), b"evil");
        assert!(
            !outside.exists(),
            "nothing was written where the archive asked"
        );
    }

    /// Builds a `.7z`, encrypted when a key is given — the shape an operator produces for an
    /// artifact that must not be readable wherever it is stored.
    fn seven_z(dir: &Path, members: &[(&str, &[u8])], key: Option<&str>) -> std::path::PathBuf {
        let aes = key.map(|key| {
            sevenz_rust2::encoder_options::AesEncoderOptions::new(sevenz_rust2::Password::from(key))
        });
        seven_z_with(dir, members, aes)
    }

    /// Builds a `.7z` encrypted with the given AES options, the salt and IV included, when there
    /// are any.
    fn seven_z_with(
        dir: &Path,
        members: &[(&str, &[u8])],
        aes: Option<sevenz_rust2::encoder_options::AesEncoderOptions>,
    ) -> std::path::PathBuf {
        let path = dir.join("release.7z");
        let mut writer = sevenz_rust2::ArchiveWriter::create(&path).expect("create");
        if let Some(aes) = aes {
            writer.set_content_methods(vec![aes.into(), sevenz_rust2::EncoderMethod::LZMA2.into()]);
        }
        for (name, content) in members {
            writer
                .push_archive_entry(
                    sevenz_rust2::ArchiveEntry::new_file(name),
                    Some(std::io::Cursor::new(*content)),
                )
                .expect("push");
        }
        writer.finish().expect("finish");
        path
    }

    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn detects_a_7z_by_its_signature() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = seven_z(dir.path(), &[("otelcol", b"binary")], None);
        assert_eq!(detect(&archive).expect("detect"), Kind::SevenZ);
    }

    #[test]
    fn extracts_a_member_from_a_plain_7z() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = seven_z(
            dir.path(),
            &[("docs/LICENSE", b"text"), ("bin/otelcol", b"the-program")],
            None,
        );
        let out_path = dir.path().join("out");
        let mut out = File::create(&out_path).expect("create");
        let written = extract_7z(&archive, "otelcol", &mut out, None).expect("extract");
        assert_eq!(written, b"the-program".len() as u64);
        assert_eq!(std::fs::read(&out_path).expect("read"), b"the-program");
    }

    /// The reason `.7z` is supported at all: the artifact is unreadable without the key, and the
    /// key lives only on the Agent (PKG-signed-packages-and-delivery).
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn an_encrypted_7z_opens_with_the_key_and_not_without_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = seven_z(dir.path(), &[("otelcol", b"the-program")], Some("s3cr3t"));

        let out_path = dir.path().join("out");
        let mut out = File::create(&out_path).expect("create");
        let written = extract_7z(&archive, "otelcol", &mut out, Some("s3cr3t"))
            .expect("the right key opens it");
        assert_eq!(written, b"the-program".len() as u64);
        assert_eq!(std::fs::read(&out_path).expect("read"), b"the-program");

        // No key at all, and the wrong key: each is named as such, so the caller can say what an
        // operator has to fix in its own words.
        let mut out = File::create(dir.path().join("out2")).expect("create");
        let err = extract_7z(&archive, "otelcol", &mut out, None).expect_err("no key");
        assert!(matches!(err, ArchiveError::KeyRequired), "{err}");

        let mut out = File::create(dir.path().join("out3")).expect("create");
        let err = extract_7z(&archive, "otelcol", &mut out, Some("wrong")).expect_err("wrong key");
        assert!(matches!(err, ArchiveError::WrongKey(_)), "{err}");
    }

    /// A wrong key fails as a wrong key even where `sevenz-rust2` reports a broken header. The
    /// crate checks no CRC over the header it decrypts, so about one wrong key in four thousand
    /// decrypts it to bytes that decompress without an error. With this salt and IV, found by
    /// search, the key `wrong` is one of them. Without the second open of `open_7z`, the Client
    /// would tell an operator with the wrong key that the archive is broken.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_wrong_key_that_decrypts_the_header_to_noise_is_named_a_wrong_key() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut aes = sevenz_rust2::encoder_options::AesEncoderOptions::new(
            sevenz_rust2::Password::from("s3cr3t"),
        );
        aes.salt = [0; 16];
        aes.iv = [0; 16];
        aes.iv[..4].copy_from_slice(&5298u32.to_le_bytes());
        let archive = seven_z_with(dir.path(), &[("otelcol", b"the-program")], Some(aes));

        // The case this test decides: the crate itself misnames the wrong key. Once a release of
        // the crate names it, this fails, and the second open in `open_7z` can go. It fails, too,
        // when a release of the crate encodes the header otherwise, so that this IV decrypts it to
        // other noise: whoever takes that release searches a new IV or drops this test.
        let crate_says =
            sevenz_rust2::ArchiveReader::open(&archive, sevenz_rust2::Password::from("wrong"))
                .err()
                .expect("the wrong key does not open it");
        assert!(
            !matches!(crate_says, sevenz_rust2::Error::MaybeBadPassword(_)),
            "{crate_says:?}"
        );

        let mut out = File::create(dir.path().join("out")).expect("create");
        let err = extract_7z(&archive, "otelcol", &mut out, Some("wrong")).expect_err("wrong key");
        assert!(matches!(err, ArchiveError::WrongKey(_)), "{err}");

        let mut out = File::create(dir.path().join("out2")).expect("create");
        extract_7z(&archive, "otelcol", &mut out, Some("s3cr3t")).expect("the right key opens it");
    }

    #[test]
    fn a_member_past_the_limit_is_refused_rather_than_written() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = tar_gz(dir.path(), &[("otelcol", &[0u8; 4096])]);
        let out_path = dir.path().join("out");
        let mut out = File::create(&out_path).expect("create");

        let err = chain(
            &extract_tar_gz_within(&archive, "otelcol", &mut out, 1024)
                .expect_err("past the limit"),
        );
        assert!(err.contains("limit"), "{err}");
        // Whatever was written before the limit hit is left for the caller to discard; what
        // matters is that the copy stopped instead of running to the end.
        out.seek(std::io::SeekFrom::Start(0)).expect("seek");
        assert!(
            std::fs::metadata(&out_path).expect("stat").len() <= 1024 + 64 * 1024,
            "the copy stopped near the limit"
        );
    }

    /// The unit of the bomb guard: sizes accrue and the ceiling is `>`, so a total exactly at the
    /// limit passes and the first byte over is refused — the same rule the listing and skip paths
    /// apply from the header before decompressing.
    #[test]
    fn the_decompression_budget_refuses_only_past_the_limit() {
        let mut total = 0;
        assert!(accrue_within(&mut total, 600, 1024).is_ok());
        assert!(
            accrue_within(&mut total, 424, 1024).is_ok(),
            "exactly at the limit is fine"
        );
        let err = accrue_within(&mut total, 1, 1024)
            .expect_err("one byte past is refused")
            .to_string();
        assert!(err.contains("decompression bomb"), "{err}");
        // A single member whose header alone claims more than the ceiling: refused before its data.
        let mut fresh = 0;
        assert!(accrue_within(&mut fresh, u64::MAX, 1024).is_err());
    }

    /// A `.tar.gz` whose first record is a GNU long name of `name_len` bytes `a`, naming the one
    /// member after it. The tar parser reads such a record into memory itself and never yields it
    /// as an entry.
    fn tar_gz_with_long_name(dir: &Path, name_len: u64) -> std::path::PathBuf {
        let path = dir.join("long-name.tar.gz");
        let file = File::create(&path).expect("create");
        let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
        let mut builder = tar::Builder::new(encoder);
        let mut long = tar::Header::new_gnu();
        long.as_gnu_mut().expect("gnu").name[..13].copy_from_slice(b"././@LongLink");
        long.set_entry_type(tar::EntryType::GNULongName);
        long.set_size(name_len);
        long.set_cksum();
        builder
            .append(&long, std::io::repeat(b'a').take(name_len))
            .expect("long name");
        let mut header = tar::Header::new_gnu();
        header.set_size(11);
        header.set_mode(0o755);
        header.set_cksum();
        builder
            .append_data(&mut header, "otelcol", &b"the-program"[..])
            .expect("append");
        builder
            .into_inner()
            .expect("finish tar")
            .finish()
            .expect("finish gzip");
        path
    }

    /// A record the tar parser consumes on its own — a GNU long name, a PAX header — is read under
    /// the same bound as the members: one past the unpacked limit and the room for the tar's own
    /// headers refuses the archive, on the single-member and the tree path alike, instead of being
    /// inflated into memory.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_hidden_record_past_the_bound_refuses_the_archive() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = tar_gz_with_long_name(dir.path(), 1024 + TAR_OVERHEAD_BYTES + 1);
        let mut out = File::create(dir.path().join("out")).expect("create");
        let err = chain(
            &extract_tar_gz_within(&archive, "otelcol", &mut out, 1024)
                .expect_err("a long name past the bound"),
        );
        assert!(err.contains("decompression bomb"), "{err}");
        let err = chain(
            &extract_tree_tar_gz_within(
                &archive,
                Path::new("otelcol"),
                &[],
                &dir.path().join("tree"),
                1024,
            )
            .expect_err("a long name past the bound"),
        );
        assert!(err.contains("decompression bomb"), "{err}");

        // Within the bound the same shape is an ordinary archive, the long name naming the member.
        let fits = tar_gz_with_long_name(dir.path(), 100);
        let mut out = File::create(dir.path().join("out")).expect("create");
        extract_tar_gz_within(&fits, &"a".repeat(100), &mut out, 1024).expect("within the bound");
    }

    /// A member whose declared size lies ahead of the wanted one is refused before it is skipped —
    /// so a bomb hidden in front of the target cannot be decompressed just to walk past it. Proven
    /// with a small `limit`: the junk member alone exceeds it, and extraction stops before the
    /// target it precedes.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_bomb_ahead_of_the_target_is_refused_before_it_is_skipped() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = tar_gz(
            dir.path(),
            &[("junk", &[0u8; 4096]), ("otelcol", b"the-program")],
        );
        let out_path = dir.path().join("out");
        let mut out = File::create(&out_path).expect("create");

        let err = extract_tar_gz_within(&archive, "otelcol", &mut out, 1024)
            .expect_err("the junk member trips the budget before the target is reached")
            .to_string();
        assert!(err.contains("decompression bomb"), "{err}");
    }

    /// The tree listing bounds decompression the same way: an archive whose members sum past the
    /// budget is refused while it is merely being validated, before extraction decodes anything.
    #[test]
    fn a_tree_whose_members_exceed_the_budget_is_refused_on_listing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = tar_gz(
            dir.path(),
            &[
                ("app/bin/fluent-bit", &[0u8; 3072]),
                ("app/lib/big.so", &[0u8; 3072]),
            ],
        );
        let dest = dir.path().join("dest");

        let err =
            extract_tree_tar_gz_within(&archive, Path::new("bin/fluent-bit"), &[], &dest, 4096)
                .expect_err("the members sum past the budget")
                .to_string();
        assert!(err.contains("decompression bomb"), "{err}");
    }

    // ── Trees (PKG-signed-packages-and-delivery) ────────────────────────────────────────────────────────

    /// A release as agents actually ship: the program, the shared objects it loads, and a data
    /// file, all under one version-named directory.
    fn release(dir: &Path, wrapper: &str) -> std::path::PathBuf {
        tar_gz_at(
            &dir.join(format!("{wrapper}.tar.gz")),
            &[
                (&format!("{wrapper}/bin/fluent-bit"), b"the-program"),
                (&format!("{wrapper}/lib/libcrypto.so.3"), b"a-shared-object"),
                (&format!("{wrapper}/etc/parsers.conf"), b"parsers"),
            ],
        )
    }

    fn dest(dir: &Path) -> std::path::PathBuf {
        let dest = dir.join("unpacked");
        std::fs::create_dir_all(&dest).expect("create the destination");
        dest
    }

    /// The whole point: everything lands, keeping its place relative to the program.
    #[test]
    fn a_tree_lands_whole_with_the_wrapper_directory_dropped() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = release(dir.path(), "fluent-bit-3.1.0");
        let dest = dest(dir.path());

        let summary = extract_tree_tar_gz(&archive, Path::new("bin/fluent-bit"), &[], &dest)
            .expect("unpack the tree");

        assert_eq!(summary.files, 3, "every member is written");
        assert_eq!(summary.skipped, 0);
        assert_eq!(
            std::fs::read(dest.join("bin/fluent-bit")).expect("the program"),
            b"the-program"
        );
        assert_eq!(
            std::fs::read(dest.join("lib/libcrypto.so.3")).expect("the shared object"),
            b"a-shared-object",
            "the libraries the program loads come with it — the reason a tree exists at all"
        );
        assert_eq!(
            std::fs::read(dest.join("etc/parsers.conf")).expect("the data file"),
            b"parsers"
        );
    }

    /// The next release renames the wrapper, and the configuration must not have to follow it —
    /// that drift is what CLT-plugins-act-through-the-core exists to make unspellable, and it applies here too.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn the_same_program_path_finds_the_program_under_any_wrapper() {
        let dir = tempfile::tempdir().expect("tempdir");
        let program_path = Path::new("bin/fluent-bit");

        for wrapper in ["fluent-bit-3.1.0", "fluent-bit-4.0.0-linux-amd64"] {
            let archive = release(dir.path(), wrapper);
            let dest = dir.path().join(format!("out-{wrapper}"));
            std::fs::create_dir_all(&dest).expect("create");
            extract_tree_tar_gz(&archive, program_path, &[], &dest).expect("unpack");
            assert_eq!(
                std::fs::read(dest.join("bin/fluent-bit")).expect("the program"),
                b"the-program",
                "{wrapper} resolved to the same layout"
            );
        }
    }

    /// A member beside the wrapper is not part of the tree. Dropping it is right; dropping it
    /// silently is not, so it is counted and the caller logs the count.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn members_outside_the_programs_own_directory_are_left_out_and_counted() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = tar_gz(
            dir.path(),
            &[
                ("LICENSE", b"text"),
                ("fluent-bit-3.1.0/bin/fluent-bit", b"the-program"),
            ],
        );
        let dest = dest(dir.path());

        let summary =
            extract_tree_tar_gz(&archive, Path::new("bin/fluent-bit"), &[], &dest).expect("unpack");

        assert_eq!(summary.files, 1);
        assert_eq!(summary.skipped, 1);
        assert!(!dest.join("LICENSE").exists());
    }

    /// The property the single-member path had for free and this one has to earn: an archive that
    /// names a path outside the destination is refused *whole*, before anything is written.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_member_that_climbs_out_refuses_the_archive_before_writing_anything() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = tar_gz_with_raw_name(dir.path(), "../../etc/cron.d/x", b"pwned");
        let dest = dest(dir.path());

        let err = extract_tree_tar_gz(&archive, Path::new("bin/fluent-bit"), &[], &dest)
            .expect_err("must be refused")
            .to_string();

        assert!(err.contains("climbs out"), "{err}");
        assert_eq!(
            std::fs::read_dir(&dest).expect("read").count(),
            0,
            "nothing is written from an archive that tried"
        );
    }

    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn an_absolute_member_refuses_the_archive() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = tar_gz_with_raw_name(dir.path(), "/etc/cron.d/x", b"pwned");
        let dest = dest(dir.path());

        let err = extract_tree_tar_gz(&archive, Path::new("bin/fluent-bit"), &[], &dest)
            .expect_err("must be refused")
            .to_string();

        assert!(err.contains("absolute"), "{err}");
        assert_eq!(std::fs::read_dir(&dest).expect("read").count(), 0);
    }

    /// A link is the one member the path check cannot judge, because what it names is not where it
    /// goes — so its mere presence refuses the archive.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_link_member_refuses_the_archive() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("linked.tar.gz");
        {
            let file = File::create(&path).expect("create");
            let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
            let mut builder = tar::Builder::new(encoder);
            let mut program = tar::Header::new_gnu();
            program.set_size(11);
            program.set_mode(0o755);
            program.set_cksum();
            builder
                .append_data(&mut program, "app/bin/fluent-bit", &b"the-program"[..])
                .expect("append");
            let mut link = tar::Header::new_gnu();
            link.set_size(0);
            link.set_mode(0o777);
            link.set_entry_type(tar::EntryType::Symlink);
            builder
                .append_link(&mut link, "app/lib/passwd", "/etc/passwd")
                .expect("append the link");
            builder
                .into_inner()
                .expect("finish tar")
                .finish()
                .expect("finish gzip");
        }
        let dest = dest(dir.path());

        let err = extract_tree_tar_gz(&path, Path::new("bin/fluent-bit"), &[], &dest)
            .expect_err("must be refused")
            .to_string();

        assert!(err.contains("its kind does not name"), "{err}");
        assert!(
            err.contains(r#""app/lib/passwd" -> "/etc/passwd""#),
            "{err}"
        );
        assert_eq!(std::fs::read_dir(&dest).expect("read").count(), 0);
    }

    /// One entry of a test tree: a file with its bytes, or a symbolic link with its target.
    enum Entry<'a> {
        File(&'a str, &'a [u8]),
        Link(&'a str, &'a str),
    }

    fn tree_tar_gz(path: &Path, entries: &[Entry<'_>]) {
        let file = File::create(path).expect("create");
        let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
        let mut builder = tar::Builder::new(encoder);
        for entry in entries {
            let mut header = tar::Header::new_gnu();
            match entry {
                Entry::File(name, bytes) => {
                    header.set_size(bytes.len() as u64);
                    header.set_mode(0o755);
                    header.set_cksum();
                    builder
                        .append_data(&mut header, name, *bytes)
                        .expect("append");
                }
                Entry::Link(name, target) => {
                    header.set_size(0);
                    header.set_mode(0o777);
                    header.set_entry_type(tar::EntryType::Symlink);
                    builder
                        .append_link(&mut header, name, target)
                        .expect("append the link");
                }
            }
        }
        builder
            .into_inner()
            .expect("finish tar")
            .finish()
            .expect("finish gzip");
    }

    const LOADER: KeptLink = KeptLink {
        path: "runtime/lib64/ld-linux-x86-64.so.2",
        target: "/lib64/ld-linux-x86-64.so.2",
    };

    const LOADER_ENTRY: Entry<'static> = Entry::Link(
        "app/runtime/lib64/ld-linux-x86-64.so.2",
        "/lib64/ld-linux-x86-64.so.2",
    );

    /// A link the kind names by its exact path in the tree and its exact target is created as
    /// that link; the program and the files beside it land as ever.
    /// Verifies: PKG-signed-packages-and-delivery
    #[cfg(unix)]
    #[test]
    fn a_link_the_kind_keeps_is_created_as_that_link() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("kept.tar.gz");
        tree_tar_gz(
            &path,
            &[
                Entry::File("app/AppRun", b"the-program"),
                LOADER_ENTRY,
                Entry::File("app/runtime/lib/libc.so.6", b"a-library"),
            ],
        );
        let dest = dest(dir.path());

        let summary =
            extract_tree_tar_gz(&path, Path::new("AppRun"), &[LOADER], &dest).expect("unpack");

        assert_eq!(summary.files, 2, "{summary:?}");
        let link = dest.join("runtime/lib64/ld-linux-x86-64.so.2");
        assert!(std::fs::symlink_metadata(&link)
            .expect("the link")
            .file_type()
            .is_symlink());
        assert_eq!(
            std::fs::read_link(&link).expect("its target"),
            Path::new("/lib64/ld-linux-x86-64.so.2")
        );
        assert_eq!(
            std::fs::read(dest.join("AppRun")).expect("program"),
            b"the-program"
        );
    }

    /// Every other link refuses the whole archive before anything is written: one the kind does
    /// not name, a named path with another target, the named target at another path, a relative
    /// link, one outside the program's directory, and a member at or beneath a kept link, which
    /// would be written through it.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_link_the_kind_does_not_keep_refuses_the_archive() {
        let cases: [(&str, &str, Vec<Entry<'_>>, &str); 7] = [
            (
                "an unnamed absolute link",
                "AppRun",
                vec![Entry::Link("app/lib/passwd", "/etc/passwd"), LOADER_ENTRY],
                r#""app/lib/passwd" -> "/etc/passwd""#,
            ),
            (
                "a named path with another target",
                "AppRun",
                vec![Entry::Link(
                    "app/runtime/lib64/ld-linux-x86-64.so.2",
                    "/etc/passwd",
                )],
                r#""app/runtime/lib64/ld-linux-x86-64.so.2" -> "/etc/passwd""#,
            ),
            (
                "the named target at another path",
                "AppRun",
                vec![Entry::Link(
                    "app/runtime/lib/ld-linux-x86-64.so.2",
                    "/lib64/ld-linux-x86-64.so.2",
                )],
                "its kind does not name",
            ),
            (
                "a relative link",
                "AppRun",
                vec![Entry::Link("app/lib/up", "../AppRun")],
                r#""app/lib/up" -> "../AppRun""#,
            ),
            (
                "a kept link outside the program's directory",
                "AppRun",
                vec![Entry::Link(
                    "other/runtime/lib64/ld-linux-x86-64.so.2",
                    "/lib64/ld-linux-x86-64.so.2",
                )],
                "its kind does not name",
            ),
            (
                "a member beneath a kept link",
                "AppRun",
                vec![
                    LOADER_ENTRY,
                    Entry::File("app/runtime/lib64/ld-linux-x86-64.so.2/x", b"through"),
                ],
                "at or beneath the link",
            ),
            (
                "a file at a kept link's path",
                "AppRun",
                vec![
                    LOADER_ENTRY,
                    Entry::File("app/runtime/lib64/ld-linux-x86-64.so.2", b"over"),
                ],
                "at or beneath the link",
            ),
        ];
        for (n, (case, program, links, says)) in cases.into_iter().enumerate() {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join(format!("case-{n}.tar.gz"));
            let mut entries = vec![Entry::File("app/AppRun", b"the-program")];
            entries.extend(links);
            tree_tar_gz(&path, &entries);
            let dest = dest(dir.path());
            let err = extract_tree_tar_gz(&path, Path::new(program), &[LOADER], &dest)
                .expect_err(case)
                .to_string();
            assert!(err.contains(says), "{case}: {err}");
            assert_eq!(
                std::fs::read_dir(&dest).expect("read").count(),
                0,
                "{case}: nothing is written"
            );
        }
    }

    /// The other kind of link, which tar spells with its own entry type: it names an existing
    /// member rather than a path on the host, and is refused by the same rule for the same reason —
    /// where its bytes end up is not decided by where the member goes.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_hard_link_member_refuses_the_archive() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("hardlinked.tar.gz");
        {
            let file = File::create(&path).expect("create");
            let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
            let mut builder = tar::Builder::new(encoder);
            let mut program = tar::Header::new_gnu();
            program.set_size(11);
            program.set_mode(0o755);
            program.set_cksum();
            builder
                .append_data(&mut program, "app/bin/fluent-bit", &b"the-program"[..])
                .expect("append");
            let mut link = tar::Header::new_gnu();
            link.set_size(0);
            link.set_mode(0o644);
            link.set_entry_type(tar::EntryType::Link);
            builder
                .append_link(&mut link, "app/lib/second-name", "app/bin/fluent-bit")
                .expect("append the hard link");
            builder
                .into_inner()
                .expect("finish tar")
                .finish()
                .expect("finish gzip");
        }
        let dest = dest(dir.path());

        let err = extract_tree_tar_gz(&path, Path::new("bin/fluent-bit"), &[], &dest)
            .expect_err("must be refused")
            .to_string();

        assert!(err.contains("not a file or a directory"), "{err}");
        assert_eq!(std::fs::read_dir(&dest).expect("read").count(), 0);
    }

    /// The member bound (PKG-signed-packages-and-delivery). An archive of a hundred thousand empty files is not an agent,
    /// and the count refuses it in the listing pass — before any path is turned into a write.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn an_archive_of_too_many_members_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("many.tar.gz");
        {
            let file = File::create(&path).expect("create");
            let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
            let mut builder = tar::Builder::new(encoder);
            for i in 0..=MAX_TREE_MEMBERS {
                let mut header = tar::Header::new_gnu();
                header.set_size(0);
                header.set_mode(0o644);
                header.set_cksum();
                builder
                    .append_data(&mut header, format!("app/lib/plugin-{i}.so"), &b""[..])
                    .expect("append");
            }
            builder
                .into_inner()
                .expect("finish tar")
                .finish()
                .expect("finish gzip");
        }
        let dest = dest(dir.path());

        let err = extract_tree_tar_gz(&path, Path::new("bin/fluent-bit"), &[], &dest)
            .expect_err("must be refused")
            .to_string();

        assert!(err.contains("more than"), "{err}");
        assert_eq!(
            std::fs::read_dir(&dest).expect("read").count(),
            0,
            "the count is reached before anything is written"
        );
    }

    /// The byte bound is across the *whole* tree, not per member: three members no one of which is
    /// large enough to refuse on its own still stop at the budget. What was written by then is the
    /// caller's staging directory, which it removes — the point here is that the copy stopped.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_tree_that_outgrows_the_total_budget_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = tar_gz_at(
            &dir.path().join("fat.tar.gz"),
            &[
                ("app/bin/fluent-bit", &[0u8; 2048]),
                ("app/lib/libcrypto.so.3", &[0u8; 2048]),
                ("app/lib/libssl.so.3", &[0u8; 2048]),
            ],
        );
        let dest = dest(dir.path());

        let err =
            extract_tree_tar_gz_within(&archive, Path::new("bin/fluent-bit"), &[], &dest, 4096)
                .expect_err("past the total limit")
                .to_string();

        // Caught while the tree is listed — before extraction decodes anything — because the
        // declared sizes already sum past the budget. No member is near the budget on its own, so a
        // per-member bound would have let the whole tree through.
        assert!(err.contains("decompression bomb"), "{err}");
        extract_tree_tar_gz_within(&archive, Path::new("bin/fluent-bit"), &[], &dest, 16 * 1024)
            .expect("the same tree fits in a budget that admits all of it");
    }

    /// A `.7z` carries neither tar's entry types nor its modes, so the same two refusals are read
    /// out of Windows attributes instead: a reparse point is a link by another name, and an
    /// anti-item is a deletion wearing a member's clothes. Both refuse the whole archive.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_7z_member_that_is_a_link_or_an_anti_item_refuses_the_archive() {
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        let dir = tempfile::tempdir().expect("tempdir");

        let write = |path: &Path, mark: fn(&mut sevenz_rust2::ArchiveEntry)| {
            let mut writer = sevenz_rust2::ArchiveWriter::create(path).expect("create");
            writer
                .push_archive_entry(
                    sevenz_rust2::ArchiveEntry::new_file("app/bin/fluent-bit"),
                    Some(std::io::Cursor::new(&b"the-program"[..])),
                )
                .expect("push the program");
            let mut suspect = sevenz_rust2::ArchiveEntry::new_file("app/lib/passwd");
            mark(&mut suspect);
            writer
                .push_archive_entry(suspect, None::<std::io::Cursor<&[u8]>>)
                .expect("push the suspect member");
            writer.finish().expect("finish");
        };

        let linked = dir.path().join("linked.7z");
        write(&linked, |entry| {
            entry.has_stream = false;
            entry.has_windows_attributes = true;
            entry.windows_attributes = FILE_ATTRIBUTE_REPARSE_POINT;
        });
        let dest = dest(dir.path());
        let err = extract_tree_7z(&linked, Path::new("bin/fluent-bit"), &dest, None)
            .expect_err("a link must be refused")
            .to_string();
        assert!(err.contains("holds a link"), "{err}");
        assert_eq!(std::fs::read_dir(&dest).expect("read").count(), 0);

        let anti = dir.path().join("anti.7z");
        write(&anti, |entry| {
            entry.has_stream = false;
            entry.is_anti_item = true;
        });
        let err = extract_tree_7z(&anti, Path::new("bin/fluent-bit"), &dest, None)
            .expect_err("an anti-item must be refused")
            .to_string();
        assert!(err.contains("anti-item"), "{err}");
        assert_eq!(std::fs::read_dir(&dest).expect("read").count(), 0);
    }

    /// Both ways `program_path` can fail to name one member, each answered with what the operator
    /// needs to fix it — quoted the way the archive spells a member, `/` and all, on every platform.
    /// The value being written from this message is one string for the whole fleet, so a Windows
    /// host answering with backslashes would be inviting a configuration that only works there.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn no_match_and_an_ambiguous_match_are_both_refused_by_name() {
        let dir = tempfile::tempdir().expect("tempdir");
        let dest = dest(dir.path());

        let archive = release(dir.path(), "fluent-bit-3.1.0");
        let err = extract_tree_tar_gz(&archive, Path::new("bin/fluentbit"), &[], &dest)
            .expect_err("no such member")
            .to_string();
        assert!(err.contains("bin/fluentbit"), "{err}");
        assert!(
            err.contains("bin/fluent-bit"),
            "names what it does hold: {err}"
        );

        let ambiguous = tar_gz_at(
            &dir.path().join("two.tar.gz"),
            &[
                ("a/bin/fluent-bit", b"one"),
                ("b/bin/fluent-bit", b"another"),
            ],
        );
        let err = extract_tree_tar_gz(&ambiguous, Path::new("bin/fluent-bit"), &[], &dest)
            .expect_err("ambiguous")
            .to_string();
        assert!(err.contains("matches 2 members"), "{err}");
        assert!(
            err.contains("a/bin/fluent-bit") && err.contains("b/bin/fluent-bit"),
            "{err}"
        );
    }

    /// A tar carries modes, and a tree needs them: a helper beside the program is executable only
    /// if the archive said so.
    /// Verifies: PKG-signed-packages-and-delivery, CLT-accounts-network-and-sysusers
    #[cfg(unix)]
    #[test]
    fn a_tree_keeps_the_modes_the_archive_carried() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("modes.tar.gz");
        {
            let file = File::create(&path).expect("create");
            let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
            let mut builder = tar::Builder::new(encoder);
            for (name, mode, content) in [
                ("app/bin/fluent-bit", 0o755, &b"the-program"[..]),
                ("app/etc/parsers.conf", 0o644, &b"parsers"[..]),
            ] {
                let mut header = tar::Header::new_gnu();
                header.set_size(content.len() as u64);
                header.set_mode(mode);
                header.set_cksum();
                builder
                    .append_data(&mut header, name, content)
                    .expect("append");
            }
            builder
                .into_inner()
                .expect("finish tar")
                .finish()
                .expect("finish gzip");
        }
        let dest = dest(dir.path());

        extract_tree_tar_gz(&path, Path::new("bin/fluent-bit"), &[], &dest).expect("unpack");

        let mode = |p: &str| {
            std::fs::metadata(dest.join(p))
                .expect("stat")
                .permissions()
                .mode()
                & 0o777
        };
        assert_eq!(mode("bin/fluent-bit"), 0o755);
        assert_eq!(mode("etc/parsers.conf"), 0o644);
    }

    /// A member's mode lands without the group's and others' write bits, whatever the archive
    /// said: `0777` lands `0755`, `0666` lands `0644`, `0775` lands `0755`.
    /// Verifies: CLT-accounts-network-and-sysusers
    #[cfg(unix)]
    #[test]
    fn a_tree_member_never_lands_writable_by_group_or_others() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("writable.tar.gz");
        {
            let file = File::create(&path).expect("create");
            let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
            let mut builder = tar::Builder::new(encoder);
            for (name, mode, content) in [
                ("app/bin/agent", 0o777, &b"the-program"[..]),
                ("app/etc/agent.conf", 0o666, &b"settings"[..]),
                ("app/bin/helper", 0o775, &b"a-helper"[..]),
            ] {
                let mut header = tar::Header::new_gnu();
                header.set_size(content.len() as u64);
                header.set_mode(mode);
                header.set_cksum();
                builder
                    .append_data(&mut header, name, content)
                    .expect("append");
            }
            builder
                .into_inner()
                .expect("finish tar")
                .finish()
                .expect("finish gzip");
        }
        let dest = dest(dir.path());

        extract_tree_tar_gz(&path, Path::new("bin/agent"), &[], &dest).expect("unpack");

        let mode = |p: &str| {
            std::fs::metadata(dest.join(p))
                .expect("stat")
                .permissions()
                .mode()
                & 0o7777
        };
        assert_eq!(mode("bin/agent"), 0o755);
        assert_eq!(mode("etc/agent.conf"), 0o644);
        assert_eq!(mode("bin/helper"), 0o755);
    }

    // ── The entry points ──────────────────────────────────────────────────────────────────

    /// The two entry points open every container by what `detect` finds, the key reaching an
    /// encrypted `.7z`, and refuse the program itself as no archive.
    #[test]
    fn the_entry_points_choose_the_container_themselves() {
        let dir = tempfile::tempdir().expect("tempdir");
        let members: &[(&str, &[u8])] = &[("pkg/bin/agent", b"the-program")];
        let archives = [
            (tar_gz(dir.path(), members), None),
            (seven_z(dir.path(), members, Some("s3cret")), Some("s3cret")),
            (zip_archive(dir.path(), members), None),
        ];
        for (n, (archive, key)) in archives.iter().enumerate() {
            let out_path = dir.path().join(format!("member-{n}"));
            let mut out = File::create(&out_path).expect("create");
            assert_eq!(
                extract(archive, "agent", &mut out, *key).ok(),
                Some(11),
                "{archive:?}"
            );
            assert_eq!(std::fs::read(&out_path).expect("read"), b"the-program");

            let tree = dir.path().join(format!("tree-{n}"));
            std::fs::create_dir_all(&tree).expect("create");
            let summary =
                extract_tree(archive, Path::new("bin/agent"), &[], &tree, *key).expect("the tree");
            assert_eq!(summary.files, 1, "{archive:?}");
            assert_eq!(
                std::fs::read(tree.join("bin/agent")).expect("read"),
                b"the-program"
            );
        }

        let raw = dir.path().join("agent");
        std::fs::write(&raw, b"the-program").expect("write");
        let mut out = File::create(dir.path().join("out")).expect("create");
        let refused = extract(&raw, "agent", &mut out, None)
            .expect_err("no archive")
            .to_string();
        assert!(refused.contains("not an archive"), "{refused}");
        let refused = extract_tree(&raw, Path::new("agent"), &[], dir.path(), None)
            .expect_err("no archive")
            .to_string();
        assert!(refused.contains("not an archive"), "{refused}");
    }

    // ── Zip (PKG-signed-packages-and-delivery §62) ──────────────────────────────────────────────────────────

    /// Builds a `.zip` holding `members` — (path inside the archive, contents). A name ending in
    /// `/` becomes a directory entry, the way zip spells one.
    fn zip_archive(dir: &Path, members: &[(&str, &[u8])]) -> std::path::PathBuf {
        let path = dir.join("release.zip");
        let file = File::create(&path).expect("create");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, content) in members {
            if name.ends_with('/') {
                writer.add_directory(*name, options).expect("directory");
                continue;
            }
            writer.start_file(*name, options).expect("start");
            writer.write_all(content).expect("write");
        }
        writer.finish().expect("finish");
        path
    }

    /// Builds a single-member **stored** zip byte by byte, so a test can write what no honest
    /// packer would: a traversal in the member name, a link in the attributes, the encryption
    /// flag. `made_by` is the central directory's version-made-by field (`3 << 8` marks unix,
    /// which is what makes `external` carry a mode); `flags` bit 0 is the encryption flag.
    fn raw_zip(
        path: &Path,
        name: &str,
        content: &[u8],
        flags: u16,
        made_by: u16,
        external: u32,
    ) -> std::path::PathBuf {
        let mut crc = flate2::Crc::new();
        crc.update(content);
        let crc = crc.sum();
        let (name_len, size) = (name.len() as u16, content.len() as u32);

        let mut bytes: Vec<u8> = Vec::new();
        let put16 = |b: &mut Vec<u8>, v: u16| b.extend_from_slice(&v.to_le_bytes());
        let put32 = |b: &mut Vec<u8>, v: u32| b.extend_from_slice(&v.to_le_bytes());
        // Local file header.
        put32(&mut bytes, 0x0403_4b50);
        put16(&mut bytes, 20); // version needed
        put16(&mut bytes, flags);
        put16(&mut bytes, 0); // stored
        put16(&mut bytes, 0); // time
        put16(&mut bytes, 0); // date
        put32(&mut bytes, crc);
        put32(&mut bytes, size);
        put32(&mut bytes, size);
        put16(&mut bytes, name_len);
        put16(&mut bytes, 0); // extra
        bytes.extend_from_slice(name.as_bytes());
        bytes.extend_from_slice(content);
        // Central directory.
        let central_offset = bytes.len() as u32;
        put32(&mut bytes, 0x0201_4b50);
        put16(&mut bytes, made_by);
        put16(&mut bytes, 20);
        put16(&mut bytes, flags);
        put16(&mut bytes, 0);
        put16(&mut bytes, 0);
        put16(&mut bytes, 0);
        put32(&mut bytes, crc);
        put32(&mut bytes, size);
        put32(&mut bytes, size);
        put16(&mut bytes, name_len);
        put16(&mut bytes, 0); // extra
        put16(&mut bytes, 0); // comment
        put16(&mut bytes, 0); // disk start
        put16(&mut bytes, 0); // internal attributes
        put32(&mut bytes, external);
        put32(&mut bytes, 0); // local header offset
        bytes.extend_from_slice(name.as_bytes());
        let central_size = bytes.len() as u32 - central_offset;
        // End of central directory.
        put32(&mut bytes, 0x0605_4b50);
        put16(&mut bytes, 0);
        put16(&mut bytes, 0);
        put16(&mut bytes, 1);
        put16(&mut bytes, 1);
        put32(&mut bytes, central_size);
        put32(&mut bytes, central_offset);
        put16(&mut bytes, 0);
        std::fs::write(path, bytes).expect("write the zip");
        path.to_path_buf()
    }

    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn detects_a_zip_by_its_signature_and_an_empty_one_too() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = zip_archive(dir.path(), &[("example-agent.bat", b"wrapper")]);
        assert_eq!(detect(&archive).expect("detect"), Kind::Zip);

        // An empty zip is nothing but the end-of-central-directory marker. Detecting it as a zip
        // turns it into "holds no member" instead of a broken install of the marker bytes.
        let empty = dir.path().join("empty.zip");
        let mut bytes = vec![0x50, 0x4b, 0x05, 0x06];
        bytes.extend_from_slice(&[0u8; 18]);
        std::fs::write(&empty, bytes).expect("write");
        assert_eq!(detect(&empty).expect("detect"), Kind::Zip);
        let mut out = File::create(dir.path().join("out")).expect("create");
        let err = extract_zip(&empty, "anything", &mut out)
            .expect_err("nothing inside")
            .to_string();
        assert!(err.contains("holds no member"), "{err}");
    }

    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn extracts_the_named_member_from_a_zip_wherever_the_archive_keeps_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = zip_archive(
            dir.path(),
            &[
                ("LICENSE", b"text"),
                (
                    "example-agent/runtime/bin/example-agent.exe",
                    b"the-program",
                ),
            ],
        );
        let out_path = dir.path().join("out");
        let mut out = File::create(&out_path).expect("create");
        let written = extract_zip(&archive, "example-agent.exe", &mut out).expect("extract");
        assert_eq!(written, b"the-program".len() as u64);
        assert_eq!(std::fs::read(&out_path).expect("read"), b"the-program");

        let mut out = File::create(dir.path().join("out2")).expect("create");
        let err = extract_zip(&archive, "nope.exe", &mut out)
            .expect_err("no such member")
            .to_string();
        assert!(err.contains("LICENSE"), "names what it holds: {err}");
    }

    /// The case PKG-signed-packages-and-delivery §62 adds the format for: a portable zip, taken as published — the
    /// tree lands whole, directory entries and all, with the member outside counted as skipped.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_zip_tree_lands_whole_with_the_wrapper_directory_dropped() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = zip_archive(
            dir.path(),
            &[
                ("stray-readme", b"outside"),
                ("example-agent/etc/", b""),
                ("example-agent/etc/agent.conf", b"server ="),
                (
                    "example-agent/runtime/bin/example-agent.exe",
                    b"the-program",
                ),
                ("example-agent/runtime/bin/example-agent", b"the-script"),
            ],
        );
        let dest = dest(dir.path());

        let summary = extract_tree_zip(&archive, Path::new("runtime/bin/example-agent.exe"), &dest)
            .expect("unpack the tree");

        assert_eq!(summary.files, 3, "every file member is written");
        assert_eq!(
            summary.skipped, 1,
            "the stray member is counted, not silent"
        );
        assert_eq!(
            std::fs::read(dest.join("runtime/bin/example-agent.exe")).expect("the program"),
            b"the-program"
        );
        assert_eq!(
            std::fs::read(dest.join("etc/agent.conf")).expect("the config"),
            b"server ="
        );
        assert!(!dest.join("stray-readme").exists());
    }

    /// The same refusals the other containers earn, read from what zip has: the name for the
    /// traversal, the unix mode in the external attributes for the link, the flag bit for
    /// encryption — each refusing the whole archive before anything is written.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_hostile_zip_member_refuses_the_archive() {
        let dir = tempfile::tempdir().expect("tempdir");
        let dest = dest(dir.path());
        let program = Path::new("bin/agent");

        let climbing = raw_zip(
            &dir.path().join("climb.zip"),
            "../../outside",
            b"evil",
            0,
            20,
            0,
        );
        let err = extract_tree_zip(&climbing, program, &dest)
            .expect_err("must be refused")
            .to_string();
        assert!(err.contains("climbs out"), "{err}");

        let linked = raw_zip(
            &dir.path().join("link.zip"),
            "app/lib/passwd",
            b"/etc/passwd",
            0,
            3 << 8,
            0o120_777 << 16,
        );
        let err = extract_tree_zip(&linked, program, &dest)
            .expect_err("must be refused")
            .to_string();
        assert!(err.contains("holds a link"), "{err}");

        let encrypted = raw_zip(
            &dir.path().join("enc.zip"),
            "app/bin/agent",
            b"sealed",
            1, // general-purpose bit 0: encrypted
            20,
            0,
        );
        let err = extract_tree_zip(&encrypted, program, &dest)
            .expect_err("must be refused")
            .to_string();
        assert!(err.contains("encrypted"), "{err}");
        assert!(
            err.contains(r#"member ("app/bin/agent")"#),
            "names the member as it is called: {err}"
        );
        assert!(
            err.contains(".7z"),
            "points at the format that does this: {err}"
        );

        assert_eq!(
            std::fs::read_dir(&dest).expect("read").count(),
            0,
            "nothing was written from any of them"
        );
    }

    /// The bomb guard reads the central directory's declared sizes, so a zip that expands past
    /// the budget is refused while it is merely being listed — and a single member is bounded as
    /// it is written, which catches a header that lies small.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_zip_past_the_budget_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = zip_archive(
            dir.path(),
            &[
                ("app/bin/agent", &[0u8; 3072]),
                ("app/lib/big.bin", &[0u8; 3072]),
            ],
        );
        let dest = dest(dir.path());
        let err = chain(
            &extract_tree_zip_within(&archive, Path::new("bin/agent"), &dest, 4096)
                .expect_err("the members sum past the budget"),
        );
        assert!(err.contains("decompression bomb"), "{err}");

        let mut out = File::create(dir.path().join("out")).expect("create");
        let err = chain(
            &extract_zip_within(&archive, "agent", &mut out, 1024)
                .expect_err("the member exceeds the limit as it is written"),
        );
        assert!(err.contains("limit"), "{err}");
    }

    /// The encrypted case: a whole tree, unreadable without the key wherever it was stored.
    #[test]
    fn an_encrypted_7z_tree_lands_whole_with_the_key() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = seven_z(
            dir.path(),
            &[
                ("fluent-bit-3.1.0/bin/fluent-bit", b"the-program"),
                ("fluent-bit-3.1.0/lib/libcrypto.so.3", b"a-shared-object"),
            ],
            Some("s3cret"),
        );
        let dest = dest(dir.path());

        let summary = extract_tree_7z(&archive, Path::new("bin/fluent-bit"), &dest, Some("s3cret"))
            .expect("unpack the tree");

        assert_eq!(summary.files, 2);
        assert_eq!(
            std::fs::read(dest.join("lib/libcrypto.so.3")).expect("the shared object"),
            b"a-shared-object"
        );

        // The wrong key opens nothing, and writes nothing.
        let other = dir.path().join("other");
        std::fs::create_dir_all(&other).expect("create");
        assert!(
            extract_tree_7z(&archive, Path::new("bin/fluent-bit"), &other, Some("wrong")).is_err()
        );
        assert_eq!(std::fs::read_dir(&other).expect("read").count(), 0);
    }
}
