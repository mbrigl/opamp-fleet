//! The launchd backend of the service lifecycle (CLT-installed-service-and-layout): the plists
//! `service-manager` renders, the second service's socket directory, and what launchd is asked and
//! reports on macOS.

use super::*;

#[cfg(target_os = "macos")]
pub(super) fn agents_socket_dir() -> PathBuf {
    PathBuf::from("/Library/Application Support").join(agents_service_name())
}

/// How long launchd waits for a job to exit after `SIGTERM` before it kills it, where its plist
/// names no `ExitTimeOut` — as the second service's, which `service-manager` renders, does not:
/// launchd's default, which exceeds the time the second service takes to stop what it started
/// (CLT-service-accounts-sysusers-network §7).
#[cfg(any(target_os = "macos", all(test, unix)))]
pub(super) const LAUNCHD_EXIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

/// How often the removal of the second service asks launchd whether it still holds the job.
#[cfg(any(target_os = "macos", test))]
pub(super) const LAUNCHD_POLL: std::time::Duration = std::time::Duration::from_millis(200);

/// Creates the directory of the second service's socket, or takes the one there, and gives it to
/// the process account and its group, `0750`: only the process account writes it, and the Client's
/// account, a member of that group (CLT-service-accounts-sysusers-network §21), reaches the socket.
/// On
/// macOS `service install` does this, as root, for what systemd's `RuntimeDirectory=` does for the
/// unit.
///
/// The directory is made and opened through its held parent, without following a link, and changed
/// through its own handle, so nothing placed at its name is followed. Its mode is set after its
/// owner, whose change may clear it.
///
/// # Errors
/// Returns an error naming the directory when its parent is not held as [`socket_parent`] holds
/// it, or when the directory cannot be created, opened as a directory, or given to the process
/// account.
#[cfg(all(unix, any(target_os = "macos", test)))]
pub(super) fn socket_dir(dir: &Path, uid: u32, gid: u32) -> Result<(), String> {
    use std::os::fd::AsRawFd as _;
    let failed = |e: std::io::Error| format!("cannot prepare {}: {e}", dir.display());
    let (parent, name) = socket_parent(dir).map_err(failed)?;
    match hivevm_nofollow::at::mkdir(parent.as_raw_fd(), &name, 0o700) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(failed(e.into())),
        _ => {}
    }
    let handle =
        hivevm_nofollow::at::open(parent.as_raw_fd(), &name, hivevm_nofollow::at::DIRECTORY)
            .map_err(|e| failed(e.into()))?;
    std::os::unix::fs::fchown(&handle, Some(uid), Some(gid)).map_err(failed)?;
    hivevm_nofollow::at::fchmod(&handle, 0o750).map_err(|e| failed(e.into()))
}

/// The parent of the socket's directory, held, and the directory's name in it. The parent must be
/// root's or the running account's and writable by neither its group nor others: the rule a link
/// on the way to a root is trusted by (`trusted_link`), so the process account, which owns the
/// directory, can neither move it nor put anything else at its name. The parent alone is held to
/// it: the path to it is the platform's, `/Library/Application Support`, and root's.
#[cfg(all(unix, any(target_os = "macos", test)))]
pub(super) fn socket_parent(
    dir: &Path,
) -> std::io::Result<(std::os::fd::OwnedFd, std::ffi::CString)> {
    use crate::platform::storage::handle;
    use std::os::unix::ffi::OsStrExt as _;
    let (Some(parent), Some(name)) = (dir.parent(), dir.file_name()) else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "names no directory in a parent",
        ));
    };
    let c = |bytes: &[u8]| std::ffi::CString::new(bytes).map_err(std::io::Error::other);
    let held = hivevm_nofollow::at::open(
        libc::AT_FDCWD,
        &c(parent.as_os_str().as_bytes())?,
        hivevm_nofollow::at::DIRECTORY,
    )?;
    let st = handle::fstat(&held)?;
    let own = handle::own();
    if !(st.st_uid == 0 || st.st_uid == own) || handle::mode(&st) & 0o022 != 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!(
                "{} is writable by another account than root and this one, which could \
                 replace what is in it",
                parent.display()
            ),
        ));
    }
    Ok((held, c(name.as_bytes())?))
}

