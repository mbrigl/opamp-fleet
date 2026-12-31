//! What the Client and the operator tool say of an archive they cannot open
//! (PKG-signed-packages-and-delivery): the wording both programs print, which is no part of the
//! contract between them.

/// What the Client and the operator tool say of an encrypted archive opened without a key: the
/// setting an operator fixes, `[packages] archive_key` (PKG-signed-packages-and-delivery). Each
/// program maps its archive error to it, so the wording stands here once.
pub const ARCHIVE_KEY_REQUIRED: &str =
    "the archive is encrypted; set [packages] archive_key in supervisor.toml";

/// What both programs say of an archive the key does not open, or a damaged one.
pub const ARCHIVE_KEY_WRONG: &str =
    "cannot open the archive — [packages] archive_key is wrong, or the archive is damaged";
