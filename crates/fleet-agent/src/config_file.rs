//! `supervisor.toml` on disk (SRV-configuration-toml-and-environment): reading the file, the directories it names made absolute
//! against the working directory, the identity the state directory holds, and the `[proxy]`
//! password file and the enrolment token file it names. What the file must say is
//! [`config`](crate::config)'s; this is only where it comes from, and how its text is redacted
//! before it is reported.

use std::path::{Path, PathBuf};

use crate::config::{
    enrolment_token_in, ClientConfig, ENROLMENT_TOKEN_LIMIT, LEGACY_CONFIG_FILE_NAME, SECRET_KEYS,
};
use fleet_util::nofollow::HeldDir;

impl ClientConfig {
    /// Loads the file, or the defaults when it does not exist. A file that exists but does not
    /// parse is an error — never silently ignored. What the run-time Client reads, in a directory
    /// its own account owns, which CLT-accounts-network-and-sysusers §11 does not cover; a privileged step reads
    /// through [`load_held`](Self::load_held).
    pub fn load(path: &Path) -> Result<Self, String> {
        Self::load_with(path, |path| std::fs::read_to_string(path))
    }

    /// [`load`](Self::load) for a step that runs as root or an Administrator: the file is read
    /// through its held directory and never through a link the service's account could have put
    /// at its name (CLT-accounts-network-and-sysusers §11). A link there is refused, naming it.
    pub fn load_held(path: &Path) -> Result<Self, String> {
        Self::load_with(path, |path| {
            let held = read_held(path).map_err(std::io::Error::other)?;
            String::from_utf8(held.to_vec()).map_err(std::io::Error::other)
        })
    }

    fn load_with(
        path: &Path,
        read: impl Fn(&Path) -> std::io::Result<String>,
    ) -> Result<Self, String> {
        if !path.exists() {
            legacy_name_beside(path)?;
            let default = ClientConfig::default();
            return Ok(ClientConfig {
                path: Some(path.to_path_buf()),
                state_dir: absolute(&default.state_dir),
                ..default
            });
        }
        // The file may hold `[packages] archive_key`: its text is wiped when it is dropped
        // (SEC-secrets-wiped-client-copies-locked).
        let text = read(path)
            .map(zeroize::Zeroizing::new)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let mut config: ClientConfig =
            toml::from_str(&text).map_err(|e| format!("cannot parse {}: {e}", path.display()))?;
        // Redacted once, here, so no later reader can reach for the unredacted text by mistake:
        // everything downstream — the effective-configuration report above all — sees the mask.
        config.source = Some(redact_secrets(&text));
        config.path = Some(path.to_path_buf());
        // **Every directory this Client derives is made absolute here**, and this is the one place
        // it can be done once. A Managed Process starts in its own directory (CLT-plugins-act-through-the-core), so a path
        // the Client hands it — its program, a `--config` a plugin builds, a `${config_dir}` it
        // substitutes — is resolved by that process against a directory the Client has left.
        // `state_dir` defaults to the relative `client-state`, so leaving these relative would make
        // the ordinary configuration the broken one: the program would be looked for under itself,
        // and a Collector that did start could not find the configuration written for it.
        config.state_dir_as_written = config.state_dir.clone();
        config.state_dir = absolute(&config.state_dir);
        config.supervisor_dir = config.supervisor_dir.as_deref().map(absolute);
        config.checked(path)
    }

    /// The state directory a service installed from this file runs with (CLT-installed-service-capped-log §14):
    /// `--state-dir`, else the one the service's registration carries, else the absolute one the
    /// file names, else `<data root>/state`.
    ///
    /// The file is the service account's to rewrite (CLT-accounts-network-and-sysusers §1), and the install that reads
    /// it runs as root or an Administrator and hands the state directory over to that account. So
    /// a directory the file names is taken only beneath the data root or the layout root, and one
    /// from any source that lies beneath them is reached through directories only, as
    /// [`beneath`](crate::service::layout::beneath) decides (CLT-installed-service-capped-log §15). The flag and the
    /// registration are an administrator's word and may name one outside them.
    ///
    /// Decided on the value as written, because [`state_dir`](Self::state_dir) is already resolved
    /// against the installing shell's working directory, which the service never shares. Meaningful
    /// only on a configuration returned by [`load`](Self::load).
    ///
    /// # Errors
    /// Returns a refusal naming the directory, why it is refused, and `--state-dir`.
    pub fn service_state_dir(
        &self,
        roots: &crate::service::layout::Roots,
    ) -> Result<PathBuf, String> {
        let bounds = [roots.data.as_path(), roots.layout.as_path()];
        let (dir, source) = self.state_dir_candidate(roots);
        if source == StateDirSource::File || bounds.iter().any(|root| dir.starts_with(root)) {
            crate::service::layout::beneath(&dir, &bounds).map_err(|why| {
                let rule = if source == StateDirSource::File {
                    "The configuration is the service account's to rewrite, so a state directory \
                     is taken from it only beneath the data root or the layout root, and reached \
                     there through directories only; name one with --state-dir"
                } else {
                    "Beneath the data root or the layout root a state directory is reached through \
                     directories only, because the service's account owns what lies there; remove \
                     the link, or name another with --state-dir"
                };
                format!(
                    "refusing the state directory {} that {} names: {why}. {rule}",
                    dir.display(),
                    source.describe()
                )
            })?;
        }
        Ok(dir)
    }