#[cfg(target_os = "macos")]
pub(super) fn agents_file() -> PathBuf {
    Path::new("/Library/LaunchDaemons").join(format!("{}.plist", agents_service_name()))
}

/// The `UserName` of a plist as `service-manager` writes it: XML, the key followed by its string.
/// No plist parser is linked for this. The job's dictionary holds no other `UserName` key, because
/// the Client sets no environment.
#[cfg(any(target_os = "macos", test))]
pub(super) fn plist_account(plist: &str) -> Option<String> {
    let (_, after) = plist.split_once("<key>UserName</key>")?;
    let value = after.trim_start().strip_prefix("<string>")?;
    let (value, _) = value.split_once("</string>")?;
    let value = xml_text(value);
    (!value.is_empty()).then_some(value)
}

/// The strings of the `ProgramArguments` array of a plist as `service-manager` writes it: XML,
/// the key followed by its array. No plist parser is linked for this.
#[cfg(any(target_os = "macos", test))]
pub(super) fn plist_arguments(plist: &str) -> Vec<String> {
    let Some((_, after)) = plist.split_once("<key>ProgramArguments</key>") else {
        return Vec::new();
    };
    let Some(array) = after.trim_start().strip_prefix("<array>") else {
        return Vec::new();
    };
    let array = array
        .split_once("</array>")
        .map_or(array, |(inside, _)| inside);
    array
        .split("<string>")
        .skip(1)
        .filter_map(|item| item.split_once("</string>"))
        .map(|(value, _)| xml_text(value))
        .collect()
}

/// The text of an XML string element, its five predefined entities resolved.
#[cfg(any(target_os = "macos", test))]
pub(super) fn xml_text(value: &str) -> String {
    value
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

#[cfg(target_os = "macos")]
pub(super) fn user_registered_arguments() -> Result<Option<Vec<String>>, String> {
    let Some(home) = std::env::home_dir() else {
        return Ok(None);
    };
    read_arguments(
        &home
            .join("Library/LaunchAgents")
            .join(format!("{}.plist", service_name())),
        plist_arguments,
    )
}

#[cfg(target_os = "macos")]
pub(super) fn held(label: &ServiceLabel) -> Result<bool, String> {
    launchd_loaded(&label.to_qualified_name())
}

/// The process `launchctl print` shows the job with: its own `pid = ` line, one tab deep.
#[cfg(any(target_os = "macos", test))]
pub(super) fn launchd_pid(print: &str) -> Option<u32> {
    print.lines().find_map(|line| {
        line.strip_prefix("\tpid = ")
            .and_then(|pid| pid.trim().parse::<u32>().ok())
    })
}

/// The process the service manager runs as the second service
/// (CLT-service-accounts-sysusers-network
/// §19): launchd the job's `pid`, read from `launchctl print`, whose output launchd does not
/// promise as an interface. `None` where launchd holds no such job (`launchctl` exits 113, "Could
/// not find service"), or holds it without a process.
///
/// # Errors
/// Returns an error if `launchctl` cannot be run, or fails otherwise.
#[cfg(target_os = "macos")]
pub fn agents_process() -> Result<Option<u32>, String> {
    use std::process::Stdio;
    let output = std::process::Command::new("launchctl")
        .arg("print")
        .arg(format!("system/{}", agents_label().to_qualified_name()))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run launchctl: {e}"))?;
    /// What `launchctl` exits with for a service it does not know.
    const NOT_FOUND: i32 = 113;
    match output.status.code() {
        Some(0) => Ok(launchd_pid(&String::from_utf8_lossy(&output.stdout))),
        Some(NOT_FOUND) => Ok(None),
        _ => Err(format!(
            "launchctl print system/{} failed ({}): launchd was not asked",
            agents_label().to_qualified_name(),
            output.status
        )),
    }
}

/// Whether a plist is registered `Disabled`.
#[cfg(any(target_os = "macos", test))]
pub(super) fn plist_disabled(plist: &str) -> bool {
    plist
        .split_once("<key>Disabled</key>")
        .is_some_and(|(_, after)| after.trim_start().starts_with("<true/>"))
}

/// What `label` is doing, as launchd reports it: running where it holds the job with a process,
/// stopped where it holds it without one or not at all.
///
/// # Errors
/// Returns an error if `launchctl` cannot be run.
#[cfg(target_os = "macos")]
pub(super) fn activity(label: &ServiceLabel) -> Result<Activity, String> {
    use std::process::Stdio;
    let output = std::process::Command::new("launchctl")
        .arg("print")
        .arg(format!("system/{}", label.to_qualified_name()))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run launchctl: {e}"))?;
    Ok(
        if output.status.success()
            && launchd_pid(&String::from_utf8_lossy(&output.stdout)).is_some()
        {
            Activity::Running
        } else {
            Activity::Stopped
        },
    )
}

/// Loads a job launchd holds no more from its plist, where that plist is not registered
/// `Disabled`: `RunAtLoad` starts it, and `launchctl start` knows only a job launchd holds. Returns
/// whether it did; a plist registered `Disabled` is left to `service-manager`'s start, which
/// clears the key and loads it.
///
/// # Errors
/// Returns why launchd could not be asked, the plist read, or the job loaded.
#[cfg(target_os = "macos")]
pub(super) fn load_removed_job(level: ServiceLevel, label: &ServiceLabel) -> Result<bool, String> {
    use std::process::Stdio;
    let name = label.to_qualified_name();
    if level != ServiceLevel::System || launchd_loaded(&name)? {
        return Ok(false);
    }
    let plist = Path::new("/Library/LaunchDaemons").join(format!("{name}.plist"));
    let text = match std::fs::read_to_string(&plist) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("cannot read {}: {e}", plist.display())),
    };
    if plist_disabled(&text) {
        return Ok(false);
    }
    let status = std::process::Command::new("launchctl")
        .arg("load")
        .arg(&plist)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("cannot run launchctl: {e}"))?;
    if status.success() {
        Ok(true)
    } else {
        Err(format!(
            "cannot load {}: `launchctl load` failed",
            plist.display()
        ))
    }
}

