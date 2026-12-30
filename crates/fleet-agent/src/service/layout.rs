//! The versioned install layout (CLT-service-accounts-sysusers-network): what makes a future
//! self-update a pointer switch.
//!
//! ```text
//! <root>/versions/supervisor-<MAJOR.MINOR.PATCH>-<hash>/supervisor
//! <root>/current -> versions/supervisor-…/   # symlink (Unix) / junction (Windows)
//! ```
//!
//! The default state directory is [`STATE_DIR_NAME`] under the *data* root — the same directory
//! as this layout's root everywhere except Linux system installs, where the layout executes from
//! `/opt` while data stays in `/var/lib` (CLT-installed-service-and-layout §12).
//!
//! The directory name is Elastic Agent's `<component>-<version>-<hash>` scheme: always the bare
//! version base and the commit short-hash, never the pre-release — whether a directory holds a
//! release or a dev build is answered by the manifest inside it, which records the full
//! OPS-each-program-stamps-its-version version string and the binary's SHA-256 (what a future
//! self-update verifies against). The service's program is `<root>/current/supervisor`, so
//! switching versions never re-registers the service.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use hivevm_nofollow::HeldDir;

/// The platform's binary filename inside a version directory (CLT-installed-service-and-layout,
/// CLT-service-accounts-sysusers-network).
///
/// It is two contracts at once: the program a service unit is registered against, and the archive
/// member a self-update extracts from an offered package. Changing it after a release is therefore
/// not a rename but a migration — see CLT-installed-service-and-layout.
pub const BINARY_FILENAME: &str = if cfg!(windows) {
    "supervisor.exe"
} else {
    "supervisor"
};

/// The **program's** name: the prefix of every version directory, and the same string
/// [`BINARY_FILENAME`] carries without its Windows extension. One definition, so the directory and
/// the file it holds cannot drift.
///
/// Not the product's, and not the service's. CLT-service-accounts-sysusers-network §17 registers
/// the service under
/// [`PRODUCT_NAME`](crate::product::PRODUCT_NAME), and CLT-service-accounts-sysusers-network §6
/// keeps this constant off it
/// on purpose: the version directory and the archive member a self-update extracts are identical in
/// every variant build, which is what lets one published package Set serve them all.
pub const COMPONENT: &str = "supervisor";

/// The manifest inside each version directory: the full version string and the content hash.
const MANIFEST_FILENAME: &str = "manifest.toml";

/// The state directory's name under its root (CLT-installed-service-and-layout) — the *data* root,
/// which CLT-service-accounts-sysusers-network §17
/// places beside the configuration rather than inside the executable layout on Linux
/// system installs.
pub const STATE_DIR_NAME: &str = "state";

/// The install layout rooted at an operator-chosen directory (never a fixed path).
#[derive(Debug, Clone)]
pub struct Layout {
    root: PathBuf,
}

impl Layout {
    /// A layout rooted at `root`; nothing is created until something is staged.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// `<root>/versions` — every installed version, side by side.
    #[must_use]
    pub fn versions_dir(&self) -> PathBuf {
        self.root.join("versions")
    }

    /// `<root>/versions/<name>` for a version-directory name.
    #[must_use]
    pub fn version_dir(&self, name: &str) -> PathBuf {
        self.versions_dir().join(name)
    }

    /// `<root>/current` — the stable pointer the service is registered against.
    #[must_use]
    pub fn current(&self) -> PathBuf {
        self.root.join("current")
    }

    /// `<root>/current/supervisor` — the program path an installed service runs.
    #[must_use]
    pub fn current_binary(&self) -> PathBuf {
        self.current().join(BINARY_FILENAME)
    }

    /// Holds the layout root (CLT-installed-service-and-layout): every step of a command or of a
    /// self-update beneath it then goes through the one [`HeldLayout`] this returns.
    ///
    /// On Windows the service's account holds delete on the root, so a root that is a reparse
    /// point is refused (CLT-service-accounts-sysusers-network §13). The handle, held without
    /// `FILE_SHARE_DELETE`, keeps the root from being renamed away and replaced by a junction until
    /// it is dropped. On Unix the root's name is followed, and holding it costs nothing.
    ///
    /// # Errors
    /// Returns an error naming the root when it is missing, no directory, or on Windows a reparse
    /// point. Nothing is written beneath it then.
    pub fn hold(&self) -> Result<HeldLayout, String> {
        HeldDir::open_root(&self.root)
            .map(|root| HeldLayout {
                layout: self.clone(),
                root,
            })
            .map_err(|e| format!("cannot hold the layout root {}: {e}", self.root.display()))
    }

    /// Point `current` at `version_dir`, holding the root for this one step ([`Layout::hold`]).
    ///
    /// # Errors
    /// Returns an error if the root cannot be held or the pointer cannot be created.
    pub fn set_current(&self, version_dir: &Path) -> Result<(), String> {
        self.hold()?.set_current(version_dir)
    }

    /// Detect the layout an executable runs from (`<root>/versions/<version-dir>/supervisor`),
    /// returning the layout and the version directory. `None` for binaries outside a layout
    /// (development builds, `cargo run`).
    #[must_use]
    pub fn enclosing(exe: &Path) -> Option<(Layout, PathBuf)> {
        let version_dir = exe.parent()?;
        let versions = version_dir.parent()?;
        if versions.file_name()? != "versions" {
            return None;
        }
        let root = versions.parent()?;
        Some((Layout::new(root), version_dir.to_path_buf()))
    }