    /// Where [`service_state_dir`](Self::service_state_dir) takes the state directory from, in the
    /// words the install prints after it.
    #[must_use]
    pub fn service_state_dir_source(&self, roots: &crate::service::layout::Roots) -> &'static str {
        self.state_dir_candidate(roots).1.describe()
    }

    /// The state directory CLT-installed-service-capped-log §14 names, before it is checked, and its source.
    fn state_dir_candidate(
        &self,
        roots: &crate::service::layout::Roots,
    ) -> (PathBuf, StateDirSource) {
        match (&roots.named, &roots.registered) {
            (Some(dir), _) => (dir.clone(), StateDirSource::Flag),
            (None, Some(dir)) => (dir.clone(), StateDirSource::Registration),
            (None, None) if self.state_dir_as_written.is_absolute() => {
                (self.state_dir_as_written.clone(), StateDirSource::File)
            }
            (None, None) => (
                roots.data.join(crate::service::layout::STATE_DIR_NAME),
                StateDirSource::Default,
            ),
        }
    }

    /// What this Client must hold before it connects (SEC-admission-by-client-certificate, CLT-installed-service-capped-log): a client certificate —
    /// the one the Server issued, or the one `[tls]` names, a bootstrap certificate included — or an
    /// enrolment token to obtain one with (SEC-enrolment-by-token §6). The certificate is the one
    /// proof the Server admits a peer by, so without either the Client refuses to start, naming
    /// what is missing.
    ///
    /// # Errors
    /// Returns a sentence naming the missing setting.
    pub fn check_admission(&self) -> Result<(), String> {
        // A Client that enrols by a token needs no pair before it is enrolled
        // (SEC-enrolment-by-token §6).
        if self.client_identity().is_none() && self.enrolment_token_file().is_none() {
            return Err(
                "[tls] cert_file and key_file are required — the Server admits no Agent without \
                 a client certificate; enrol this host with `supervisor service config`, or name \
                 a bootstrap certificate there"
                    .to_string(),
            );
        }
        Ok(())
    }

    /// Whether the state directory holds a certificate the Server issued, with its key — what
    /// makes this Client a member of the fleet rather than a host still to enrol (SEC-admission-by-client-certificate). The
    /// questionnaire asks for a bootstrap pair only while this is `false` (SEC-bootstrap-certificates-and-enrolment §16).
    #[must_use]
    pub fn is_enrolled(&self) -> bool {
        self.state_dir.join(crate::tls::ISSUED_CERT_FILE).exists()
            && self.state_dir.join(crate::tls::ISSUED_KEY_FILE).exists()
    }

    /// The client certificate and key this Client presents on both transports (SEC-admission-by-client-certificate), or
    /// `None` when it has no identity to present.
    ///
    /// A pair the Server issued outranks the configured one, the same precedence persisted
    /// connection settings have over `supervisor.toml` (SEC-connection-settings-never-plaintext): the file stays what the operator
    /// wrote, and deleting the stored pair reverts to it. That is also what retires a bootstrap
    /// certificate — it keeps standing in `supervisor.toml`, unused, once a real one has been issued.
    pub fn client_identity(&self) -> Option<(PathBuf, PathBuf)> {
        if self.is_enrolled() {
            return Some((
                self.state_dir.join(crate::tls::ISSUED_CERT_FILE),
                self.state_dir.join(crate::tls::ISSUED_KEY_FILE),
            ));
        }
        let tls = self.tls.as_ref()?;
        Some((tls.cert_file.clone()?, tls.key_file.clone()?))
    }
}

/// Where an installed Client's state directory comes from (CLT-installed-service-capped-log §14).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StateDirSource {
    /// `--state-dir`.
    Flag,
    /// The service's system registration.
    Registration,
    /// The absolute `state_dir` of `supervisor.toml`.
    File,
    /// `<data root>/state`.
    Default,
}

impl StateDirSource {
    fn describe(self) -> &'static str {
        match self {
            Self::Flag => "--state-dir",
            Self::Registration => "the service's registration",
            Self::File => "the configuration",
            Self::Default => "the default",
        }
    }
}

/// Refuses to carry on when the file this Client looks for is absent and a `client.toml` sits
/// beside where it would be (CLT-installed-service-capped-log §8).
///
/// Everywhere else a missing configuration is not an error: a Client comes up on defaults, says so,
/// and manages nothing until one exists (CLT-installed-service-capped-log). That is exactly the wrong answer here, and the
/// dangerous one: an upgraded host would go on running, connect to the development endpoint, report
/// none of its Agents, and nothing about it would look like a failure. So this one case fails
/// closed, naming both paths and the single command that fixes it.
fn legacy_name_beside(path: &Path) -> Result<(), String> {
    let legacy = path.with_file_name(LEGACY_CONFIG_FILE_NAME);
    if path
        .file_name()
        .is_some_and(|name| name == LEGACY_CONFIG_FILE_NAME)
        || !legacy.exists()
    {
        return Ok(());
    }
    Err(format!(
        "no configuration at {}, but {} is beside it: the file was renamed in this release. \
         Rename it — `mv {} {}` — and start the service again. Nothing else about it \
         changed.",
        path.display(),
        legacy.display(),
        legacy.display(),
        path.display()
    ))
}

/// `path` against the current working directory when it is relative, unchanged when it is not.
///
/// Lexical rather than `canonicalize`: that needs the file to exist, and these directories are
/// named before they are created. It also follows symbolic links, which would be wrong here — the
/// versioned install layout (CLT-accounts-network-and-sysusers) points at its current version *with* a link, and resolving
/// it would freeze a path that stops being true at the next update.
pub(crate) fn absolute(path: &Path) -> PathBuf {
    if path.is_absolute() {
        return path.to_path_buf();
    }
    match std::env::current_dir() {
        Ok(cwd) => cwd.join(path),
        // Nothing to be relative to: hand the path over as written and let the failure name the
        // real reason rather than inventing a directory.
        Err(_) => path.to_path_buf(),
    }
}

