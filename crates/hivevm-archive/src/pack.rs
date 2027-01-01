//! The packers of the archives [`crate::extract`] and [`crate::extract_tree`] open: one program as
//! a `.tar.gz` whose bytes depend on the program alone, or as a `.7z` that marks it executable and
//! is encrypted with AES-256 where a key is given. Behind the feature `pack`.

// PKG-signed-packages-and-delivery; DEV-libraries-packaged-before-published §4.

use std::path::{Path, PathBuf};

/// Why a program is not packed. Each variant names the file it failed on and carries the error
/// as its [`source`](std::error::Error::source), which its message leaves out.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PackError {
    /// The program cannot be opened or read.
    #[error("cannot read {}", path.display())]
    Read {
        /// The program.
        path: PathBuf,
        /// Why.
        #[source]
        error: std::io::Error,
    },
    /// The program's size cannot be read.
    #[error("cannot stat {}", path.display())]
    Stat {
        /// The program.
        path: PathBuf,
        /// Why.
        #[source]
        error: std::io::Error,
    },
    /// The archive cannot be created or written.
    #[error("cannot write {}", path.display())]
    Write {
        /// The archive.
        path: PathBuf,
        /// The writer's error.
        #[source]
        error: Box<dyn std::error::Error + Send + Sync>,
    },
    /// The program cannot be added to the archive.
    #[error("cannot pack {}", path.display())]
    Pack {
        /// The program.
        path: PathBuf,
        /// The writer's error.
        #[source]
        error: Box<dyn std::error::Error + Send + Sync>,
    },
    /// The archive cannot be completed.
    #[error("cannot finish {}", path.display())]
    Finish {
        /// The archive.
        path: PathBuf,
        /// The writer's error.
        #[source]
        error: Box<dyn std::error::Error + Send + Sync>,
    },
}

/// Writes a `.tar.gz` holding `program` under the single entry `member`.
///
/// Every field that would otherwise carry the packing host's state — modification time, owner,
/// group — is zeroed, so packing the same program twice produces the same bytes and therefore the
/// same SHA-256. In a system where a hash decides whether anything is distributed at all, an
/// artifact that differs only by when it was built is a rollout nobody asked for.
pub fn tar_gz(program: &Path, member: &str, out: &Path) -> Result<(), PackError> {
    let mut source = std::fs::File::open(program).map_err(|e| PackError::Read {
        path: program.to_path_buf(),
        error: e,
    })?;
    let size = source
        .metadata()
        .map_err(|e| PackError::Stat {
            path: program.to_path_buf(),
            error: e,
        })?
        .len();
    let file = std::fs::File::create(out).map_err(|e| PackError::Write {
        path: out.to_path_buf(),
        error: Box::new(e),
    })?;
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
        file,
        flate2::Compression::default(),
    ));

    let mut header = tar::Header::new_gnu();
    header.set_size(size);
    // The Client sets the mode itself when it installs (0o755), but an artifact is also something
    // an operator unpacks by hand to check — so it carries an executable mode of its own.
    header.set_mode(0o755);
    header.set_mtime(0);
    header.set_uid(0);
    header.set_gid(0);
    header.set_entry_type(tar::EntryType::Regular);
    builder
        .append_data(&mut header, member, &mut source)
        .map_err(|e| PackError::Write {
            path: out.to_path_buf(),
            error: Box::new(e),
        })?;
    builder
        .into_inner()
        .map_err(|e| PackError::Finish {
            path: out.to_path_buf(),
            error: Box::new(e),
        })?
        .finish()
        .map_err(|e| PackError::Finish {
            path: out.to_path_buf(),
            error: Box::new(e),
        })?;
    Ok(())
}