    /// Self-heal a torn pointer switch (CLT-service-accounts-sysusers-network): if `current` does
    /// not resolve to
    /// `running_dir` — the version directory this binary actually runs from — repoint it.
    /// Returns whether a repair happened.
    ///
    /// # Errors
    /// Returns an error if the pointer cannot be inspected or repaired.
    pub fn heal_current(&self, running_dir: &Path) -> Result<bool, String> {
        if self.names(running_dir) {
            return Ok(false);
        }
        self.set_current(running_dir)?;
        Ok(true)
    }

    /// Whether `current` resolves, and to a version directory other than `version_dir`: a
    /// self-update switched it. A pointer or a directory that cannot be resolved — one the account
    /// asking may not resolve among them — is no evidence of a switch.
    #[must_use]
    pub fn names_another(&self, version_dir: &Path) -> bool {
        std::fs::canonicalize(self.current())
            .ok()
            .zip(std::fs::canonicalize(version_dir).ok())
            .is_some_and(|(current, version)| current != version)
    }

    /// Whether `current` resolves to `version_dir`. A pointer or a directory that cannot be
    /// resolved names nothing.
    #[must_use]
    pub fn names(&self, version_dir: &Path) -> bool {
        std::fs::canonicalize(self.current())
            .ok()
            .zip(std::fs::canonicalize(version_dir).ok())
            .is_some_and(|(current, version)| current == version)
    }
}

/// The layout root, held from the first step beneath it to the last ([`Layout::hold`]).
pub struct HeldLayout {
    layout: Layout,
    root: HeldDir,
}

impl HeldLayout {
    /// The layout this holds the root of.
    #[must_use]
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The version directory `name`, created where it is missing beneath the held root: `versions/`
    /// and the directory are each opened as themselves, never through a link.
    ///
    /// # Errors
    /// Returns an error naming the directory when it cannot be created or is a link.
    pub fn version_dir(&self, name: &str) -> Result<HeldDir, String> {
        self.root
            .dir("versions", 0o755)
            .and_then(|versions| versions.dir(name, 0o755))
            .map_err(|e| {
                format!(
                    "cannot create {}: {e}",
                    self.layout.version_dir(name).display()
                )
            })
    }

    /// Point `current` at `version_dir`, beneath the held root.
    ///
    /// On Unix this is atomic: a temporary symlink is `rename`d over `current` (never
    /// unlink-then-relink, which leaves a window with no pointer). On Windows the junction is
    /// recreated; callers only switch while the service is stopped
    /// (CLT-service-accounts-sysusers-network).
    ///
    /// The root stays held while the pointer changes, so it cannot be renamed away and replaced by
    /// a junction under the switch (CLT-service-accounts-sysusers-network §11 and §13). The names
    /// in it
    /// are then removed, created and renamed as themselves: a link at `current` or at the
    /// temporary name is replaced, never followed.
    ///
    /// # Errors
    /// Returns an error if the pointer cannot be created.
    pub fn set_current(&self, version_dir: &Path) -> Result<(), String> {
        let current = self.root.path().join("current");
        #[cfg(unix)]
        {
            let staging = self.root.path().join(".current.tmp");
            let _ = std::fs::remove_file(&staging);
            std::os::unix::fs::symlink(version_dir, &staging)
                .map_err(|e| format!("cannot create the current pointer: {e}"))?;
            std::fs::rename(&staging, current)
                .map_err(|e| format!("cannot switch the current pointer: {e}"))
        }
        #[cfg(windows)]
        {
            if current.exists() {
                self.root
                    .remove_dir("current")
                    .map_err(|e| format!("cannot remove the current junction: {e}"))?;
            }
            // A directory junction needs no symlink privilege (unlike a real symlink), which is
            // why CLT-service-accounts-sysusers-network uses one. `mklink /J` is the canonical way
            // to create it.
            //
            // Both paths go through `backslashed` first: `mklink` is a `cmd` builtin, and `cmd`
            // reads `/` as the start of a switch. A root an operator wrote as `C:/fleet` — which
            // every other Windows API here accepts — would otherwise fail as `Invalid switch`,
            // during a self-update, with a message about switches rather than about paths.
            let status = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(backslashed(&current))
                .arg(backslashed(version_dir))
                .status()
                .map_err(|e| format!("cannot run mklink: {e}"))?;
            if status.success() {
                Ok(())
            } else {
                Err(format!("mklink /J failed with {status}"))
            }
        }
    }
}

/// The version-directory name for a full OPS-each-program-stamps-its-version version string:
/// `supervisor-<MAJOR.MINOR.PATCH>-<hash>` — never the pre-release
/// (CLT-service-accounts-sysusers-network).
#[must_use]
pub fn version_dir_name(full_version: &str) -> String {
    let (base, metadata) = full_version.split_once('+').unwrap_or((full_version, ""));
    let core = base.split_once('-').map_or(base, |(core, _)| core);
    if metadata.is_empty() {
        // An OPAMP_PRODUCT_VERSION-override build outside a repository has no commit to cite.
        format!("{COMPONENT}-{core}")
    } else {
        format!("{COMPONENT}-{core}-{metadata}")
    }
}

/// This executable's path, resolved through the pointer it was started by.
///
/// `std::env::current_exe` is documented to differ exactly here: started through a symbolic link,
/// "some platforms will return the path of the symbolic link and other platforms will return the
/// path of the symbolic link's target". Linux reads `/proc/self/exe` and returns the target; macOS
/// returns the link. The service is registered against `<root>/current/supervisor` — the whole
/// point of the pointer — so on the platforms that return the link, the path is
/// `<root>/current/supervisor`, whose grandparent is not `versions`, and [`Layout::enclosing`]
/// finds no layout at all. What depends on that: the self-update (CLT-self-update-one-lifecycle)
/// and the torn-pointer repair, neither of which would ever run.
///
/// The resolution is what makes the two platforms agree. On Windows the pointer is a junction and
/// the same difference applies, but `canonicalize` answers in the `\\?\` verbatim form there, which
/// `mklink /J` will not take — so the prefix is stripped back off.
///
/// # Errors
/// Returns an error when the executable cannot be located at all.
pub fn running_exe() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot locate this executable: {e}"))?;
    Ok(resolve(exe))
}

