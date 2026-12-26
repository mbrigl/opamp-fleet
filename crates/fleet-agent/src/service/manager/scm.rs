//! The Windows SCM backend of the service lifecycle (CLT-installed-service-and-layout): what the
//! SCM is asked and reports, its command line, and the machine `Path` entry of a system install
//! (CLT-install-uninstall-scripts).

use super::*;

#[cfg(windows)]
#[must_use]
pub fn agents_socket() -> PathBuf {
    PathBuf::from(format!(r"\\.\pipe\{}", agents_service_name()))
}

/// The binary path name — the whole command line — the SCM holds for this service, or `None`
/// where no such service is registered.
#[cfg(windows)]
pub(super) fn scm_command_line() -> Result<Option<String>, String> {
    use windows_service::service::ServiceAccess;
    use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
    /// `ERROR_SERVICE_DOES_NOT_EXIST`.
    const NO_SUCH_SERVICE: i32 = 1060;
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .map_err(|e| format!("cannot reach the service control manager: {e}"))?;
    let service = match manager.open_service(service_name(), ServiceAccess::QUERY_CONFIG) {
        Ok(service) => service,
        Err(windows_service::Error::Winapi(e)) if e.raw_os_error() == Some(NO_SUCH_SERVICE) => {
            return Ok(None)
        }
        Err(e) => return Err(format!("cannot open the service {}: {e}", service_name())),
    };
    let config = service
        .query_config()
        .map_err(|e| format!("cannot read the registration of {}: {e}", service_name()))?;
    Ok(Some(config.executable_path.to_string_lossy().into_owned()))
}

/// The arguments of a Windows command line as the C runtime splits it (`CommandLineToArgvW`):
/// whitespace separates outside double quotes, `2n` backslashes before a quote are `n` and the
/// quote toggles quoting, `2n+1` are `n` and a literal quote, and backslashes before anything else
/// stand as they are. `service-manager` quotes the binary path name by exactly these rules.
#[cfg(any(windows, test))]
pub(super) fn command_line_arguments(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                let mut slashes = 1;
                while chars.next_if_eq(&'\\').is_some() {
                    slashes += 1;
                }
                in_word = true;
                if chars.peek() == Some(&'"') {
                    word.extend(std::iter::repeat_n('\\', slashes / 2));
                    if slashes % 2 == 1 {
                        chars.next();
                        word.push('"');
                    }
                } else {
                    word.extend(std::iter::repeat_n('\\', slashes));
                }
            }
            '"' => {
                in_word = true;
                quoted = !quoted;
            }
            c if c.is_whitespace() && !quoted => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            c => {
                in_word = true;
                word.push(c);
            }
        }
    }
    if in_word {
        words.push(word);
    }
    words
}

/// The `Path` entry a system registration put in place: the directory of the registered program,
/// where that is the layout's `current` (CLT-install-uninstall-scripts). `None` where no
/// registration exists, and where it names another program.
///
/// # Errors
/// Returns why the registration cannot be read.
#[cfg(windows)]
pub(super) fn registered_path_entry(level: ServiceLevel) -> Result<Option<PathBuf>, String> {
    let Some(arguments) = registered_arguments(level)? else {
        return Ok(None);
    };
    let Some(program) = arguments.into_iter().next().map(PathBuf::from) else {
        return Ok(None);
    };
    Ok(program
        .parent()
        .filter(|dir| dir.is_absolute() && dir.file_name() == Some(std::ffi::OsStr::new("current")))
        .map(Path::to_path_buf))
}

/// The machine `Path`, read and written as one value (CLT-install-uninstall-scripts).
#[cfg(any(windows, test))]
pub trait MachinePath {
    /// The value as stored.
    ///
    /// # Errors
    /// Returns why it cannot be read.
    fn read(&self) -> Result<String, String>;
    /// Replaces the value with `value`.
    ///
    /// # Errors
    /// Returns why it cannot be written.
    fn write(&self, value: &str) -> Result<(), String>;
}