/// Stops and deregisters a launchd job, and waits until launchd holds it no more
/// (CLT-service-accounts-sysusers-network §16).
///
/// A failed stop is passed over only where launchd holds no such job — one registered `Disabled`
/// and never started is not loaded, and `launchctl stop` does not know it; a loaded job that
/// could not be stopped is reported. `service-manager` passes over what `launchctl remove`
/// answers, and the job ends asynchronously, so its absence afterwards is what says it was
/// removed: it is waited for `within`, and a job launchd still holds then is reported.
///
/// # Errors
/// Returns an error if a loaded job cannot be stopped, the manager cannot uninstall it, launchd
/// cannot be asked, or launchd still holds it after `within`.
#[cfg(any(target_os = "macos", test))]
pub(super) fn remove_launchd_job(
    manager: &dyn ServiceManager,
    label: ServiceLabel,
    loaded: &mut dyn FnMut() -> Result<bool, String>,
    within: std::time::Duration,
) -> Result<(), String> {
    if let Err(e) = manager.stop(service_manager::ServiceStopCtx {
        label: label.clone(),
    }) {
        if loaded()? {
            return Err(format!("cannot stop the second service: {e}"));
        }
    }
    let name = label.to_qualified_name();
    manager
        .uninstall(ServiceUninstallCtx { label })
        .map_err(|e| format!("cannot uninstall the second service: {e}"))?;
    let until = std::time::Instant::now() + within;
    while loaded()? {
        if std::time::Instant::now() >= until {
            return Err(format!(
                "launchd still holds {name} {}s after its removal (`launchctl print \
                 system/{name}`)",
                within.as_secs()
            ));
        }
        // timed: launchd tells no one when it drops a job, so its state is polled until the bound.
        std::thread::sleep(LAUNCHD_POLL);
    }
    Ok(())
}