/// The resolution [`running_exe`] performs, apart from it — the function above can only ever ask
/// about the process running it, which on this platform is already resolved.
///
/// An unresolvable path is not a reason to fail: what it names is still where this binary runs
/// from, and every caller is better off with it than with an error.
fn resolve(exe: PathBuf) -> PathBuf {
    match std::fs::canonicalize(&exe) {
        Ok(resolved) => plain(resolved),
        Err(_) => exe,
    }
}

/// A path spelled the only way `cmd` reads as a path: `/` is a switch to it, and a separator to
/// everything else on Windows.
#[cfg(windows)]
fn backslashed(path: &Path) -> std::ffi::OsString {
    match path.to_str() {
        Some(text) => std::ffi::OsString::from(text.replace('/', "\\")),
        // Not UTF-8, so there is nothing safe to rewrite — hand it over as it is and let the
        // failure, if any, come from the path rather than from this.
        None => path.as_os_str().to_os_string(),
    }
}

/// Windows' `canonicalize` answers `\\?\C:\…` (and `\\?\UNC\server\share`); every other platform
/// hands the path back as it is.
#[cfg(windows)]
fn plain(path: PathBuf) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path;
    };
    match text.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(match rest.strip_prefix("UNC\\") {
            Some(unc) => format!(r"\\{unc}"),
            None => rest.to_string(),
        }),
        None => path,
    }
}

#[cfg(not(windows))]
fn plain(path: PathBuf) -> PathBuf {
    path
}

/// What a `service` verb knows of where an installed Client lives before it reads the
/// configuration: its two roots, and the state directory an administrator named — by
/// `--state-dir`, or by the registration an earlier install wrote
/// (CLT-installed-service-and-layout §14).
#[derive(Debug, Clone)]
pub struct Roots {
    /// The absolute `--state-dir` this command was given.
    pub named: Option<PathBuf>,
    /// The state directory the service's system registration carries.
    pub registered: Option<PathBuf>,
    /// The data root, holding `supervisor.toml` and by default the state directory.
    pub data: PathBuf,
    /// The layout root, holding `versions/` and `current`.
    pub layout: PathBuf,
}

/// Whether `dir` lies beneath one of `roots`, through real directories only: the test a directory
/// taken from `supervisor.toml` passes before `service install` or `service config` acts on it.
///
/// The file belongs to the service's account (CLT-service-accounts-sysusers-network §1), and the
/// install runs as root or
/// an Administrator, creates what it names, restricts it on Windows and hands it over to that
/// account. A directory the file names is therefore that account's word, and it is taken only where
/// the install's own roots already are (CLT-installed-service-and-layout §15): lexically beneath
/// one of them, with no `.` or `..` after the root, and with every component below the root that
/// exists a directory and not a symbolic link or junction — a link the account planted there would
/// carry what the install does out of the root. The roots are the operator's, named by flag or by
/// platform default, and are not inspected. The spelling is compared, not a resolved path: a
/// directory named by another spelling of a root is refused, never followed.
///
/// # Errors
/// Returns why `dir` is not beneath any of `roots`.
pub fn beneath(dir: &Path, roots: &[&Path]) -> Result<(), String> {
    let mut why = None;
    for root in roots {
        let Ok(rest) = dir.strip_prefix(root) else {
            continue;
        };
        match through_directories(root, rest) {
            Ok(()) => return Ok(()),
            Err(e) => {
                why.get_or_insert(e);
            }
        }
    }
    Err(why.unwrap_or_else(|| {
        let roots: Vec<String> = roots
            .iter()
            .map(|root| root.display().to_string())
            .collect();
        format!("it is not beneath {}", roots.join(" or "))
    }))
}

/// Creates the state directory `dir` where it is missing, as `service install` does before it
/// hands the directory over (CLT-service-accounts-sysusers-network §12). Beneath one of `roots`,
/// which belong to the
/// service's account, the root is created where it is missing, and every component below it is
/// created and opened as itself, one held directory at a time, so a link the account put on the
/// way is refused, and nothing is created where it points. A directory outside every root is the
/// administrator's, named by `--state-dir` or by an earlier registration, and is created as its
/// path says.
///
/// # Errors
/// Returns an error when a component cannot be created, or is a link or no directory.
pub fn create_state_dir(dir: &Path, roots: &[&Path]) -> Result<(), String> {
    let refused =
        |e: std::io::Error| format!("cannot create the state directory {}: {e}", dir.display());
    let Some((root, rest)) = roots
        .iter()
        .find_map(|root| dir.strip_prefix(root).ok().map(|rest| (*root, rest)))
    else {
        return std::fs::create_dir_all(dir).map_err(refused);
    };
    // The root's own name is the administrator's (CLT-service-accounts-sysusers-network §13).
    std::fs::create_dir_all(root).map_err(refused)?;
    let mut held = HeldDir::open_root(root).map_err(|e| refused(e.into()))?;
    for component in rest.components() {
        let std::path::Component::Normal(name) = component else {
            return Err(format!(
                "the state directory {} steps out of {} with `.` or `..`",
                dir.display(),
                root.display()
            ));
        };
        let name = name
            .to_str()
            .ok_or_else(|| format!("the state directory {} is not a UTF-8 path", dir.display()))?;
        held = held.dir(name, 0o755).map_err(|e| refused(e.into()))?;
    }
    Ok(())
}