/// The file's text with every secret value replaced by `***`, for reporting it off the host —
/// the Server persists effective configurations to disk, so a credential must never be in one.
///
/// The text is parsed with `toml_edit`, which keeps the operator's comments, ordering and layout —
/// half of what a configuration file says — though line endings become `\n`, and a table written
/// only as the parent of a masked one comes out written as its own. A secret key is found wherever
/// and however it is written (a table, a dotted or quoted key, an inline table, an array of tables)
/// and its whole value is replaced, a multi-line string to its closing quotes, together with a
/// comment beside it. A leftover `[auth]` section, which the Client ignores (SEC-admission-by-client-certificate §3),
/// has every value masked, whatever its keys are called. Text that does not parse cannot be taken
/// apart, so it is reported as a placeholder — over-redaction is the cheap failure here, a leaked
/// credential the expensive one.
pub fn redact_secrets(text: &str) -> String {
    let Ok(mut doc) = text.parse::<toml_edit::DocumentMut>() else {
        return "# (configuration redacted: it does not parse)\n".to_owned();
    };
    if let Some(auth) = doc.get_mut("auth") {
        mask_every_value_in_item(auth);
    }
    mask_secrets_in(doc.as_table_mut());
    doc.to_string()
}

/// Masks every value under `item`, whatever its key: a section nothing reads may hold anything.
fn mask_every_value_in_item(item: &mut toml_edit::Item) {
    match item {
        toml_edit::Item::Table(table) => {
            table
                .iter_mut()
                .for_each(|(_, item)| mask_every_value_in_item(item));
        }
        toml_edit::Item::ArrayOfTables(tables) => tables.iter_mut().for_each(|table| {
            table
                .iter_mut()
                .for_each(|(_, item)| mask_every_value_in_item(item));
        }),
        toml_edit::Item::Value(_) => *item = toml_edit::value("***"),
        toml_edit::Item::None => {}
    }
}

/// Masks every secret key of `table` and of every table nested in it.
fn mask_secrets_in(table: &mut dyn toml_edit::TableLike) {
    for (key, item) in table.iter_mut() {
        if SECRET_KEYS.contains(&key.get()) {
            *item = toml_edit::value("***");
        } else {
            mask_secrets_in_item(item);
        }
    }
}

fn mask_secrets_in_item(item: &mut toml_edit::Item) {
    match item {
        toml_edit::Item::Table(table) => mask_secrets_in(table),
        toml_edit::Item::ArrayOfTables(tables) => {
            tables.iter_mut().for_each(|table| mask_secrets_in(table));
        }
        toml_edit::Item::Value(value) => mask_secrets_in_value(value),
        toml_edit::Item::None => {}
    }
}

fn mask_secrets_in_value(value: &mut toml_edit::Value) {
    match value {
        toml_edit::Value::InlineTable(table) => mask_secrets_in(table),
        toml_edit::Value::Array(array) => array.iter_mut().for_each(mask_secrets_in_value),
        _ => {}
    }
}

/// The directory `dir` a configuration is written in, created where it is missing and held: the
/// data root, or the directory the administrator named with `--config`. Its name is the
/// administrator's and is followed on Unix, while on Windows a reparse point there is refused
/// ([`HeldDir::open_root`]); every name in it is then reached without following a link.
pub(crate) fn held_dir(dir: &Path) -> Result<HeldDir, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    HeldDir::open_root(dir).map_err(|e| format!("cannot open {}: {e}", dir.display()))
}

/// `path` as its held directory and its file name.
pub(crate) fn held_file(path: &Path) -> Result<(HeldDir, &str), String> {
    let name = path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .ok_or_else(|| format!("{} names no file", path.display()))?;
    let dir = std::path::absolute(path)
        .map_err(|e| format!("cannot resolve {}: {e}", path.display()))?
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| format!("{} names no directory", path.display()))?;
    Ok((held_dir(&dir)?, name))
}

/// The bytes of the configuration at `path`, read through its held directory and never through a
/// link at its name, at most [`fleet_util::nofollow::MAX_READ_BYTES`] of it, in a buffer sized before
/// it reads and wiped when it is dropped: the file may hold `[packages] archive_key`
/// (SEC-secrets-wiped-client-copies-locked).
pub(crate) fn read_held(path: &Path) -> Result<zeroize::Zeroizing<Vec<u8>>, String> {
    let (dir, name) = held_file(path)?;
    dir.read(name, fleet_util::nofollow::MAX_READ_BYTES)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))
}