/// Adds `entry` to the machine `Path` where no entry equals it
/// (CLT-install-uninstall-scripts §20).
/// Returns a warning that names the entry where the change failed, and never fails itself: the
/// service is registered all the same.
#[cfg(any(windows, test))]
#[must_use]
pub fn add_path_entry(path: &dyn MachinePath, entry: &Path) -> Option<String> {
    change_path(path, entry, path_with_entry).err().map(|e| {
        format!(
            "{} was not added to the machine Path: {e}. The service is registered; add the entry \
             by hand to run supervisor by name",
            entry.display()
        )
    })
}

/// Removes every entry of the machine `Path` that equals `entry`, and nothing else
/// (CLT-install-uninstall-scripts §21).
/// Returns a warning that names the entry where the change failed, and never fails itself.
#[cfg(any(windows, test))]
#[must_use]
pub fn remove_path_entry(path: &dyn MachinePath, entry: &Path) -> Option<String> {
    change_path(path, entry, path_without_entry).err().map(|e| {
        format!(
            "{} was not removed from the machine Path: {e}. Remove the entry by hand",
            entry.display()
        )
    })
}

/// Reads the machine `Path`, and writes what `change` makes of it, where that differs.
#[cfg(any(windows, test))]
pub(super) fn change_path(
    path: &dyn MachinePath,
    entry: &Path,
    change: fn(&str, &str) -> Option<String>,
) -> Result<(), String> {
    let entry = entry
        .to_str()
        .ok_or_else(|| "the entry is no Unicode text".to_string())?;
    match change(&path.read()?, entry) {
        Some(value) => path.write(&value),
        None => Ok(()),
    }
}

/// `path` with `entry` appended; `None` where an entry equals it already. An entry that holds a
/// `;` is written in double quotes.
#[cfg(any(windows, test))]
pub(super) fn path_with_entry(path: &str, entry: &str) -> Option<String> {
    if path_segments(path)
        .iter()
        .any(|segment| same_path_entry(segment, entry))
    {
        return None;
    }
    let entry = if entry.contains(';') {
        format!("\"{entry}\"")
    } else {
        entry.to_string()
    };
    Some(if path.is_empty() || path.ends_with(';') {
        format!("{path}{entry}")
    } else {
        format!("{path};{entry}")
    })
}

/// `path` without each entry that equals `entry`, every other entry as it stood, empty ones
/// among them; `None` where no entry equals it.
#[cfg(any(windows, test))]
pub(super) fn path_without_entry(path: &str, entry: &str) -> Option<String> {
    let segments = path_segments(path);
    let kept: Vec<&str> = segments
        .iter()
        .copied()
        .filter(|segment| !same_path_entry(segment, entry))
        .collect();
    (kept.len() != segments.len()).then(|| kept.join(";"))
}