/// Whether launchd holds the job `label` in the system domain: `launchctl print system/<label>`
/// succeeds for a loaded job, running or not, and fails for one it does not know.
///
/// # Errors
/// Returns an error if `launchctl` cannot be run.
#[cfg(target_os = "macos")]
pub(super) fn launchd_loaded(label: &str) -> Result<bool, String> {
    use std::process::Stdio;
    std::process::Command::new("launchctl")
        .arg("print")
        .arg(format!("system/{label}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .map_err(|e| format!("cannot run launchctl: {e}"))
}

/// Removes the second service's socket — a link at its name as a link — and then its directory,
/// which `service install` made for it on macOS. Both go by their names in held directories, the
/// directory's parent held as [`socket_parent`] holds it, so no link is followed to them. A
/// directory the process account left anything else in stays, and is named.
///
/// # Errors
/// Returns what was left in place, and why.
#[cfg(all(unix, any(target_os = "macos", test)))]
pub(super) fn remove_socket_dir(socket: &Path) -> Result<(), String> {
    use std::os::fd::AsRawFd as _;
    use std::os::unix::ffi::OsStrExt as _;
    let Some(dir) = socket.parent() else {
        return Ok(());
    };
    let left =
        |path: &Path, e: std::io::Error| format!("{} was left in place: {e}", path.display());
    let gone = |result: std::io::Result<()>| match result {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    };
    let (parent, name) = socket_parent(dir).map_err(|e| left(socket, e))?;
    let held = match hivevm_nofollow::at::open(
        parent.as_raw_fd(),
        &name,
        hivevm_nofollow::at::DIRECTORY,
    ) {
        Ok(held) => held,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(left(socket, e.into())),
    };
    let file = socket
        .file_name()
        .map(|file| std::ffi::CString::new(file.as_bytes()))
        .transpose()
        .map_err(|e| left(socket, std::io::Error::other(e)))?
        .ok_or_else(|| left(socket, std::io::Error::other("names no file")))?;
    // unlinkat(2) follows no link at the name; only an empty directory is removed.
    gone(hivevm_nofollow::at::unlink(held.as_raw_fd(), &file).map_err(Into::into))
        .map_err(|e| left(socket, e))?;
    gone(hivevm_nofollow::at::rmdir(parent.as_raw_fd(), &name).map_err(Into::into))
        .map_err(|e| left(dir, e))
}

#[cfg(target_os = "macos")]
pub(super) fn default_base(level: ServiceLevel) -> Result<PathBuf, String> {
    match level {
        ServiceLevel::System => Ok(PathBuf::from("/Library/Application Support")),
        ServiceLevel::User => std::env::var_os("HOME")
            .map(|home| Path::new(&home).join("Library/Application Support"))
            .ok_or_else(|| "HOME is not set".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::manager::tests::Recording;

    /// launchd's default exit timeout, which the second service's plist keeps, outlasts the time
    /// the service takes to stop what it started: the grace its programs have to end, and the
    /// drain of their output after it. A stop ends them through the service, not through launchd.
    /// Not on Windows, which has no second service's channel to read the grace from.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn launchds_default_exit_timeout_outlasts_the_second_services_stop() {
        use crate::supervisor::channel::{CLOSE_GRACE, OUTPUT_DRAIN};
        assert_eq!(LAUNCHD_EXIT_TIMEOUT, std::time::Duration::from_secs(20));
        assert!(CLOSE_GRACE + OUTPUT_DRAIN < LAUNCHD_EXIT_TIMEOUT);
    }

    /// A re-registration reads the process account back from the plist as `service-manager`
    /// writes it — through the `plist` crate, which escapes what XML must — and as its `start`
    /// rewrites it without `Disabled`: a name with markup in it comes back as it was given.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn the_process_account_is_read_back_from_the_plist_service_manager_writes() {
        use plist::{Dictionary, Value};
        for account in ["_opamp-fleet-agents", "_a&b<c>'d"] {
            let mut keep_alive = Dictionary::new();
            keep_alive.insert("SuccessfulExit".to_string(), Value::Boolean(false));
            let mut dict = Dictionary::new();
            dict.insert("Label".to_string(), Value::String(agents_service_name()));
            dict.insert(
                "ProgramArguments".to_string(),
                Value::Array(vec![Value::String("/opt/a&b/supervisor".to_string())]),
            );
            dict.insert("KeepAlive".to_string(), Value::Dictionary(keep_alive));
            dict.insert("UserName".to_string(), Value::String(account.to_string()));
            dict.insert("RunAtLoad".to_string(), Value::Boolean(true));
            dict.insert("Disabled".to_string(), Value::Boolean(true));
            let mut plist = Value::Dictionary(dict);
            for _ in ["installed", "started"] {
                let mut xml = Vec::new();
                plist.to_writer_xml(&mut xml).expect("xml");
                let xml = String::from_utf8(xml).expect("utf-8");
                assert_eq!(plist_account(&xml).as_deref(), Some(account), "{xml}");
                if let Value::Dictionary(dict) = &mut plist {
                    dict.remove("Disabled");
                }
            }
        }
    }

    /// The directory of the socket is the process account's, `0750`: it alone writes there, and
    /// the Client's account reaches the socket through its group. One already there is taken and
    /// given the same; a link at its name is not followed. Run unprivileged, the test's own
    /// account and group stand in for the process account's.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn the_sockets_directory_is_the_process_accounts() {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
        let dir = tempfile::tempdir().expect("tempdir");
        let socket_dir_path = dir.path().join("opamp-fleet-agents");
        // SAFETY: geteuid(2) and getegid(2) cannot fail and touch no memory.
        let (uid, gid) = unsafe { (libc::geteuid(), libc::getegid()) };
        socket_dir(&socket_dir_path, uid, gid).expect("created");
        let meta = std::fs::metadata(&socket_dir_path).expect("metadata");
        assert_eq!(
            (meta.mode() & 0o7777, meta.uid(), meta.gid()),
            (0o750, uid, gid)
        );
        std::fs::set_permissions(&socket_dir_path, std::fs::Permissions::from_mode(0o777))
            .expect("chmod");
        socket_dir(&socket_dir_path, uid, gid).expect("taken");
        assert_eq!(
            std::fs::metadata(&socket_dir_path)
                .expect("metadata")
                .mode()
                & 0o7777,
            0o750
        );
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).expect("mkdir");
        std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o755))
            .expect("chmod");
        let linked = dir.path().join("linked");
        std::os::unix::fs::symlink(&elsewhere, &linked).expect("a link");
        assert!(socket_dir(&linked, uid, gid).is_err());
        assert_eq!(
            std::fs::metadata(&elsewhere).expect("metadata").mode() & 0o7777,
            0o755,
            "the link's target is left as it was"
        );
    }

    /// The removal of a launchd job passes over a failed stop only where launchd holds no such
    /// job, and holds the removal done only once launchd holds it no more, waiting for that a
    /// while. `Recording` refuses to stop the Client's label, which stands for a job that cannot
    /// be stopped; the second service's it stops.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn a_launchd_job_is_removed_only_once_launchd_holds_it_no_more() {
        let within = std::time::Duration::from_secs(5);
        let answers = |answers: Vec<bool>| {
            let mut answers = answers.into_iter();
            move || Ok(answers.next().expect("asked once more than expected"))
        };
        let client = label().to_string();
        let agents = agents_label().to_string();

        remove_launchd_job(
            &Recording,
            label(),
            &mut answers(vec![false, false]),
            within,
        )
        .expect("never loaded: nothing to stop");
        assert_eq!(
            Recording::asked(),
            vec![format!("stop {client}"), format!("uninstall {client}")]
        );

        let refused = remove_launchd_job(&Recording, label(), &mut answers(vec![true]), within)
            .expect_err("loaded, and not stopped");
        assert!(
            refused.contains("cannot stop the second service"),
            "{refused}"
        );
        assert_eq!(Recording::asked(), vec![format!("stop {client}")]);

        remove_launchd_job(
            &Recording,
            agents_label(),
            &mut answers(vec![true, false]),
            within,
        )
        .expect("gone after a while");
        assert_eq!(
            Recording::asked(),
            vec![format!("stop {agents}"), format!("uninstall {agents}")]
        );

        let held = remove_launchd_job(
            &Recording,
            agents_label(),
            &mut || Ok(true),
            std::time::Duration::ZERO,
        )
        .expect_err("launchd holds it still");
        assert!(
            held.contains("launchd still holds opamp-fleet-agents"),
            "{held}"
        );
        let _ = Recording::asked();

        let unasked = remove_launchd_job(
            &Recording,
            label(),
            &mut || Err("cannot run launchctl".to_string()),
            within,
        )
        .expect_err("launchd cannot be asked");
        assert_eq!(unasked, "cannot run launchctl");
        let _ = Recording::asked();
    }

    /// The socket's directory goes with the second service: the socket first — a link at its
    /// name as a link — then the directory; one the process account left anything else in stays,
    /// and is named.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn the_sockets_directory_goes_with_the_second_service() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket_dir = dir.path().join("opamp-fleet-agents");
        let socket = socket_dir.join("agents.sock");
        std::fs::create_dir(&socket_dir).expect("mkdir");
        let listener = std::os::unix::net::UnixListener::bind(&socket).expect("bind");
        remove_socket_dir(&socket).expect("removed");
        assert!(!socket_dir.exists());
        drop(listener);
        remove_socket_dir(&socket).expect("nothing left to remove");

        std::fs::create_dir(&socket_dir).expect("mkdir");
        let elsewhere = dir.path().join("elsewhere");
        std::fs::write(&elsewhere, b"x").expect("write");
        std::os::unix::fs::symlink(&elsewhere, &socket).expect("a link");
        std::fs::write(socket_dir.join("left"), b"x").expect("write");
        let left = remove_socket_dir(&socket).expect_err("something else is there");
        assert!(left.contains(&socket_dir.display().to_string()), "{left}");
        assert!(
            !socket.exists() && elsewhere.exists(),
            "the link alone is gone"
        );
    }

    /// The socket's directory is made and removed only in a parent no other account can write: in
    /// one writable by others, where another account could swap the directory or put a link at
    /// its name, neither is done.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn the_sockets_directory_is_touched_only_in_a_parent_no_other_account_writes() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let open = dir.path().join("open");
        std::fs::create_dir(&open).expect("mkdir");
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).expect("chmod");
        let socket_dir_path = open.join("opamp-fleet-agents");
        // SAFETY: geteuid(2) and getegid(2) cannot fail and touch no memory.
        let (uid, gid) = unsafe { (libc::geteuid(), libc::getegid()) };
        assert!(socket_dir(&socket_dir_path, uid, gid).is_err());
        assert!(!socket_dir_path.exists(), "nothing made");

        std::fs::create_dir(&socket_dir_path).expect("mkdir");
        let left = remove_socket_dir(&socket_dir_path.join("agents.sock")).expect_err("refused");
        assert!(left.contains("agents.sock"), "{left}");
        assert!(socket_dir_path.exists(), "nothing removed");
    }

    /// The plist's `UserName`, in the XML `service-manager` writes.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn a_plists_user_name_is_kept() {
        let plist = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \
                     \"-//Apple//DTD PLIST 1.0//EN\" \
                     \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist \
                     version=\"1.0\">\n<dict>\n\t<key>Label</key>\n\t<string>opamp-fleet</string>\
                     \n\t<key>UserName</key>\n\t<string>_opamp&amp;fleet</string>\n</dict>\n\
                     </plist>";
        assert_eq!(plist_account(plist).as_deref(), Some("_opamp&fleet"));
        assert_eq!(
            plist_account("<dict><key>Label</key><string>x</string></dict>"),
            None
        );
    }

    /// The state directory a launchd plist carries is read from its `ProgramArguments`, in the
    /// XML `service-manager` writes.
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn a_plists_state_directory_is_read_from_its_program_arguments() {
        let plist = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">\n<dict>\
                     \n\t<key>Label</key>\n\t<string>opamp-fleet</string>\n\t\
                     <key>ProgramArguments</key>\n\t<array>\n\t\t<string>/Library/Application \
                     Support/opamp-fleet/current/supervisor</string>\n\t\t<string>run</string>\
                     \n\t\t<string>--service</string>\n\t\t<string>--config</string>\n\t\t\
                     <string>/x/supervisor.toml</string>\n\t\t<string>--state-dir</string>\n\t\t\
                     <string>/Volumes/Fleet &amp; Co/state</string>\n\t</array>\n\t\
                     <key>UserName</key>\n\t<string>--state-dir</string>\n</dict>\n</plist>";
        assert_eq!(
            plist_arguments(plist)[3..],
            [
                "--config",
                "/x/supervisor.toml",
                "--state-dir",
                "/Volumes/Fleet & Co/state"
            ]
        );
        assert!(plist_arguments("<dict></dict>").is_empty());
    }
}