/// Replaces the configuration at `path` with `contents`, the one way it is rewritten: by
/// `service install` and `service config` as root or an Administrator, and by a Server-driven
/// apply as the service's own account. Written whole to a new temporary name in the held
/// directory, with `mode` and, on Unix, `owner` set through its descriptor, synced, and renamed
/// over the name, so a Client starting meanwhile reads the old file or the new one, never half of
/// either, and a link at either name is replaced and never written through (CLT-accounts-network-and-sysusers §11).
/// The directory is synced after the rename, so an apply reported applied survives a power loss.
/// The mode is the caller's: owner-only for an install or a `service config` (CLT-installed-service-capped-log §25),
/// the operator's own for an apply (CLT-server-manages-set-and-logging §5).
pub(crate) fn replace(
    path: &Path,
    contents: &[u8],
    mode: u32,
    owner: Option<(u32, u32)>,
) -> Result<(), String> {
    let (dir, name) = held_file(path)?;
    dir.write_owned(name, contents, mode, owner)
        .and_then(|()| dir.sync())
        .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// The secrets files on disk: the `[proxy]` password (CLT-proxy-tunnel-in-fleet-transport §7) and
/// the enrolment token (SEC-enrolment-by-token §6), read and deleted here, the file I/O behind
/// what [`config`](crate::config) holds and checks.
impl ClientConfig {
    /// Reads the `[proxy]` password into the locked buffer and sets Basic on the proxy: what the
    /// running Client and Gateway do once, at start, before any connection
    /// (CLT-proxy-tunnel-in-fleet-transport §7). A load does not, so a privileged step that loads
    /// the file reads no password file (CLT-accounts-network-and-sysusers §11). Without `username`
    /// it does nothing.
    ///
    /// # Errors
    /// Returns an error naming `[proxy] password_file` when the file cannot be read, a link stands
    /// at its name or its directory's, it holds more than 4 KiB, is not UTF-8, or its first line
    /// is empty.
    pub fn read_proxy_password(&mut self) -> Result<(), String> {
        match &mut self.proxy {
            Some(proxy) => proxy.read_password_by(fleet_util::nofollow::read),
            None => Ok(()),
        }
    }

    /// Reads the enrolment token into the locked buffer: what the running Client does once, at
    /// start, while it is not enrolled (SEC-enrolment-by-token §6). The file is read through no
    /// link at its name or its directory's, at most 256 bytes of it; on Unix it must be owned by
    /// this Client's account and closed to group and others. A load does not read it, so a
    /// privileged step that loads the file reads no token (CLT-accounts-network-and-sysusers
    /// §11). Without `[enrolment]` it does nothing.
    ///
    /// # Errors
    /// Returns an error naming `[enrolment] token_file` and the file when it is refused or holds
    /// no token.
    pub fn read_enrolment_token(&mut self) -> Result<(), String> {
        let Some(enrolment) = &mut self.enrolment else {
            return Ok(());
        };
        let Some(path) = &enrolment.token_file else {
            return Ok(());
        };
        let token = read_enrolment_token_file(path)?;
        enrolment.token = Some(crate::locked::Locked::from_zeroizing(
            crate::locked::SecretKind::EnrolmentToken,
            token,
        ));
        Ok(())
    }

    /// Deletes the enrolment token file, once this Client has connected with its issued
    /// certificate (SEC-enrolment-by-token §6): a link at its name is removed as a link. A file
    /// already gone is no error. Returns the file deleted, where one was.
    ///
    /// # Errors
    /// Returns an error naming the file when it cannot be deleted.
    pub fn forget_enrolment_token(&self) -> Result<Option<PathBuf>, String> {
        let Some(path) = self.enrolment_token_file() else {
            return Ok(None);
        };
        let named = |e: std::io::Error| {
            format!(
                "cannot delete the enrolment token file {}: {e}",
                path.display()
            )
        };
        let (dir, name) = match fleet_util::nofollow::held_parent(path) {
            Ok(held) => held,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(named(e)),
        };
        match dir.remove(name) {
            Ok(()) => Ok(Some(path.to_path_buf())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(named(e)),
        }
    }
}

/// Refuses an enrolment token file whose owner is not `own` or that grants group or others any
/// access (SEC-enrolment-by-token §6), naming the file. On Windows [`check_token_dacl`] holds the
/// file to its DACL instead.
#[cfg(unix)]
fn check_token_file_access(path: &Path, meta: &std::fs::Metadata, own: u32) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt as _;
    let named = |why: String| format!("[enrolment] token_file {}: {why}", path.display());
    if meta.uid() != own {
        return Err(named(format!(
            "owned by uid {}, not by this Client's account (uid {own}); give it to the account \
             the Client runs as",
            meta.uid()
        )));
    }
    if meta.mode() & 0o077 != 0 {
        return Err(named(format!(
            "mode {:o} lets others read or change it; chmod 600 it",
            meta.mode() & 0o777
        )));
    }
    Ok(())
}

/// Refuses an enrolment token file whose DACL, the SDDL text `dacl`, lets anyone beyond the
/// Client's account `own`, `LocalSystem` and the Administrators read or change it
/// (SEC-enrolment-by-token §6), naming the file and who else it is open to. The Windows rule of
/// "others can read": the owner is not checked, since an install as Administrator leaves the
/// copy owned by the Administrators.
#[cfg(any(windows, test))]
fn check_token_dacl(
    path: &Path,
    dacl: &str,
    own: &str,
    resolve: crate::win32::acl::Resolve,
) -> Result<(), String> {
    use crate::win32::acl::Dacl;
    let named = |why: String| format!("[enrolment] token_file {}: {why}", path.display());
    let dacl = Dacl::parse(dacl)
        .map_err(|e| named(format!("its DACL is not one to hold a token to: {e}")))?;
    let opened = dacl.opened_beyond(&[own, crate::win32::LOCAL_SYSTEM, ADMINISTRATORS], resolve);
    if opened.is_empty() {
        return Ok(());
    }
    Err(named(format!(
        "its DACL lets {} read or change it; grant it to this Client's account ({own}), SYSTEM \
         and the Administrators alone",
        opened.join(", ")
    )))
}

/// The SID of `BUILTIN\Administrators`.
#[cfg(any(windows, test))]
const ADMINISTRATORS: &str = "S-1-5-32-544";

/// [`check_token_dacl`] on the DACL of the opened token file, for the account this process runs
/// as.
#[cfg(windows)]
fn check_token_file_dacl(path: &Path, file: &std::fs::File) -> Result<(), String> {
    use std::os::windows::io::AsRawHandle as _;
    /// `DACL_SECURITY_INFORMATION`.
    const DACL: u32 = 0x4;
    let named = |why: String| format!("[enrolment] token_file {}: {why}", path.display());
    let own = crate::win32::own_sid().map_err(|e| named(format!("this process's account: {e}")))?;
    let dacl = crate::win32::security_text(file.as_raw_handle(), DACL)
        .map_err(|e| named(format!("cannot read its DACL: {e}")))?;
    // The keepers are SIDs, and the system writes some accounts by an alias only it reads, the
    // built-in Administrator's `LA` among them.
    check_token_dacl(path, &dacl, own.as_str(), &|alias| {
        crate::win32::sid_named(alias).ok()
    })
}

/// Reads the enrolment token at `path` as the running Client does: through no link at its name
/// or its directory's, owned by the Client's account and closed to everyone else (Unix), or open
/// to no one beyond the Client's account, SYSTEM and the Administrators (Windows), at most
/// [`ENROLMENT_TOKEN_LIMIT`] bytes, in a buffer wiped when it is dropped.
fn read_enrolment_token_file(path: &Path) -> Result<zeroize::Zeroizing<String>, String> {
    let named = |why: String| format!("[enrolment] token_file {}: {why}", path.display());
    let (dir, name) = fleet_util::nofollow::held_parent(path).map_err(|e| named(e.to_string()))?;
    let file = dir.open_file(name).map_err(|e| named(e.to_string()))?;
    let meta = file.metadata().map_err(|e| named(e.to_string()))?;
    if !meta.is_file() {
        return Err(named("not a regular file".to_string()));
    }
    if meta.len() > ENROLMENT_TOKEN_LIMIT {
        return Err(named(format!(
            "larger than the {ENROLMENT_TOKEN_LIMIT} bytes a token file may hold"
        )));
    }
    #[cfg(unix)]
    // SAFETY: `geteuid` has no preconditions and cannot fail.
    check_token_file_access(path, &meta, unsafe { libc::geteuid() })?;
    #[cfg(windows)]
    check_token_file_dacl(path, &file)?;
    let bytes = fleet_util::nofollow::read_opened(file, ENROLMENT_TOKEN_LIMIT)
        .map_err(|e| named(e.to_string()))?;
    enrolment_token_in(path, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win32::acl::as_written;
    use crate::win32::Sid;

    /// The file's text is reported off the host as the effective configuration, and the Server
    /// persists what it receives — so a credential value must never survive the redaction, while
    /// the operator's comments and layout must (they are half of what the file says). A leftover
    /// `[auth]` section is masked whole, whatever its keys are called.
    /// Verifies: CLT-plugins-act-through-the-core, SEC-admission-by-client-certificate
    #[test]
    fn redaction_masks_credential_values_and_keeps_everything_else() {
        let text = "# the fleet endpoint\nendpoint = \"wss://fleet:4320/v1/opamp\"\n\n\
                    [auth]\n  bearer_token = \"s3cret\"\n\
                    [packages]\narchive_key = \"p4ss\"\nverification_key = \"aabb\"\n";
        let redacted = redact_secrets(text);
        assert!(!redacted.contains("s3cret"), "{redacted}");
        assert!(!redacted.contains("p4ss"), "{redacted}");
        assert!(redacted.contains("  bearer_token = \"***\""), "{redacted}");
        assert!(redacted.contains("archive_key = \"***\""), "{redacted}");
        assert!(
            redacted.contains("# the fleet endpoint"),
            "comments stay: {redacted}"
        );
        assert!(
            redacted.contains("endpoint = \"wss://fleet:4320/v1/opamp\""),
            "{redacted}"
        );
        assert!(
            redacted.contains("verification_key = \"aabb\""),
            "the public half of the signing pair is no secret: {redacted}"
        );

        // An inline table hides a credential no better than a line of its own.
        let inline = redact_secrets("auth = { username = \"op\", password = \"hunter2\" }\n");
        assert!(!inline.contains("hunter2"), "{inline}");
        let renamed = redact_secrets("[auth]\nPassword = \"hunter2\"\ntoken = \"t0ken\"\n");
        assert!(!renamed.contains("hunter2"), "{renamed}");
        assert!(!renamed.contains("t0ken"), "{renamed}");
        assert!(renamed.contains("token = \"***\""), "{renamed}");
    }

    /// A secret is masked whatever TOML spelling carries it: a multi-line string, basic or
    /// literal, must not leave its continuation lines behind, and a dotted key, a quoted key, an
    /// inline table or an array of tables hides it no better. What is not secret stays as written.
    /// Verifies: CLT-plugins-act-through-the-core, PKG-signed-packages-and-delivery
    #[test]
    fn redaction_masks_every_spelling_of_a_secret_value() {
        let spellings = [
            "[packages]\narchive_key = \"\"\"\nleak-basic\"\"\"\n",
            "[packages]\narchive_key = '''\nleak-literal\n'''\n",
            "[packages]\narchive_key = \"\"\"\\\n  leak-continued \\\n  \"\"\"\n",
            "[packages]\narchive_key = 'leak-literal-single'\n",
            "[packages]\narchive_key = \"leak\\u002descaped\"\n",
            "[packages]\n\"archive_key\" = \"leak-quoted-key\"\n",
            "packages.archive_key = \"leak-dotted\"\n",
            "packages = { archive_key = \"\"\"leak-\ninline\"\"\" }\n",
            "[auth]\nbearer_token = \"leak-commented\" # rotated monthly, was leak-old\n",
            "[[x]]\npassword = '''\nleak-array\n'''\n",
            "[auth.password]\nvalue = \"leak-table\"\n",
        ];
        for text in spellings {
            let redacted = redact_secrets(text);
            assert!(
                !redacted.contains("leak"),
                "{text:?} redacted to {redacted:?}"
            );
            assert!(
                redacted.contains("***"),
                "{text:?} redacted to {redacted:?}"
            );
            assert!(
                redacted.parse::<toml_edit::DocumentMut>().is_ok(),
                "the redacted text still parses: {redacted:?}"
            );
        }

        let text = "# head\n[packages]\nverification_key = \"\"\"\naabb\"\"\" # public\n\
                    archive_key = '''\nsecret\n'''\nself_update = false\n";
        assert_eq!(
            redact_secrets(text),
            "# head\n[packages]\nverification_key = \"\"\"\naabb\"\"\" # public\n\
             archive_key = \"***\"\nself_update = false\n"
        );
        assert_eq!(
            redact_secrets("packages = { self_update = false, archive_key = '''\nsecret''' }\n"),
            "packages = { self_update = false, archive_key = \"***\" }\n"
        );
    }

    /// Text that does not parse cannot be taken apart, so it is reported as a placeholder.
    /// Verifies: CLT-plugins-act-through-the-core, PKG-signed-packages-and-delivery
    #[test]
    fn redaction_replaces_text_that_does_not_parse_whole() {
        let redacted = redact_secrets("archive_key = \"\"\"\nleak\nnot = closed\n");
        assert!(!redacted.contains("leak"), "{redacted}");
        assert!(!redacted.contains("closed"), "{redacted}");
    }

    /// The client identity is all a Client needs to start: a file naming one passes with no
    /// `[auth]`, and a file without one is refused, naming `[tls] cert_file` and `key_file` — the
    /// Server would refuse it in the handshake anyway.
    /// Verifies: SEC-admission-by-client-certificate, CLT-installed-service-capped-log, Q-1
    #[test]
    fn admission_needs_a_client_identity_and_nothing_else() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cert = dir.path().join("c.pem");
        let key = dir.path().join("k.pem");
        std::fs::write(&cert, "cert").expect("write");
        std::fs::write(&key, "key").expect("write");
        let state = dir.path().join("state").display().to_string();

        let bare: ClientConfig =
            toml::from_str(&format!("state_dir = {state:?}\n")).expect("parse");
        let err = bare.check_admission().expect_err("no certificate");
        assert!(err.contains("cert_file and key_file are required"), "{err}");

        let complete: ClientConfig = toml::from_str(&format!(
            "state_dir = {state:?}\n[tls]\ncert_file = {:?}\nkey_file = {:?}\n",
            cert.display().to_string(),
            key.display().to_string()
        ))
        .expect("parse");
        complete
            .check_admission()
            .expect("a certificate and nothing else");

        // A leftover [auth] is no reason to refuse, or to warn at install: it is ignored.
        let leftover: ClientConfig = toml::from_str(&format!(
            "state_dir = {state:?}\n[auth]\nbearer_token = \"t\"\n[tls]\ncert_file = {:?}\nkey_file = {:?}\n",
            cert.display().to_string(),
            key.display().to_string()
        ))
        .expect("parse");
        leftover
            .check_admission()
            .expect("a leftover [auth] beside a certificate");
    }

    use crate::service::layout::Roots;

    /// The roots under `dir`, with what an administrator named.
    fn roots(dir: &Path, named: Option<&Path>, registered: Option<&Path>) -> Roots {
        Roots {
            named: named.map(Path::to_path_buf),
            registered: registered.map(Path::to_path_buf),
            data: dir.join("data"),
            layout: dir.join("layout"),
        }
    }

    /// An installed service keeps its state in `<data root>/state` unless the file names an
    /// absolute directory beneath the data root or the layout root — whatever the working
    /// directory of the shell that installs. `load` resolves a relative `state_dir` against that
    /// directory; the install must not take it.
    /// Verifies: CLT-installed-service-capped-log
    #[test]
    fn an_installed_service_keeps_its_state_under_the_data_root_unless_named_absolutely() {
        let dir = tempfile::tempdir().expect("tempdir");
        let roots = roots(dir.path(), None, None);
        let path = dir.path().join("supervisor.toml");
        let installed = |text: &str| {
            std::fs::write(&path, text).expect("write");
            ClientConfig::load(&path)
                .expect("load")
                .service_state_dir(&roots)
                .expect("beneath the roots")
        };

        // The file the questionnaire writes names none: the default `client-state` is relative.
        assert_eq!(installed(""), roots.data.join("state"));
        assert_eq!(
            installed("state_dir = \"elsewhere\"\n"),
            roots.data.join("state")
        );
        // Absent file, defaults: the same.
        assert_eq!(
            ClientConfig::load(&dir.path().join("absent.toml"))
                .expect("defaults")
                .service_state_dir(&roots)
                .expect("the default"),
            roots.data.join("state")
        );

        for named in [roots.data.join("other/state"), roots.layout.join("state")] {
            assert_eq!(
                installed(&format!("state_dir = '{}'\n", named.display())),
                named,
                "an absolute state_dir beneath a root is kept"
            );
        }
    }

    /// `supervisor.toml` is the service account's to rewrite (CLT-accounts-network-and-sysusers §1), and the install
    /// that reads it runs as root or an Administrator and hands the state directory over to that
    /// account. With nothing registered and no `--state-dir`, a state directory the file names
    /// outside the data root and the layout root, or one that leaves them by `..`, is refused, so
    /// the account cannot have another tree handed over to itself. The operator's `--state-dir`
    /// names one anywhere.
    /// Verifies: CLT-installed-service-capped-log, CLT-accounts-network-and-sysusers
    #[test]
    fn a_state_directory_the_file_names_outside_the_installs_roots_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        let outside = dir.path().join("elsewhere");
        let loaded = |state_dir: &Path| {
            std::fs::write(&path, format!("state_dir = '{}'\n", state_dir.display()))
                .expect("write");
            ClientConfig::load(&path).expect("load")
        };

        let unregistered = roots(dir.path(), None, None);
        for state_dir in [
            outside.clone(),
            unregistered.data.join("..").join("elsewhere"),
        ] {
            let err = loaded(&state_dir)
                .service_state_dir(&unregistered)
                .expect_err("outside the roots");
            assert!(err.contains(&state_dir.display().to_string()), "{err}");
            assert!(err.contains("--state-dir"), "{err}");
        }

        assert_eq!(
            loaded(&outside)
                .service_state_dir(&roots(dir.path(), Some(&outside), None))
                .expect("named by the operator"),
            outside,
            "the operator's --state-dir is taken wherever it lies"
        );
    }

    /// A re-registration keeps the state directory its registration carries, whatever the file
    /// now says — outside the roots, beneath them, or nothing — so an upgrade never moves it and
    /// the service's account cannot move it. Only `--state-dir` names another.
    /// Verifies: CLT-installed-service-capped-log
    #[test]
    fn a_reregistration_keeps_the_registered_state_directory_whatever_the_file_says() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        let registered = dir.path().join("relocated");
        let kept = roots(dir.path(), None, Some(&registered));
        for text in [
            format!("state_dir = '{}'\n", dir.path().join("elsewhere").display()),
            format!("state_dir = '{}'\n", kept.data.join("state").display()),
            String::new(),
        ] {
            std::fs::write(&path, &text).expect("write");
            assert_eq!(
                ClientConfig::load(&path)
                    .expect("load")
                    .service_state_dir(&kept)
                    .expect("registered"),
                registered,
                "{text}"
            );
        }

        let moved = dir.path().join("moved");
        assert_eq!(
            ClientConfig::load(&path)
                .expect("load")
                .service_state_dir(&roots(dir.path(), Some(&moved), Some(&registered)))
                .expect("named"),
            moved,
            "an administrator's --state-dir outranks the registration"
        );
    }

    /// A link the service's account planted beneath the data root would carry the state directory
    /// out of it, so a component that is a link is refused — the default `<data root>/state` and a
    /// registered directory beneath the root included.
    /// Verifies: CLT-installed-service-capped-log, CLT-accounts-network-and-sysusers
    #[cfg(unix)]
    #[test]
    fn a_state_directory_reached_through_a_link_beneath_the_root_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let unregistered = roots(dir.path(), None, None);
        let outside = dir.path().join("elsewhere");
        std::fs::create_dir_all(&unregistered.data).expect("data root");
        std::fs::create_dir_all(&outside).expect("outside");
        std::os::unix::fs::symlink(&outside, unregistered.data.join("link")).expect("link");
        let path = dir.path().join("supervisor.toml");

        let through = unregistered.data.join("link").join("state");
        std::fs::write(&path, format!("state_dir = '{}'\n", through.display())).expect("write");
        let err = ClientConfig::load(&path)
            .expect("load")
            .service_state_dir(&unregistered)
            .expect_err("through a link");
        assert!(err.contains("is a link"), "{err}");
        ClientConfig::load(&path)
            .expect("load")
            .service_state_dir(&roots(dir.path(), None, Some(&through)))
            .expect_err("registered, through a link");

        std::fs::write(&path, "").expect("write");
        std::os::unix::fs::symlink(&outside, unregistered.data.join("state")).expect("link");
        ClientConfig::load(&path)
            .expect("load")
            .service_state_dir(&unregistered)
            .expect_err("the default, planted as a link");
    }

    /// A privileged step reads `supervisor.toml` within a bound: a file over it is refused,
    /// naming the file and the bound, before it is read into a buffer that would grow.
    /// Verifies: SEC-secrets-wiped-client-copies-locked, CLT-accounts-network-and-sysusers
    #[test]
    fn a_privileged_load_refuses_a_configuration_over_the_bound() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        let mut text = String::from("endpoint = 'ws://127.0.0.1:4320/v1/opamp'\n");
        let bound = fleet_util::nofollow::MAX_READ_BYTES;
        text.push_str(&"#".repeat(usize::try_from(bound).expect("bound")));
        std::fs::write(&path, text).expect("write");

        let err = ClientConfig::load_held(&path).expect_err("over the bound");
        assert!(err.contains("supervisor.toml"), "{err}");
        assert!(err.contains(&bound.to_string()), "{err}");

        std::fs::write(&path, "endpoint = 'ws://127.0.0.1:4320/v1/opamp'\n").expect("write");
        ClientConfig::load_held(&path).expect("within the bound");
    }

    /// The running Client reads its token into a locked buffer of its own kind, the first line
    /// alone, and refuses a file that holds no token, a link at its name, and, on Unix, a file
    /// another account owns, naming the file and never the token (SEC-enrolment-by-token §6,
    /// SEC-secrets-wiped-client-copies-locked §5).
    /// Verifies: SEC-enrolment-by-token, SEC-secrets-wiped-client-copies-locked
    #[test]
    fn the_running_client_reads_its_token_locked_and_refuses_what_is_no_token() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("supervisor.toml");
        let token = dir.path().join("token");
        std::fs::write(
            &path,
            format!(
                "[enrolment]\ntoken_file = {:?}\nendpoint = \"wss://fleet.example/v1/opamp\"\n",
                token.display().to_string()
            ),
        )
        .expect("write");
        let owner_only = |file: &Path| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600))
                    .expect("chmod");
            }
            let _ = file;
        };
        std::fs::write(&token, "\u{feff}ofe1.aWQ.c2VjcmV0\r\nsecond line\n").expect("write");
        owner_only(&token);
        let mut loaded = ClientConfig::load(&path).expect("load");
        loaded.read_enrolment_token().expect("read");
        let (endpoint, held) = loaded.enrolling_by_token().expect("enrolling by token");
        assert_eq!(endpoint, "wss://fleet.example/v1/opamp");
        assert_eq!(held.as_str(), "ofe1.aWQ.c2VjcmV0");
        assert!(
            !format!("{loaded:?}").contains("c2VjcmV0"),
            "Debug shows the token"
        );

        for text in ["", "c2VjcmV0\n", "ofe1.c2VjcmV0\n", "ofe1.aWQ.c2Vj cmV0\n"] {
            std::fs::write(&token, text).expect("write");
            owner_only(&token);
            let mut loaded = ClientConfig::load(&path).expect("load");
            let err = loaded.read_enrolment_token().expect_err(text);
            assert!(err.contains(&token.display().to_string()), "{text}: {err}");
            assert!(!err.contains("c2Vj"), "{text}: {err}");
        }
        #[cfg(unix)]
        {
            let real = dir.path().join("real-token");
            std::fs::write(&real, "ofe1.aWQ.c2VjcmV0\n").expect("write");
            owner_only(&real);
            std::fs::remove_file(&token).expect("remove");
            std::os::unix::fs::symlink(&real, &token).expect("link");
            let mut loaded = ClientConfig::load(&path).expect("load");
            let err = loaded.read_enrolment_token().expect_err("a link");
            assert!(err.contains(&token.display().to_string()), "{err}");

            let meta = std::fs::metadata(&real).expect("meta");
            // SAFETY: `geteuid` has no preconditions and cannot fail.
            let own = unsafe { libc::geteuid() };
            check_token_file_access(&real, &meta, own).expect("owned and closed");
            let err = check_token_file_access(&real, &meta, own.wrapping_add(1))
                .expect_err("another account's");
            assert!(err.contains(&real.display().to_string()), "{err}");
            assert!(err.contains("not by this Client's account"), "{err}");
        }
    }

    /// On Windows a token file is held to its DACL: one open to no one beyond the Client's
    /// account, SYSTEM and the Administrators passes, whoever owns it; one that grants anyone else
    /// a right to its contents, a null DACL among them, is refused naming the file and whom it is
    /// open to (SEC-enrolment-by-token §6).
    /// Verifies: SEC-enrolment-by-token
    #[test]
    fn a_token_file_open_beyond_the_clients_keepers_is_refused_naming_whom() {
        let file = Path::new(r"C:\ProgramData\opamp-fleet\state\enrolment-token");
        let own = "S-1-5-80-1-2-3-4-5";
        for kept in [
            "D:AI(A;ID;FA;;;SY)(A;ID;FA;;;BA)(A;ID;0x1301bf;;;S-1-5-80-1-2-3-4-5)",
            "D:P(A;;FA;;;S-1-5-80-1-2-3-4-5)",
            "D:",
        ] {
            check_token_dacl(file, kept, own, &as_written).expect(kept);
        }
        let err = check_token_dacl(
            file,
            "D:AI(A;ID;FA;;;SY)(A;ID;FA;;;BA)(A;ID;0x1200a9;;;BU)(A;ID;0x1301bf;;;AU)",
            own,
            &as_written,
        )
        .expect_err("open to the users");
        assert!(err.contains(&file.display().to_string()), "{err}");
        assert!(err.contains("BU, AU"), "{err}");
        assert!(err.contains(own), "{err}");
        let err = check_token_dacl(file, "D:NO_ACCESS_CONTROL", own, &as_written)
            .expect_err("a null DACL");
        assert!(err.contains(&file.display().to_string()), "{err}");
    }

    /// A token file the system writes as granted to the Client's account by an alias, as it
    /// writes the built-in Administrator `LA`, passes where the system reads the alias as that
    /// account's SID; read as written, the alias is someone else, named as written
    /// (SEC-enrolment-by-token §6).
    /// Verifies: SEC-enrolment-by-token
    #[test]
    fn a_token_file_granted_to_the_clients_account_by_alias_is_kept() {
        let file = Path::new(r"C:\Users\Administrator\token");
        let own = "S-1-5-21-1-2-3-500";
        let written = "D:AI(A;ID;FA;;;SY)(A;ID;FA;;;BA)(A;ID;FA;;;LA)";
        let resolve = |alias: &str| (alias == "LA").then(|| Sid::parse(own).expect("sid"));
        check_token_dacl(file, written, own, &resolve).expect("the Client's own account");
        let err = check_token_dacl(file, written, own, &as_written).expect_err("as written");
        assert!(err.contains("lets LA read"), "{err}");
    }
}