/// Walks `rest` down from `root`, refusing a `.`, a `..` and anything that exists and is not a
/// directory reached without a link; what does not exist yet ends the walk.
fn through_directories(root: &Path, rest: &Path) -> Result<(), String> {
    let mut at = root.to_path_buf();
    for component in rest.components() {
        let std::path::Component::Normal(name) = component else {
            return Err(format!(
                "it steps out of {} with `.` or `..`",
                root.display()
            ));
        };
        at.push(name);
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_dir() => {}
            Ok(_) => return Err(format!("{} is a link or not a directory", at.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(format!("cannot inspect {}: {e}", at.display())),
        }
    }
    Ok(())
}

/// `path` with its links resolved, as far as it exists: the part that exists is canonicalized,
/// in its plain form on Windows, and the rest is joined on as it is spelled.
#[must_use]
pub fn resolved(path: &Path) -> PathBuf {
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return plain(canonical);
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => resolved(parent).join(name),
        _ => path.to_path_buf(),
    }
}

/// Whether `path` is the root of a filesystem: `/`, a drive's root such as `C:\`, or a network
/// share's root such as `\\server\share\`. Nothing but a prefix and a root follow in it.
#[must_use]
pub fn is_filesystem_root(path: &Path) -> bool {
    use std::path::Component;
    path.has_root()
        && path
            .components()
            .all(|component| matches!(component, Component::Prefix(_) | Component::RootDir))
}

/// Whether two resolved paths name the same directory: spelled alike, and on Windows alike but for
/// case.
#[must_use]
pub fn same_path(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    return a
        .to_string_lossy()
        .trim_end_matches('\\')
        .eq_ignore_ascii_case(b.to_string_lossy().trim_end_matches('\\'));
    #[cfg(not(windows))]
    return a == b;
}

/// Removes the root `root` with everything beneath it, for `service uninstall --purge`
/// (CLT-install-uninstall-scripts). The root is opened once, as every command opens it
/// (CLT-installed-service-and-layout), and every entry beneath it is reached through that handle,
/// one held directory at a time. A link beneath it — a symbolic link or a junction — is removed as
/// a link, and what it points to stays. The root's own name is the operator's and is followed on
/// Unix, as [`HeldDir::open_root`] says; a root that is itself a link loses the link last.
///
/// Removes what it can and returns each path it failed to remove, with why. A directory that keeps
/// an entry it could not remove is not named again. A root that does not exist is nothing to
/// remove.
#[must_use]
pub fn remove_root(root: &Path) -> Vec<String> {
    #[cfg(windows)]
    let running = running_exe().ok();
    #[cfg(not(windows))]
    let running: Option<PathBuf> = None;
    remove_root_running(root, running.as_deref())
}

/// [`remove_root`], where `running` is the program this command runs from. Windows deletes no
/// program that runs, and the machine `Path` names `<root>\current`
/// (CLT-install-uninstall-scripts), so the purge may run from the root it removes. There the
/// program is moved out of the root first and deleted at the next restart. Elsewhere `running` is
/// not looked at: a running program's name may go.
fn remove_root_running(root: &Path, running: Option<&Path>) -> Vec<String> {
    let held = match HeldDir::open_root(root) {
        Ok(held) => held,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => return vec![format!("{}: {e}", root.display())],
    };
    let mut failed = Vec::new();
    #[cfg(windows)]
    if let Some(running) = running {
        if let Err(e) = move_running_out(&held, running) {
            failed.push(e);
        }
    }
    #[cfg(not(windows))]
    let _ = running;
    let emptied = empty(&held, &mut failed);
    // Windows holds a directory against its removal: the handle goes before the name.
    drop(held);
    if emptied {
        if let Err(e) = remove_root_name(root) {
            failed.push(format!("{}: {e}", root.display()));
        }
    }
    failed
}