/// Writes a `.7z` holding `program` under the single entry `member`, AES-256 encrypted when a key
/// is given.
///
/// Unlike the `.tar.gz` above this is **not** reproducible: encryption draws a fresh salt every
/// time, so two runs over the same program yield different bytes. Take the SHA-256 from the
/// artifact actually published.
pub fn seven_z(
    program: &Path,
    member: &str,
    out: &Path,
    key: Option<&str>,
) -> Result<(), PackError> {
    let source = std::fs::File::open(program).map_err(|e| PackError::Read {
        path: program.to_path_buf(),
        error: e,
    })?;
    let mut writer = sevenz_rust2::ArchiveWriter::create(out).map_err(|e| PackError::Write {
        path: out.to_path_buf(),
        error: Box::new(e),
    })?;
    if let Some(key) = key {
        // AES first, then the compressor — the order the crate's own encryption tests use.
        writer.set_content_methods(vec![
            sevenz_rust2::encoder_options::AesEncoderOptions::new(sevenz_rust2::Password::from(
                key,
            ))
            .into(),
            sevenz_rust2::encoder_options::Lzma2Options::default().into(),
        ]);
    }
    // `mut` is used only by the Unix block below; on Windows there is nothing to set.
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut entry = sevenz_rust2::ArchiveEntry::new_file(member);
    // The member is a program, so it is marked executable — `7z x` on Linux or macOS then yields
    // something that runs, without a `chmod +x` nobody documented. The tar path has always done
    // this; a `.7z` says it through 7-Zip's Unix-attribute convention instead of a tar mode field.
    //
    // Only off Windows, which is 7-Zip's own rule: bit 15 means `FILE_ATTRIBUTE_INTEGRITY_STREAM`
    // there, and the Windows build neither writes nor expects the Unix extension. It costs the
    // release nothing — each artifact is packed on a runner of its own platform
    // (OPS-releases-glibc-floor-installers), so the Linux and macOS ones carry the mode and
    // `client.exe`, which has no use for it, does not.
    #[cfg(unix)]
    {
        entry.has_windows_attributes = true;
        entry.windows_attributes = crate::unix_mode_attributes(0o755);
    }
    writer
        .push_archive_entry(entry, Some(source))
        .map_err(|e| PackError::Pack {
            path: program.to_path_buf(),
            error: Box::new(e),
        })?;
    writer.finish().map_err(|e| PackError::Finish {
        path: out.to_path_buf(),
        error: Box::new(e),
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(dir: &Path) -> PathBuf {
        let path = dir.join("agent");
        std::fs::write(&path, b"#!/bin/sh\necho agent\n").expect("write");
        path
    }

    fn unpacked(archive: &Path, key: Option<&str>) -> Result<Vec<u8>, crate::ArchiveError> {
        let path = archive.with_extension("out");
        let mut out = std::fs::File::create(&path).expect("create");
        crate::extract(archive, "agent", &mut out, key)?;
        Ok(std::fs::read(&path).expect("read"))
    }

    /// What `tar_gz` and `seven_z` pack, the unpackers open to the program, a `.tar.gz` twice to
    /// the same bytes; an encrypted `.7z` opens with its key alone.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_packed_archive_unpacks_to_its_program() {
        let dir = tempfile::tempdir().expect("tempdir");
        let program = program(dir.path());
        let content = std::fs::read(&program).expect("read");

        let first = dir.path().join("first.tar.gz");
        let second = dir.path().join("second.tar.gz");
        tar_gz(&program, "agent", &first).expect("pack");
        tar_gz(&program, "agent", &second).expect("pack");
        assert_eq!(std::fs::read(&first).ok(), std::fs::read(&second).ok());
        assert_eq!(unpacked(&first, None).expect("unpack"), content);

        let plain = dir.path().join("plain.7z");
        seven_z(&program, "agent", &plain, None).expect("pack");
        assert_eq!(unpacked(&plain, None).expect("unpack"), content);

        let sealed = dir.path().join("sealed.7z");
        seven_z(&program, "agent", &sealed, Some("s3cret")).expect("pack");
        assert_eq!(unpacked(&sealed, Some("s3cret")).expect("unpack"), content);
        assert!(matches!(
            unpacked(&sealed, None),
            Err(crate::ArchiveError::KeyRequired)
        ));
        assert!(matches!(
            unpacked(&sealed, Some("wrong")),
            Err(crate::ArchiveError::WrongKey)
        ));
    }

    /// A program that cannot be read is named in the error.
    #[test]
    fn a_missing_program_is_named() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("missing");
        let err = tar_gz(&missing, "agent", &dir.path().join("out.tar.gz")).expect_err("missing");
        assert!(matches!(err, PackError::Read { .. }));
        assert!(err.to_string().contains("missing"), "{err}");
    }
}