/// The entries of a `Path` value, each as written: split at each `;` outside double quotes.
#[cfg(any(windows, test))]
pub(super) fn path_segments(path: &str) -> Vec<&str> {
    let mut segments = Vec::new();
    let mut start = 0;
    let mut quoted = false;
    for (at, c) in path.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => {
                segments.push(&path[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    segments.push(&path[start..]);
    segments
}

/// Whether the `Path` entry `segment` names the directory `entry`: compared without regard to
/// case, without its double quotes, and without trailing backslashes. An empty entry names none.
#[cfg(any(windows, test))]
pub(super) fn same_path_entry(segment: &str, entry: &str) -> bool {
    let key = |text: &str| {
        text.replace('"', "")
            .trim_end_matches(['\\', '/'])
            .to_uppercase()
    };
    let entry = key(entry);
    !entry.is_empty() && key(segment) == entry
}

/// The SCM keeps no service of a user.
#[cfg(windows)]
#[allow(clippy::unnecessary_wraps)]
pub(super) fn user_registered_arguments() -> Result<Option<Vec<String>>, String> {
    Ok(None)
}

/// Stops the Client, then the second service, and waits until each has stopped and its process has
/// ended — the second service's programs with it (CLT-service-accounts-sysusers-network §19) — so
/// that
/// nothing runs under an account whose rights an install is about to change or take away, or a
/// registration it is about to rewrite. Returns which ran.
///
/// # Errors
/// Returns why one could not be stopped, or that one had not ended within the bound of a stop,
/// with what this stopped; that is started again, and nothing is changed.
#[cfg(windows)]
pub fn halt_for_change(level: ServiceLevel) -> Result<Halted, HaltError> {
    halt_with(
        &mut |label| {
            crate::service::windows_config::stop_and_wait(&label.to_qualified_name(), STOPPING)
        },
        &mut |label| {
            manager(level)?
                .start(ServiceStartCtx {
                    label: label.clone(),
                })
                .map_err(|e| format!("cannot start {label}: {e}"))
        },
    )
}

/// The process the service manager runs as the second service
/// (CLT-service-accounts-sysusers-network
/// §19): the SCM the service's process id (`QueryServiceStatusEx`). `None` where it runs none.
///
/// # Errors
/// Returns why the SCM could not be asked.
#[cfg(windows)]
pub fn agents_process() -> Result<Option<u32>, String> {
    crate::service::windows_config::service_process(&agents_service_name())
}

/// Which of the two services run now — running, starting, or stopping, which a stop already under
/// way found running — as the SCM reports it, before anything stops them: what a stop for a change
/// will have to start again.
///
/// # Errors
/// Returns why the SCM cannot be asked.
#[cfg(windows)]
pub fn running() -> Result<Halted, String> {
    runs_as(|activity| activity != Activity::Stopped)
}

/// Which of the two services run on, settled — running or paused, not starting or stopping — as
/// the SCM reports it after a stop for a change failed: one still stopping counts as stopped, and
/// one still starting as not yet run again, both to be started again by a resume that waits them
/// out.
///
/// # Errors
/// Returns why the SCM cannot be asked.
#[cfg(windows)]
pub fn running_on() -> Result<Halted, String> {
    runs_as(|activity| activity == Activity::Running)
}

#[cfg(windows)]
pub(super) fn runs_as(runs: fn(Activity) -> bool) -> Result<Halted, String> {
    let asked = |label: ServiceLabel| {
        crate::service::windows_config::activity(&label.to_qualified_name()).map(runs)
    };
    Ok(Halted {
        client: asked(label())?,
        agents: asked(agents_label())?,
    })
}

/// Stops the Client and the second service for their deregistration, and waits for each as
/// [`halt_for_change`] does — but starts nothing again where one cannot be stopped: they are going.
///
/// # Errors
/// Returns why each that could not be stopped was not, after trying both.
#[cfg(windows)]
pub fn halt_for_removal() -> Result<(), String> {
    halt_for_removal_with(&mut |label| {
        crate::service::windows_config::stop_and_wait(&label.to_qualified_name(), STOPPING)
    })
}

/// How the two services stand now, for a message: each running or stopped, as far as the SCM can
/// say.
#[cfg(windows)]
#[must_use]
pub fn describe_activity() -> String {
    let say = |label: ServiceLabel, which: &str| match crate::service::windows_config::activity(
        &label.to_qualified_name(),
    ) {
        Ok(Activity::Stopped) => format!("{which} is stopped"),
        Ok(Activity::Stopping) => format!("{which} is stopping"),
        Ok(Activity::Starting | Activity::Running) => format!("{which} runs"),
        Err(e) => format!("what {which} does is not known ({e})"),
    };
    format!(
        "{}, and {}",
        say(label(), "the Client"),
        say(agents_label(), "the second service")
    )
}

/// Starts again what a stop for a change stopped, once the change has succeeded ([`resumed`]).
///
/// # Errors
/// Returns why a service could not be started, or that one still starting or stopping did not
/// settle in time.
#[cfg(windows)]
pub fn resume(level: ServiceLevel, halted: Halted) -> Result<(), String> {
    resume_with(
        &resumed(halted, agents_registered(level), PULLED_IN),
        &mut |label| crate::service::windows_config::activity(&label.to_qualified_name()),
        &mut |label| {
            manager(level)?
                .start(ServiceStartCtx {
                    label: label.clone(),
                })
                .map_err(|e| e.to_string())
        },
        STOPPING,
    )
}

#[cfg(windows)]
pub(super) fn default_base(level: ServiceLevel) -> Result<PathBuf, String> {
    let var = match level {
        ServiceLevel::System => "ProgramData",
        ServiceLevel::User => "LOCALAPPDATA",
    };
    std::env::var_os(var)
        .map(PathBuf::from)
        .ok_or_else(|| format!("{var} is not set"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    use crate::service::manager::tests::{agents, system_spec};

    /// On Windows the second service is the SCM's `<PRODUCT_NAME>-agents` on the pipe
    /// `\\.\pipe\<PRODUCT_NAME>-agents`: its command line names the pipe and the SID of the
    /// Client's account it serves, the Client's names the pipe and the process account's SID, and
    /// both are registered through the same `service-manager` call as on the other platforms,
    /// the logon account set afterwards (CLT-service-accounts-sysusers-network §6 and §17).
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(windows)]
    #[test]
    fn on_windows_both_command_lines_name_the_pipe_and_a_sid() {
        assert_eq!(
            agents_socket(),
            PathBuf::from(format!(r"\\.\pipe\{PRODUCT_NAME}-agents"))
        );
        let spec = InstallSpec {
            agents: Some(agents()),
            ..system_spec(r"C:\ProgramData\opamp-fleet")
        };
        let pipe = agents_socket().into_os_string();
        let client = service_args(&spec);
        assert_eq!(
            client[client.len() - 4..],
            [
                OsString::from("--agents-socket"),
                pipe.clone(),
                OsString::from("--process-sid"),
                OsString::from("S-1-5-80-1-2-3-4-5"),
            ]
        );
        assert_eq!(
            agents_args(&agents()),
            [
                OsString::from("run"),
                OsString::from("--agents"),
                pipe,
                OsString::from("--client-sid"),
                OsString::from("S-1-5-80-6-7-8-9-10"),
            ]
        );
        let ctx = agents_install_ctx(&spec, &agents(), false).expect("ctx");
        assert_eq!((ctx.label, ctx.contents), (agents_label(), None));
        assert_eq!(ctx.restart_policy, RESTART_POLICY);
        assert!(agents_display_name().starts_with(PRODUCT_TITLE));
        assert_ne!(AGENTS_WINDOWS_DESCRIPTION, WINDOWS_DESCRIPTION);
    }

    /// The state directory the SCM's binary path name carries is read with the C runtime's
    /// splitting rules, by which `service-manager` quotes it: a path with spaces, a trailing
    /// backslash and an embedded quote come back as written.
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn a_windows_command_lines_state_directory_is_split_as_the_runtime_splits_it() {
        let line = r#"C:\ProgramData\opamp-fleet\current\supervisor.exe run --service --config "C:\Program Files\x\supervisor.toml" --state-dir "D:\fleet state\\""#;
        assert_eq!(
            command_line_arguments(line),
            [
                r"C:\ProgramData\opamp-fleet\current\supervisor.exe",
                "run",
                "--service",
                "--config",
                r"C:\Program Files\x\supervisor.toml",
                "--state-dir",
                r"D:\fleet state\",
            ]
        );
        assert_eq!(
            command_line_arguments(r#"a "b\"c" d\\e"#),
            ["a", "b\"c", r"d\\e"]
        );
    }

    /// The machine `Path` as a string the tests read and write, and refuse to write when asked.
    struct FakePath {
        value: std::cell::RefCell<String>,
        writes: std::cell::Cell<usize>,
        refuse: bool,
    }

    impl FakePath {
        fn holding(value: &str) -> FakePath {
            FakePath {
                value: std::cell::RefCell::new(value.to_string()),
                writes: std::cell::Cell::new(0),
                refuse: false,
            }
        }
    }

    impl MachinePath for FakePath {
        fn read(&self) -> Result<String, String> {
            Ok(self.value.borrow().clone())
        }

        fn write(&self, value: &str) -> Result<(), String> {
            if self.refuse {
                return Err("access is denied".to_string());
            }
            self.writes.set(self.writes.get() + 1);
            *self.value.borrow_mut() = value.to_string();
            Ok(())
        }
    }

    const CURRENT: &str = r"C:\ProgramData\opamp-fleet\current";

    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn the_path_gains_current_once() {
        let entry = Path::new(CURRENT);
        let path = FakePath::holding(r"%SystemRoot%\system32;C:\Tools\");
        assert_eq!(add_path_entry(&path, entry), None);
        assert_eq!(
            *path.value.borrow(),
            format!(r"%SystemRoot%\system32;C:\Tools\;{CURRENT}")
        );
        assert_eq!(add_path_entry(&path, entry), None);
        assert_eq!(path.writes.get(), 1, "a second install adds nothing");

        // An entry already there, in another case, quoted or with a trailing backslash.
        for present in [
            r"C:\PROGRAMDATA\OPAMP-FLEET\CURRENT",
            r"C:\ProgramData\opamp-fleet\current\",
            r#""C:\ProgramData\opamp-fleet\current""#,
        ] {
            assert_eq!(
                path_with_entry(&format!(r"C:\a;{present};C:\b"), CURRENT),
                None
            );
        }
        // A trailing or a lone separator gains no empty entry.
        assert_eq!(path_with_entry("", CURRENT), Some(CURRENT.to_string()));
        assert_eq!(
            path_with_entry(r"C:\a;", CURRENT),
            Some(format!(r"C:\a;{CURRENT}"))
        );
        // A quoted `;` stays inside its entry, and an entry with one is quoted.
        assert_eq!(
            path_with_entry(r#""C:\x;y";C:\a"#, r"C:\x;y"),
            None,
            "the quoted entry is the same directory"
        );
        assert_eq!(
            path_with_entry(r"C:\a", r"C:\x;y\current"),
            Some(r#"C:\a;"C:\x;y\current""#.to_string())
        );
    }

    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn the_uninstall_removes_only_its_own_path_entry() {
        let entry = Path::new(CURRENT);
        let path = FakePath::holding(
            &[
                r"C:\a",
                CURRENT,
                "",
                r#""C:\x;y""#,
                r"c:\programdata\opamp-fleet\CURRENT\",
                r"C:\ProgramData\opamp-fleet\current2",
                r"C:\b",
            ]
            .join(";"),
        );
        assert_eq!(remove_path_entry(&path, entry), None);
        assert_eq!(
            *path.value.borrow(),
            r#"C:\a;;"C:\x;y";C:\ProgramData\opamp-fleet\current2;C:\b"#,
            "every equal entry goes, every other one stays as it was"
        );
        assert_eq!(remove_path_entry(&path, entry), None);
        assert_eq!(path.writes.get(), 1, "nothing to remove writes nothing");

        assert_eq!(
            path_without_entry(&format!("{CURRENT};C:\\a"), CURRENT),
            Some(r"C:\a".to_string())
        );
        assert_eq!(
            path_without_entry(&format!("C:\\a;{CURRENT};"), CURRENT),
            Some(r"C:\a;".to_string())
        );
        assert_eq!(
            path_without_entry(&format!(r#""{CURRENT}""#), CURRENT),
            Some(String::new())
        );
    }

    /// Verifies: CLT-install-uninstall-scripts
    #[test]
    fn a_failed_path_change_is_a_warning() {
        let entry = Path::new(CURRENT);
        let path = FakePath {
            refuse: true,
            ..FakePath::holding(r"C:\a")
        };
        let warning = add_path_entry(&path, entry).expect("a warning");
        assert!(warning.contains(CURRENT), "{warning}");
        assert!(warning.contains("access is denied"), "{warning}");
        assert!(warning.contains("registered"), "{warning}");

        let path = FakePath {
            refuse: true,
            ..FakePath::holding(&format!(r"C:\a;{CURRENT}"))
        };
        let warning = remove_path_entry(&path, entry).expect("a warning");
        assert!(warning.contains(CURRENT), "{warning}");
        assert_eq!(*path.value.borrow(), format!(r"C:\a;{CURRENT}"));
    }
}