/// Moves the program `running` out of the held root `root` where it lies beneath it, and marks it
/// for deletion at the next restart. It goes into `%TEMP%`, or beside the root where `%TEMP%` lies
/// on another volume: a running program may be renamed on its own volume only. Each directory down
/// to it is held, so no link is entered on the way.
///
/// # Errors
/// Returns the program, and why it could not be moved out or marked.
#[cfg(windows)]
fn move_running_out(root: &HeldDir, running: &Path) -> Result<(), String> {
    use std::path::Component;
    let exe = resolved(running);
    let Ok(rest) = exe.strip_prefix(resolved(root.path())) else {
        return Ok(());
    };
    let names: Option<Vec<&str>> = rest
        .components()
        .map(|component| match component {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect();
    let Some((file, dirs)) = names.as_deref().and_then(<[&str]>::split_last) else {
        return Ok(());
    };
    let not_moved = |e: String| {
        format!(
            "{}: this command runs it, and it cannot be moved out of the root: {e}",
            exe.display()
        )
    };
    let mut held: Vec<HeldDir> = Vec::new();
    for name in dirs {
        let next = held.last().unwrap_or(root).open_dir(name);
        held.push(next.map_err(|e| not_moved(e.to_string()))?);
    }
    let source = held.last().unwrap_or(root).path().join(file);
    let name = format!(
        "{}-purged-{}-{file}",
        crate::product::PRODUCT_NAME,
        std::process::id()
    );
    let mut places = vec![std::env::temp_dir()];
    if let Some(beside) = root.path().parent() {
        places.push(beside.to_path_buf());
    }
    let mut why = String::from("no place to move it to");
    for place in places {
        let target = place.join(&name);
        match std::fs::rename(&source, &target) {
            Ok(()) => {
                return crate::platform::win32::delete_at_restart(&target).map_err(|e| {
                    format!(
                        "{}: this command ran it from the root, so it was moved here, and it \
                         cannot be marked for deletion at the next restart: {e}",
                        target.display()
                    )
                });
            }
            Err(e) => why = format!("{}: {e}", target.display()),
        }
    }
    Err(not_moved(why))
}

/// Removes every entry of `dir`, a directory after what it holds, a link as a link. Pushes each
/// entry it failed to remove onto `failed`, and returns whether `dir` is empty now.
fn empty(dir: &HeldDir, failed: &mut Vec<String>) -> bool {
    use hivevm_nofollow::Kind;
    let entries = match dir.list() {
        Ok(entries) => entries,
        Err(e) => {
            failed.push(format!("{}: {e}", dir.path().display()));
            return false;
        }
    };
    let mut emptied = true;
    for (name, kind) in entries {
        let removed = match kind {
            Kind::Dir => match dir.open_dir(&name) {
                Ok(inner) => {
                    let inner_emptied = empty(&inner, failed);
                    drop(inner);
                    if !inner_emptied {
                        emptied = false;
                        continue;
                    }
                    dir.remove_dir(&name).map_err(std::io::Error::from)
                }
                Err(e) => Err(e.into()),
            },
            Kind::Link => remove_link(dir, &name),
            Kind::File | Kind::Other => dir.remove(&name).map_err(std::io::Error::from),
        };
        match removed {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                emptied = false;
                failed.push(format!("{}: {e}", dir.path().join(&name).display()));
            }
            _ => {}
        }
    }
    emptied
}

/// Removes the link `name` in `dir` as a link. On Windows a junction or a symbolic link to a
/// directory is a directory entry, which only a directory's removal takes, and never its target.
fn remove_link(dir: &HeldDir, name: &str) -> std::io::Result<()> {
    let removed = dir.remove(name);
    #[cfg(windows)]
    if removed.is_err() {
        return Ok(dir.remove_dir(name)?);
    }
    Ok(removed?)
}

/// Removes the emptied root's own name: a link as a link, a directory as an empty directory.
fn remove_root_name(root: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    if std::fs::symlink_metadata(root)?.file_type().is_symlink() {
        return std::fs::remove_file(root);
    }
    std::fs::remove_dir(root)
}

/// Writes a version directory's manifest: the full version string and the content hash of the
/// binary beside it, headed by a comment naming what wrote it.
pub(crate) fn write_manifest(
    dir: &HeldDir,
    written_by: &str,
    version: &str,
    sha256: &str,
) -> std::io::Result<()> {
    dir.write(
        MANIFEST_FILENAME,
        manifest(written_by, version, sha256).as_bytes(),
        0o644,
    )
    .map_err(std::io::Error::from)
}

fn manifest(written_by: &str, version: &str, sha256: &str) -> String {
    format!("# Written by {written_by}.\nversion = \"{version}\"\nsha256 = \"{sha256}\"\n")
}

/// Stage the running executable into its version directory, write the manifest, and point
/// `current` at it. Returns the program path to register the service with
/// (`<root>/current/supervisor`). Staging an already-present version replaces its contents — an
/// idempotent re-install, never a silent mix of two builds — except when the staged binary
/// already holds these exact bytes, which is skipped rather than rewritten: `service install`
/// can arrive through the `PATH` symlink (CLT-service-accounts-sysusers-network) and then *runs
/// from* the staged file, and
/// Linux refuses to write over a running executable (`ETXTBSY`).
///
/// The layout root belongs to the service's account (CLT-service-accounts-sysusers-network), and
/// this runs as root. So
/// every step goes through the root the command holds (CLT-installed-service-and-layout),
/// `versions/` and the version directory are each opened without following a link at their name,
/// and the program and the manifest are written whole to new temporary names and renamed into
/// place, the program executable from its creation: a link the account put anywhere below the
/// root is refused or replaced, never written through.
///
/// # Errors
/// Returns an error if the executable cannot be read or the layout cannot be written.
pub fn stage_current_exe(held: &HeldLayout) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot locate this executable: {e}"))?;
    let bytes = std::fs::read(&exe).map_err(|e| format!("cannot read {}: {e}", exe.display()))?;
    let sha256 = hex::encode(Sha256::digest(&bytes));

    let version = fleet_core::version::current();
    let dir = held.version_dir(&version_dir_name(version))?;

    let binary = dir.path().join(BINARY_FILENAME);
    // Compared with the staged file itself, never trusted from the manifest beside it: the manifest
    // says what was staged, the file is what would run.
    let already_staged = dir
        .read(BINARY_FILENAME, bytes.len() as u64)
        .is_ok_and(|staged| *staged == bytes);
    if !already_staged {
        dir.write(BINARY_FILENAME, &bytes, 0o755)
            .map_err(|e| format!("cannot write {}: {e}", binary.display()))?;
    }

    dir.write(
        MANIFEST_FILENAME,
        manifest("`supervisor service install`", version, &sha256).as_bytes(),
        0o644,
    )
    .map_err(|e| {
        format!(
            "cannot write {}: {e}",
            dir.path().join(MANIFEST_FILENAME).display()
        )
    })?;

    held.set_current(dir.path())?;
    Ok(held.layout().current_binary())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verifies: CLT-installed-service-and-layout, CLT-service-accounts-sysusers-network
    #[test]
    fn the_directory_name_is_base_plus_hash_never_the_prerelease() {
        assert_eq!(
            version_dir_name("1.2.3+a1b2c3d"),
            "supervisor-1.2.3-a1b2c3d"
        );
        assert_eq!(
            version_dir_name("1.2.3-dev+b4e5f6a"),
            "supervisor-1.2.3-b4e5f6a"
        );
        assert_eq!(
            version_dir_name("0.0.0-dev+a1b2c3d"),
            "supervisor-0.0.0-a1b2c3d"
        );
        // An override build outside a repository carries no metadata.
        assert_eq!(version_dir_name("9.9.9"), "supervisor-9.9.9");
    }

    #[test]
    fn paths_derive_from_the_root() {
        let layout = Layout::new("/opt/x");
        assert_eq!(layout.versions_dir(), PathBuf::from("/opt/x/versions"));
        assert_eq!(layout.current(), PathBuf::from("/opt/x/current"));
        assert!(layout.current_binary().starts_with("/opt/x/current"));
    }

    /// Runs on every platform, because the pointer is *not* the same thing on every platform: a
    /// symlink on Unix, a junction created through `cmd` on Windows
    /// (CLT-service-accounts-sysusers-network). Gating this to Unix
    /// left the mechanism with the more moving parts as the untested one.
    /// Verifies: CLT-installed-service-and-layout, CLT-service-accounts-sysusers-network
    #[test]
    fn set_current_points_and_repoints() {
        let dir = tempfile::tempdir().expect("tempdir");
        // Canonicalize up front: macOS tempdirs live under /var → /private/var, so a resolved
        // pointer would otherwise never equal the raw path.
        let layout = Layout::new(dir.path().canonicalize().expect("canonical tempdir"));
        let a = layout.version_dir("supervisor-1.0.0-aaaaaaa");
        let b = layout.version_dir("supervisor-2.0.0-bbbbbbb");
        std::fs::create_dir_all(&a).expect("create a");
        std::fs::create_dir_all(&b).expect("create b");

        // Both sides resolved: on Windows `canonicalize` answers in the `\\?\` form, and comparing
        // it against a path built by joining would fail on the prefix rather than on the pointer.
        let resolved = |path: &Path| std::fs::canonicalize(path).expect("resolve");
        layout.set_current(&a).expect("point at a");
        assert_eq!(resolved(&layout.current()), resolved(&a));
        // Repointing replaces the pointer without a gap.
        layout.set_current(&b).expect("repoint at b");
        assert_eq!(resolved(&layout.current()), resolved(&b));
    }

    /// A root an operator wrote with forward slashes — `--root C:/fleet`, which every Windows API
    /// in this Client accepts. `mklink` is a `cmd` builtin and `cmd` reads `/` as a switch, so
    /// passed through as written it fails with `Invalid switch` in the middle of a self-update.
    #[cfg(windows)]
    #[test]
    fn a_root_written_with_forward_slashes_still_gets_its_pointer() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir
            .path()
            .canonicalize()
            .expect("canonical tempdir")
            .to_string_lossy()
            .replace('\\', "/");
        let layout = Layout::new(&root);
        let version_dir = layout.version_dir("supervisor-1.0.0-aaaaaaa");
        std::fs::create_dir_all(&version_dir).expect("create the version directory");

        layout.set_current(&version_dir).expect("point current");

        assert_eq!(
            std::fs::canonicalize(layout.current()).expect("resolve"),
            std::fs::canonicalize(&version_dir).expect("resolve"),
        );
    }

    /// Verifies: CLT-installed-service-and-layout, CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn stage_writes_binary_manifest_and_pointer() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let layout = Layout::new(dir.path());
        let program = stage_current_exe(&layout.hold().expect("hold")).expect("stage");
        assert_eq!(program, layout.current_binary());

        let version_dir = layout.version_dir(&version_dir_name(fleet_core::version::current()));
        let staged = version_dir.join(BINARY_FILENAME);
        assert!(staged.is_file());
        let mode = staged.metadata().expect("metadata").permissions().mode();
        assert_eq!(mode & 0o111, 0o111, "the staged binary must be executable");

        let manifest =
            std::fs::read_to_string(version_dir.join(MANIFEST_FILENAME)).expect("manifest");
        assert!(manifest.contains(&format!("version = \"{}\"", fleet_core::version::current())));
        let sha = manifest
            .lines()
            .find_map(|l| l.strip_prefix("sha256 = \""))
            .and_then(|rest| rest.strip_suffix('"'))
            .expect("sha256 line");
        assert_eq!(sha.len(), 64);

        assert_eq!(
            std::fs::canonicalize(layout.current()).expect("resolve current"),
            std::fs::canonicalize(&version_dir).expect("resolve version dir")
        );
    }

    /// `service install` reached through the `PATH` symlink runs *from* the staged file
    /// (CLT-service-accounts-sysusers-network); rewriting it would be refused (`ETXTBSY`), so
    /// identical bytes must be left
    /// alone. Observed via the modification time: pinned to the epoch, it only stays there when
    /// no write happened.
    /// Verifies: CLT-installed-service-and-layout, CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn restaging_identical_bytes_leaves_the_staged_binary_untouched() {
        let dir = tempfile::tempdir().expect("tempdir");
        let layout = Layout::new(dir.path());
        stage_current_exe(&layout.hold().expect("hold")).expect("stage");

        let staged = layout
            .version_dir(&version_dir_name(fleet_core::version::current()))
            .join(BINARY_FILENAME);
        let file = std::fs::File::options()
            .write(true)
            .open(&staged)
            .expect("open the staged binary");
        file.set_times(std::fs::FileTimes::new().set_modified(std::time::SystemTime::UNIX_EPOCH))
            .expect("pin the modification time");
        drop(file);

        stage_current_exe(&layout.hold().expect("hold")).expect("restage");
        assert_eq!(
            std::fs::metadata(&staged)
                .expect("metadata")
                .modified()
                .expect("mtime"),
            std::time::SystemTime::UNIX_EPOCH,
            "identical bytes must not be rewritten"
        );
    }

    /// The skip is by content, never by presence: a staged binary holding the wrong bytes — a
    /// torn write, a tamper — is replaced, which is the idempotent re-install staging promises.
    /// Verifies: CLT-installed-service-and-layout, CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn restaging_replaces_a_staged_binary_with_different_bytes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let layout = Layout::new(dir.path());
        stage_current_exe(&layout.hold().expect("hold")).expect("stage");

        let staged = layout
            .version_dir(&version_dir_name(fleet_core::version::current()))
            .join(BINARY_FILENAME);
        std::fs::write(&staged, b"not-the-client").expect("tamper");

        stage_current_exe(&layout.hold().expect("hold")).expect("restage");
        let running =
            std::fs::read(std::env::current_exe().expect("current exe")).expect("read own bytes");
        assert_eq!(
            std::fs::read(&staged).expect("read staged"),
            running,
            "different bytes must be replaced with the running binary's"
        );
    }

    /// Verifies: CLT-installed-service-and-layout, CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn a_torn_pointer_is_healed_a_correct_one_left_alone() {
        let dir = tempfile::tempdir().expect("tempdir");
        // Canonicalize up front — see set_current_points_and_repoints.
        let layout = Layout::new(dir.path().canonicalize().expect("canonical tempdir"));
        let a = layout.version_dir("supervisor-1.0.0-aaaaaaa");
        let b = layout.version_dir("supervisor-2.0.0-bbbbbbb");
        std::fs::create_dir_all(&a).expect("create a");
        std::fs::create_dir_all(&b).expect("create b");

        // Torn swap: current points at a, but the running binary lives in b.
        layout.set_current(&a).expect("point at a");
        assert!(layout.heal_current(&b).expect("heal"), "must repair");
        assert_eq!(std::fs::canonicalize(layout.current()).expect("resolve"), b);
        // Second run: nothing to do.
        assert!(!layout.heal_current(&b).expect("heal again"));
    }

    /// What tells the second service that a self-update left it behind
    /// (CLT-service-accounts-sysusers-network §17):
    /// `current` names one version directory, and no other.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn current_names_the_version_it_points_at_and_no_other() {
        let dir = tempfile::tempdir().expect("tempdir");
        let layout = Layout::new(dir.path().canonicalize().expect("canonical tempdir"));
        let a = layout.version_dir("supervisor-1.0.0-aaaaaaa");
        let b = layout.version_dir("supervisor-2.0.0-bbbbbbb");
        std::fs::create_dir_all(&a).expect("create a");
        std::fs::create_dir_all(&b).expect("create b");
        assert!(!layout.names(&a), "no pointer names nothing");
        layout.set_current(&a).expect("point at a");
        assert!(layout.names(&a));
        assert!(!layout.names(&b));
    }

    /// Only a `current` that resolves to another version is evidence of a switch: one that does
    /// not resolve — missing, or dangling — is none, so the second service does not end on it
    /// (CLT-service-accounts-sysusers-network §17).
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn a_pointer_that_does_not_resolve_names_no_other_version() {
        let dir = tempfile::tempdir().expect("tempdir");
        let layout = Layout::new(dir.path().canonicalize().expect("canonical tempdir"));
        let a = layout.version_dir("supervisor-1.0.0-aaaaaaa");
        let b = layout.version_dir("supervisor-2.0.0-bbbbbbb");
        std::fs::create_dir_all(&a).expect("create a");
        std::fs::create_dir_all(&b).expect("create b");
        assert!(!layout.names_another(&a), "no pointer");
        layout.set_current(&b).expect("point at b");
        assert!(layout.names_another(&a), "a switch to b");
        assert!(!layout.names_another(&b), "its own");
        std::fs::remove_dir(&b).expect("remove b");
        assert!(!layout.names_another(&a), "a dangling pointer");
    }

    /// `ERROR_SHARING_VIOLATION`: what a rename of a directory held without `FILE_SHARE_DELETE`
    /// fails with.
    #[cfg(windows)]
    const SHARING_VIOLATION: i32 = 32;

    /// An install holds the layout root from staging to the pointer: while it does, nobody renames
    /// the root away, and once it lets go, the root can be renamed again.
    /// Verifies: CLT-installed-service-and-layout
    #[cfg(windows)]
    #[test]
    fn the_layout_root_cannot_be_renamed_while_an_install_holds_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir
            .path()
            .canonicalize()
            .expect("canonical tempdir")
            .join("layout");
        let moved = root.with_file_name("moved");
        std::fs::create_dir(&root).expect("create the root");
        let held = Layout::new(&root).hold().expect("hold");

        stage_current_exe(&held).expect("stage");
        let refused = std::fs::rename(&root, &moved).expect_err("held");
        assert_eq!(refused.raw_os_error(), Some(SHARING_VIOLATION), "{refused}");

        drop(held);
        std::fs::rename(&root, &moved).expect("renamed once let go");
    }

    /// A self-update stages its version and moves `current` through one held root: between the
    /// two the root cannot be renamed, and the pointer lands in the root the staging wrote.
    /// Verifies: CLT-installed-service-and-layout
    #[cfg(windows)]
    #[test]
    fn staging_and_the_pointer_move_share_one_handle_of_the_root() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir
            .path()
            .canonicalize()
            .expect("canonical tempdir")
            .join("layout");
        std::fs::create_dir(&root).expect("create the root");
        let held = Layout::new(&root).hold().expect("hold");

        // Only the root's handle stays open: a held directory beneath it would keep the root from
        // a rename on its own.
        let staged = held
            .version_dir("supervisor-2.0.0-bbbbbbb")
            .expect("stage")
            .path()
            .to_path_buf();
        let refused = std::fs::rename(&root, root.with_file_name("moved")).expect_err("held");
        assert_eq!(refused.raw_os_error(), Some(SHARING_VIOLATION), "{refused}");
        held.set_current(&staged).expect("move current");

        assert_eq!(
            std::fs::canonicalize(root.join("current")).expect("resolve"),
            std::fs::canonicalize(root.join("versions/supervisor-2.0.0-bbbbbbb")).expect("resolve"),
        );
    }

    /// A layout root that is a junction cannot be held: the hold, and a pointer move that holds the
    /// root itself, fail naming the root, and nothing lands where the junction points.
    /// Verifies: CLT-installed-service-and-layout
    #[cfg(windows)]
    #[test]
    fn a_layout_root_that_cannot_be_held_writes_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let base = dir.path().canonicalize().expect("canonical tempdir");
        let elsewhere = base.join("elsewhere");
        let root = base.join("layout");
        std::fs::create_dir(&elsewhere).expect("create the target");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(backslashed(&root))
            .arg(backslashed(&elsewhere))
            .status()
            .expect("run mklink");
        assert!(status.success(), "mklink /J failed with {status}");
        let layout = Layout::new(&root);

        let refused = layout.hold().err().expect("a junction is no root to hold");
        assert!(refused.contains(&root.display().to_string()), "{refused}");
        let refused = layout
            .set_current(&layout.version_dir("supervisor-1.0.0-aaaaaaa"))
            .expect_err("a junction is no root to hold");
        assert!(refused.contains(&root.display().to_string()), "{refused}");

        assert_eq!(
            std::fs::read_dir(&elsewhere)
                .expect("list the target")
                .count(),
            0,
            "nothing is written where the junction points"
        );
    }

    #[test]
    fn enclosing_detects_a_layout_and_rejects_loose_binaries() {
        let (layout, version_dir) = Layout::enclosing(Path::new(
            "/opt/fleet/versions/supervisor-1.2.3-a1b2c3d/supervisor",
        ))
        .expect("a layout path");
        assert_eq!(layout.current(), PathBuf::from("/opt/fleet/current"));
        assert_eq!(
            version_dir,
            PathBuf::from("/opt/fleet/versions/supervisor-1.2.3-a1b2c3d")
        );
        assert!(Layout::enclosing(Path::new("/usr/bin/supervisor")).is_none());
        assert!(Layout::enclosing(Path::new("supervisor")).is_none());
    }

    /// What the service actually runs is `<root>/current/supervisor`, and on macOS that is the
    /// path `current_exe` hands back — the pointer, not the version directory behind it. The
    /// layout is invisible from there, so the resolution has to happen before anything looks for
    /// it. Provoked here with a symbolic link, which is what the pointer is on this platform
    /// anyway.
    /// Verifies: CLT-installed-service-and-layout, CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn the_layout_is_found_from_the_pointer_the_service_was_registered_against() {
        let dir = tempfile::tempdir().expect("tempdir");
        let layout = Layout::new(dir.path().canonicalize().expect("canonical tempdir"));
        let version_dir = layout.version_dir("supervisor-1.2.3-a1b2c3d");
        std::fs::create_dir_all(&version_dir).expect("create the version dir");
        std::fs::write(version_dir.join(BINARY_FILENAME), b"the-client").expect("write the binary");
        layout.set_current(&version_dir).expect("point current");

        // The macOS shape, unresolved: two directories up is the root, not `versions`.
        let through_pointer = layout.current_binary();
        assert!(
            Layout::enclosing(&through_pointer).is_none(),
            "the premise: this path alone says nothing about a layout"
        );

        let (found, running_dir) =
            Layout::enclosing(&resolve(through_pointer)).expect("resolved, the layout is there");
        assert_eq!(running_dir, version_dir);
        assert_eq!(found.current(), layout.current());
    }

    /// What tells a copy of the test binary to wait instead of testing.
    #[cfg(windows)]
    const WAIT_AS_THE_RUNNING_PROGRAM: &str = "OPAMP_FLEET_TEST_WAIT_AS_THE_RUNNING_PROGRAM";

    /// On Windows a purge run from inside the layout root moves its running program out of the
    /// root, marks it for deletion at the next restart, and removes the root
    /// (CLT-install-uninstall-scripts §24 and §26). A copy of this test binary waits in the
    /// root, standing in for the program the purge runs from.
    /// Verifies: CLT-install-uninstall-scripts
    #[cfg(windows)]
    #[test]
    fn a_purge_moves_the_running_program_out_of_the_layout_root() {
        if std::env::var_os(WAIT_AS_THE_RUNNING_PROGRAM).is_some() {
            std::thread::sleep(std::time::Duration::from_secs(120));
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("root");
        let version = root.join("versions").join("supervisor-1.0.0-aaaaaaa");
        std::fs::create_dir_all(&version).expect("version");
        let program = version.join(BINARY_FILENAME);
        std::fs::copy(std::env::current_exe().expect("test binary"), &program).expect("copy");
        // The image is mapped once the process is created, before `spawn` returns.
        let mut running = std::process::Command::new(&program)
            .args([
                "--exact",
                &crate::test_support::test_path!(
                    a_purge_moves_the_running_program_out_of_the_layout_root
                ),
            ])
            .env(WAIT_AS_THE_RUNNING_PROGRAM, "1")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("run the copy");
        let failed = remove_root_running(&root, Some(&program));
        let _ = running.kill();
        let _ = running.wait();
        let moved = std::env::temp_dir().join(format!(
            "{}-purged-{}-{BINARY_FILENAME}",
            crate::product::PRODUCT_NAME,
            std::process::id()
        ));
        let was_moved = moved.exists();
        let _ = std::fs::remove_file(&moved);
        // Only an Administrator may mark a file for deletion at the next restart.
        assert!(
            failed
                .iter()
                .all(|failure| failure.contains("cannot be marked for deletion")),
            "{failed:?}"
        );
        assert!(was_moved, "the program was moved into %TEMP%");
        assert!(!root.exists(), "the root is gone");
    }
}
