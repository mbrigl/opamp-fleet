//! The systemd backend of the service lifecycle (CLT-installed-service-and-layout): the units the
//! Client writes for itself and the second service, and what systemd is asked and reports on Linux.

use super::*;

#[cfg(all(unix, not(target_os = "macos")))]
pub(super) fn agents_socket_dir() -> PathBuf {
    PathBuf::from("/run").join(agents_service_name())
}

/// How long systemd waits for the second service to stop before it kills it (`TimeoutStopSec=`):
/// longer than the service's own grace for its programs and the drain of their output after it,
/// so a stop ends them through the service rather than through the manager.
pub const AGENTS_STOP_TIMEOUT_SECS: u32 = 30;

/// What `service-manager` is handed as the unit's text: the Client's own systemd **system** unit
/// (CLT-service-accounts-sysusers-network §7) where systemd is the native manager, and nothing —
/// the
/// crate's own rendering — for the user scope and every other manager.
pub(super) fn unit_contents(spec: &InstallSpec, systemd: bool) -> Result<Option<String>, String> {
    if !systemd || spec.level != ServiceLevel::System {
        return Ok(None);
    }
    systemd_unit(spec, spec.run_as.as_deref().unwrap_or(ROOT)).map(Some)
}

/// What every system unit carries (CLT-service-accounts-sysusers-network §8): `/sys/fs/cgroup`
/// becomes
/// read-only. It does not imply `NoNewPrivileges=`, and no supported agent writes the cgroup tree
/// itself.
pub(super) const EVERY_SYSTEM_UNIT: &[&str] = &["ProtectControlGroups=yes"];

/// What a unit that runs as root carries on top (CLT-service-accounts-sysusers-network §8). Root
/// holds
/// `CAP_SYS_ADMIN`, so none of these implies `no_new_privs` there; under any other account each one
/// would, and `sudo` and every setuid helper a Managed Process uses would stop working.
pub(super) const ROOT_UNIT: &[&str] = &[
    "ProtectKernelTunables=yes",
    "LockPersonality=yes",
    "RestrictRealtime=yes",
];

/// The systemd system unit the Client registers for `account`
/// (CLT-service-accounts-sysusers-network §7
/// and §8).
///
/// `ExecStart=` quotes the program and every argument, so any absolute path reaches the program as
/// it was given. `Restart=` and `RestartSec=` say what [`RESTART_POLICY`] says. `User=` always
/// names the account, `root` included, so the unit records what was chosen and a re-registration
/// keeps it. What an operator adds or removes goes into a drop-in under
/// `/etc/systemd/system/<PRODUCT_NAME>.service.d/`, which nothing here touches.
///
/// # Errors
/// Returns an error if a path is not UTF-8 (a unit file is text), or if the account name holds a
/// character that would change what the unit says.
pub fn systemd_unit(spec: &InstallSpec, account: &str) -> Result<String, String> {
    use std::fmt::Write as _;
    check_unit_account(account)?;
    let exec = exec_line(&spec.program, service_args(spec))?;
    let mut unit = String::new();
    let _ = writeln!(unit, "[Unit]");
    let _ = writeln!(unit, "Description={}", service_name());
    // A boot starts the Client once the network is up (CLT-service-accounts-sysusers-network §7):
    // its
    // first connections would otherwise fail into a growing backoff. The second service opens no
    // connection, so its unit waits for nothing.
    let _ = writeln!(unit, "Wants=network-online.target");
    let _ = writeln!(unit, "After=network-online.target");
    // The second service is started first (CLT-service-accounts-sysusers-network §17): `After=`
    // orders
    // both, and `Wants=` pulls it in at boot and on every start of the Client. Not `Requires=`: a
    // second service that fails, or is stopped on its own, leaves the Client running — it still
    // reports to the Server, its Supervisors report that their programs do not start, and it
    // reaches the service again once the manager has restarted it.
    if spec.agents.is_some() {
        let agents = agents_service_name();
        let _ = writeln!(unit, "Wants={agents}.service");
        let _ = writeln!(unit, "After={agents}.service");
    }
    let _ = writeln!(unit);
    let _ = writeln!(unit, "[Service]");
    let _ = writeln!(unit, "ExecStart={exec}");
    let _ = writeln!(unit, "Restart=on-failure");
    let _ = writeln!(unit, "RestartSec={RESTART_DELAY_SECS}");
    let _ = writeln!(unit, "User={account}");
    let tier: &[&str] = if account == ROOT { ROOT_UNIT } else { &[] };
    for directive in EVERY_SYSTEM_UNIT.iter().chain(tier) {
        let _ = writeln!(unit, "{directive}");
    }
    let _ = writeln!(unit);
    let _ = writeln!(unit, "[Install]");
    let _ = writeln!(unit, "WantedBy=multi-user.target");
    Ok(unit)
}

/// The second service's systemd system unit (CLT-service-accounts-sysusers-network §17): the same
/// program as the Client's, under the process account, with the directives
/// CLT-service-accounts-sysusers-network §8 sets for that account.
///
/// `RuntimeDirectory=` is where its socket lives: systemd creates it for the process account at
/// every start, `0750`, so only that account and its group — the Client's account is in it
/// (CLT-service-accounts-sysusers-network §21) — reach the socket, and removes it at the stop.
/// `TimeoutStopSec=` outlasts the service's own stop of its programs.
///
/// # Errors
/// Returns an error if a path is not UTF-8, or if the account name holds a character that would
/// change what the unit says.
pub fn agents_unit(spec: &InstallSpec, agents: &Agents) -> Result<String, String> {
    use std::fmt::Write as _;
    check_unit_account(&agents.account)?;
    let exec = exec_line(&spec.program, agents_args(agents))?;
    let name = agents_service_name();
    let mut unit = String::new();
    let _ = writeln!(unit, "[Unit]");
    let _ = writeln!(unit, "Description={name}");
    let _ = writeln!(unit);
    let _ = writeln!(unit, "[Service]");
    let _ = writeln!(unit, "ExecStart={exec}");
    let _ = writeln!(unit, "Restart=on-failure");
    let _ = writeln!(unit, "RestartSec={RESTART_DELAY_SECS}");
    let _ = writeln!(unit, "User={}", agents.account);
    let _ = writeln!(unit, "RuntimeDirectory={name}");
    let _ = writeln!(unit, "RuntimeDirectoryMode=0750");
    let _ = writeln!(unit, "TimeoutStopSec={AGENTS_STOP_TIMEOUT_SECS}");
    // Never root (CLT-service-accounts-sysusers-network §16), so never the root tier.
    for directive in EVERY_SYSTEM_UNIT {
        let _ = writeln!(unit, "{directive}");
    }
    let _ = writeln!(unit);
    let _ = writeln!(unit, "[Install]");
    let _ = writeln!(unit, "WantedBy=multi-user.target");
    Ok(unit)
}

/// `ExecStart=`'s value: the program and every argument, each quoted by [`exec_word`].
pub(super) fn exec_line(program: &std::path::Path, args: Vec<OsString>) -> Result<String, String> {
    let mut exec = vec![exec_word(program.as_os_str())?];
    for arg in args {
        exec.push(exec_word(&arg)?);
    }
    Ok(exec.join(" "))
}

/// One word of `ExecStart=`, in double quotes: `\` and `"` are escaped, a control character is
/// written as a C escape, `%` as `%%` (no specifier) and `$` as `$$` (no variable).
pub(super) fn exec_word(word: &std::ffi::OsStr) -> Result<String, String> {
    use std::fmt::Write as _;
    let text = word
        .to_str()
        .ok_or_else(|| format!("{} is not UTF-8, which a unit file must be", word.display()))?;
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for c in text.chars() {
        match c {
            '\\' => quoted.push_str("\\\\"),
            '"' => quoted.push_str("\\\""),
            '%' => quoted.push_str("%%"),
            '$' => quoted.push_str("$$"),
            '\n' => quoted.push_str("\\n"),
            '\t' => quoted.push_str("\\t"),
            c if c.is_control() => {
                let mut bytes = [0; 4];
                for byte in c.encode_utf8(&mut bytes).bytes() {
                    let _ = write!(quoted, "\\x{byte:02x}");
                }
            }
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    Ok(quoted)
}

/// The file the second service's registration is: its unit, or its plist.
#[cfg(target_os = "linux")]
pub(super) fn agents_file() -> PathBuf {
    service_manager::systemd_global_dir_path().join(format!("{}.service", agents_service_name()))
}

/// The last `User=` of a unit's `[Service]` section; an empty one resets it, as systemd reads it.
#[cfg(any(target_os = "linux", test))]
pub(super) fn unit_account(unit: &str) -> Option<String> {
    let mut section = "";
    let mut account = None;
    for line in unit.lines().map(str::trim) {
        if line.starts_with('[') {
            section = line;
        } else if section == "[Service]" {
            if let Some(value) = line.strip_prefix("User=") {
                let value = value.trim();
                account = (!value.is_empty()).then(|| value.to_string());
            }
        }
    }
    account
}

/// The words of the last `ExecStart=` of a unit's `[Service]` section, as [`systemd_unit`] writes
/// them: each in double quotes with [`exec_word`]'s escapes. An unquoted word ends at whitespace,
/// as `service-manager`'s own rendering writes it.
#[cfg(any(target_os = "linux", test))]
pub(super) fn unit_arguments(unit: &str) -> Vec<String> {
    let mut section = "";
    let mut line = None;
    for text in unit.lines().map(str::trim) {
        if text.starts_with('[') {
            section = text;
        } else if section == "[Service]" {
            if let Some(value) = text.strip_prefix("ExecStart=") {
                line = Some(value);
            }
        }
    }
    let Some(line) = line else {
        return Vec::new();
    };
    let mut words = Vec::new();
    let mut chars = line.chars().peekable();
    loop {
        while chars.next_if(|c| c.is_whitespace()).is_some() {}
        let Some(first) = chars.next() else {
            return words;
        };
        // Bytes, because a `\x` escape writes one byte of a character's UTF-8 encoding.
        let mut word = Vec::new();
        let push = |word: &mut Vec<u8>, c: char| {
            word.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        };
        let quoted = first == '"';
        if !quoted {
            push(&mut word, first);
        }
        while let Some(c) = chars.next() {
            match c {
                '"' if quoted => break,
                c if !quoted && c.is_whitespace() => break,
                '\\' => match chars.next() {
                    Some('n') => word.push(b'\n'),
                    Some('t') => word.push(b'\t'),
                    Some('x') => {
                        let hex: String = chars.by_ref().take(2).collect();
                        if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                            word.push(byte);
                        }
                    }
                    Some(other) => push(&mut word, other),
                    None => {}
                },
                '%' | '$' if chars.peek() == Some(&c) => {
                    chars.next();
                    push(&mut word, c);
                }
                c => push(&mut word, c),
            }
        }
        words.push(String::from_utf8_lossy(&word).into_owned());
    }
}

#[cfg(target_os = "linux")]
pub(super) fn user_registered_arguments() -> Result<Option<Vec<String>>, String> {
    let dir = service_manager::systemd_user_dir_path()
        .map_err(|e| format!("cannot find the user's systemd directory: {e}"))?;
    read_arguments(
        &dir.join(format!("{}.service", service_name())),
        unit_arguments,
    )
}

/// Whether the manager holds `label` though it runs no process for it: a launchd job loaded and
/// waiting. systemd's stop of a stopped unit has nothing to end.
#[cfg(target_os = "linux")]
#[allow(clippy::unnecessary_wraps)]
pub(super) fn held(_: &ServiceLabel) -> Result<bool, String> {
    Ok(false)
}

/// What a service is doing, as systemd reports it: `active` and `reloading` run, `activating`
/// starts, `deactivating` stops, and anything else — `inactive`, `failed`, a unit it does not
/// know — is stopped.
#[cfg(any(target_os = "linux", test))]
pub(super) fn systemd_activity(state: &str) -> Activity {
    match state {
        "active" | "reloading" | "refreshing" => Activity::Running,
        "activating" => Activity::Starting,
        "deactivating" => Activity::Stopping,
        _ => Activity::Stopped,
    }
}

/// The process `systemctl show --property=MainPID --value` names: none where it says `0`.
#[cfg(any(target_os = "linux", test))]
pub(super) fn systemd_main_pid(show: &str) -> Option<u32> {
    show.trim().parse::<u32>().ok().filter(|pid| *pid != 0)
}

/// The process the service manager runs as the second service
/// (CLT-service-accounts-sysusers-network
/// §19): systemd the unit's `MainPID`, through its system bus. `None` where it runs none.
///
/// # Errors
/// Returns why systemd could not be asked.
#[cfg(target_os = "linux")]
pub fn agents_process() -> Result<Option<u32>, String> {
    use std::process::Stdio;
    let unit = format!("{}.service", agents_label().to_qualified_name());
    let output = std::process::Command::new("systemctl")
        .args(["show", "--property=MainPID", "--value"])
        .arg(&unit)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run systemctl: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "systemctl show {unit} failed ({}): systemd was not asked",
            output.status
        ));
    }
    Ok(systemd_main_pid(&String::from_utf8_lossy(&output.stdout)))
}

/// What `label` is doing, as systemd reports it.
///
/// # Errors
/// Returns an error if `systemctl` cannot be run.
#[cfg(target_os = "linux")]
pub(super) fn activity(label: &ServiceLabel) -> Result<Activity, String> {
    use std::process::Stdio;
    let output = std::process::Command::new("systemctl")
        .arg("is-active")
        .arg(format!("{}.service", label.to_qualified_name()))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run systemctl: {e}"))?;
    Ok(systemd_activity(
        String::from_utf8_lossy(&output.stdout).trim(),
    ))
}

#[cfg(target_os = "linux")]
pub(super) fn default_base(level: ServiceLevel) -> Result<PathBuf, String> {
    match level {
        ServiceLevel::System => Ok(PathBuf::from("/var/lib")),
        ServiceLevel::User => std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".local/share")))
            .ok_or_else(|| "neither XDG_DATA_HOME nor HOME is set".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::manager::tests::system_spec;
    #[cfg(unix)]
    use crate::service::manager::tests::{agents, with_agents};

    /// The directive name of each line of `unit` that sets one.
    fn directives(unit: &str) -> Vec<&str> {
        unit.lines()
            .filter_map(|line| line.split_once('=').map(|(key, _)| key.trim()))
            .collect()
    }

    /// The unit the Client writes holds what `service-manager` rendered before, in the Client's own
    /// text: the product's name as `Description`, a quoted `ExecStart` with the marker and absolute
    /// paths, the restart policy, the account, and the target.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn the_system_unit_is_the_clients_own_text() {
        let unit = systemd_unit(&system_spec("/opt/opamp-fleet"), "opamp-fleet").expect("unit");
        let lines: Vec<&str> = unit.lines().collect();
        assert_eq!(lines[0], "[Unit]");
        assert!(lines.contains(&"Description=opamp-fleet"), "{unit}");
        assert!(lines.contains(&"[Service]"), "{unit}");
        assert!(
            lines.contains(
                &"ExecStart=\"/opt/opamp-fleet/current/supervisor\" \"run\" \"--service\" \
                  \"--config\" \"/var/lib/opamp-fleet/supervisor.toml\" \"--state-dir\" \
                  \"/var/lib/opamp-fleet/state\""
            ),
            "{unit}"
        );
        assert!(lines.contains(&"Restart=on-failure"), "{unit}");
        assert!(lines.contains(&"RestartSec=5"), "{unit}");
        assert!(lines.contains(&"User=opamp-fleet"), "{unit}");
        assert!(lines.contains(&"[Install]"), "{unit}");
        assert!(lines.contains(&"WantedBy=multi-user.target"), "{unit}");
        let service = unit.find("[Service]").expect("service section");
        let install = unit.find("[Install]").expect("install section");
        assert!(service < unit.find("ExecStart=").expect("exec") && install > service);
    }

    /// systemd splits `ExecStart=` at spaces and expands `%` and `$`, so a root holding any of them
    /// named the wrong program or the wrong file. Quoted and escaped, it reaches the program as it
    /// was given.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn exec_start_survives_spaces_percent_and_dollar() {
        let unit =
            systemd_unit(&system_spec("/srv/my fleet/100%/$HOME"), "opamp-fleet").expect("unit");
        let exec = unit
            .lines()
            .find(|l| l.starts_with("ExecStart="))
            .expect("ExecStart");
        assert!(
            exec.starts_with("ExecStart=\"/srv/my fleet/100%%/$$HOME/current/supervisor\" \"run\""),
            "{exec}"
        );
        assert_eq!(
            exec_word(std::ffi::OsStr::new(r#"a\b"c"#)).expect("utf-8"),
            r#""a\\b\"c""#
        );
        assert_eq!(
            exec_word(std::ffi::OsStr::new("a\nb")).expect("utf-8"),
            "\"a\\nb\"",
            "a newline must not end the directive"
        );
    }

    /// Under an account, the unit sets nothing that implies `no_new_privs`, because that would
    /// break `sudo` and every setuid helper the agents use; it carries `ProtectControlGroups=`.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn an_account_unit_sets_nothing_that_implies_no_new_privs() {
        let unit = systemd_unit(&system_spec("/opt/opamp-fleet"), "opamp-fleet").expect("unit");
        let set = directives(&unit);
        assert!(
            unit.lines().any(|l| l == "ProtectControlGroups=yes"),
            "{unit}"
        );
        for implies in [
            "NoNewPrivileges",
            "ProtectKernelTunables",
            "ProtectKernelModules",
            "ProtectKernelLogs",
            "ProtectClock",
            "ProtectHostname",
            "PrivateDevices",
            "RestrictAddressFamilies",
            "LockPersonality",
            "RestrictRealtime",
            "RestrictSUIDSGID",
            "RestrictNamespaces",
            "MemoryDenyWriteExecute",
            "SystemCallFilter",
            "SystemCallArchitectures",
            "DynamicUser",
        ] {
            assert!(!set.contains(&implies), "{implies} in {unit}");
        }
    }

    /// Under root the three directives that would imply `no_new_privs` for an account imply
    /// nothing, and the unit carries them.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn a_root_unit_carries_the_root_tier() {
        let unit = systemd_unit(&system_spec("/opt/opamp-fleet"), "root").expect("unit");
        for directive in [
            "User=root",
            "ProtectControlGroups=yes",
            "ProtectKernelTunables=yes",
            "LockPersonality=yes",
            "RestrictRealtime=yes",
        ] {
            assert!(
                unit.lines().any(|l| l == directive),
                "{directive} in {unit}"
            );
        }
    }

    /// No unit, under any account, carries a directive that takes from a supported agent what it
    /// needs: writing the system for a package install, `/home` for a log receiver, a socket under
    /// `/tmp`, or root's capabilities.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn no_unit_carries_what_breaks_a_supported_agent() {
        for account in ["root", "opamp-fleet"] {
            let unit = systemd_unit(&system_spec("/opt/opamp-fleet"), account).expect("unit");
            let set = directives(&unit);
            for breaks in [
                "ProtectSystem",
                "ProtectHome",
                "PrivateTmp",
                "CapabilityBoundingSet",
                "NoNewPrivileges",
                "RestrictSUIDSGID",
                "ProtectProc",
            ] {
                assert!(!set.contains(&breaks), "{breaks} under {account}: {unit}");
            }
        }
        assert!(
            systemd_unit(
                &system_spec("/opt/opamp-fleet"),
                "evil\nExecStartPre=/bin/sh"
            )
            .is_err(),
            "an account name cannot add a directive"
        );
    }

    /// The Client writes the systemd **system** unit only; the user scope and every other manager
    /// keep `service-manager`'s rendering.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn a_user_unit_is_left_to_service_manager() {
        let mut spec = system_spec("/opt/opamp-fleet");
        assert!(unit_contents(&spec, true).expect("system").is_some());
        assert_eq!(unit_contents(&spec, false).expect("not systemd"), None);
        spec.level = ServiceLevel::User;
        spec.run_as = None;
        assert_eq!(unit_contents(&spec, true).expect("user"), None);
        spec.level = ServiceLevel::System;
        let unit = unit_contents(&spec, true)
            .expect("no account")
            .expect("unit");
        assert!(
            unit.lines().any(|l| l == "User=root"),
            "a system unit always names its account: {unit}"
        );
    }

    /// The second service runs the same program under the process account, as `run --agents`
    /// serving the Client's uid, with its socket in a runtime directory only the account and its
    /// group reach, and the directives CLT-service-accounts-sysusers-network §8 gives a unit that
    /// is
    /// not root. Not on Windows, which registers no second service: the socket is a Unix path, and
    /// a Windows build joins it with its own separator.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn the_second_services_unit_runs_the_program_under_the_process_account() {
        let unit = agents_unit(&with_agents(), &agents()).expect("unit");
        let lines: Vec<&str> = unit.lines().collect();
        for line in [
            "[Unit]",
            "Description=opamp-fleet-agents",
            "[Service]",
            "ExecStart=\"/opt/opamp-fleet/current/supervisor\" \"run\" \"--agents\" \
             \"/run/opamp-fleet-agents/agents.sock\" \"--client-uid\" \"998\"",
            "Restart=on-failure",
            "RestartSec=5",
            "User=opamp-fleet-agents",
            "RuntimeDirectory=opamp-fleet-agents",
            "RuntimeDirectoryMode=0750",
            "ProtectControlGroups=yes",
            "[Install]",
            "WantedBy=multi-user.target",
        ] {
            assert!(lines.contains(&line), "{line} in {unit}");
        }
        let set = directives(&unit);
        for absent in [
            "NoNewPrivileges",
            "ProtectKernelTunables",
            "LockPersonality",
            "RestrictRealtime",
            "ProtectSystem",
            "ProtectHome",
            "PrivateTmp",
            "Wants",
            "After",
        ] {
            assert!(!set.contains(&absent), "{absent} in {unit}");
        }
        let mut evil = agents();
        evil.account = "evil\nExecStartPre=/bin/sh".to_string();
        assert!(
            agents_unit(&with_agents(), &evil).is_err(),
            "an account name cannot add a directive"
        );
    }

    /// A re-registration keeps the process account the second service's unit names: what the
    /// Client writes there, it reads back.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn the_second_services_account_is_read_back_from_its_unit() {
        let unit = agents_unit(&with_agents(), &agents()).expect("unit");
        assert_eq!(unit_account(&unit).as_deref(), Some("opamp-fleet-agents"));
    }

    /// systemd waits longer for the second service to stop than the service gives its programs,
    /// so a stop ends them through the service.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn the_second_service_stops_before_systemd_kills_it() {
        use crate::supervisor::channel::{CLOSE_GRACE, OUTPUT_DRAIN};
        let unit = agents_unit(&with_agents(), &agents()).expect("unit");
        assert!(
            unit.lines()
                .any(|l| l == format!("TimeoutStopSec={AGENTS_STOP_TIMEOUT_SECS}")),
            "{unit}"
        );
        assert!(
            std::time::Duration::from_secs(u64::from(AGENTS_STOP_TIMEOUT_SECS))
                > CLOSE_GRACE + OUTPUT_DRAIN
        );
    }

    /// The Client's unit waits for the network at boot, with or without a process account, and the
    /// second service's unit waits for nothing.
    /// Not on Windows, for the reason the second service's own unit is not.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn the_clients_unit_waits_for_the_network_and_the_second_does_not() {
        for spec in [system_spec("/opt/opamp-fleet"), with_agents()] {
            let unit = systemd_unit(&spec, "opamp-fleet").expect("unit");
            let header = &unit[..unit.find("[Service]").expect("service section")];
            for line in ["Wants=network-online.target", "After=network-online.target"] {
                assert!(header.lines().any(|l| l == line), "{line} in {unit}");
            }
        }
        let second = agents_unit(&with_agents(), &agents()).expect("unit");
        assert!(!second.contains("network-online"), "{second}");
    }

    /// Where a process account is registered, the Client's unit wants the second service and starts
    /// after it, and its command line names the socket and the process account's uid; the CLI
    /// takes both lines as written.
    /// Not on Windows, for the reason the second service's own unit is not.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[cfg(unix)]
    #[test]
    fn the_clients_unit_names_the_second_service() {
        let unit = systemd_unit(&with_agents(), "opamp-fleet").expect("unit");
        let header = &unit[..unit.find("[Service]").expect("service section")];
        assert!(
            header
                .lines()
                .any(|l| l == "Wants=opamp-fleet-agents.service"),
            "{unit}"
        );
        assert!(
            header
                .lines()
                .any(|l| l == "After=opamp-fleet-agents.service"),
            "{unit}"
        );
        assert!(
            unit.contains(
                "\"--agents-socket\" \"/run/opamp-fleet-agents/agents.sock\" \"--process-uid\" \
                 \"997\""
            ),
            "{unit}"
        );
        let plain = systemd_unit(&system_spec("/opt/opamp-fleet"), "opamp-fleet").expect("unit");
        assert!(!plain.contains("agents"), "{plain}");

        let words = |args: Vec<OsString>| {
            std::iter::once(OsString::from("supervisor"))
                .chain(args)
                .collect::<Vec<_>>()
        };
        let client = crate::cli::parse_from(words(service_args(&with_agents())))
            .expect("the Client's line parses");
        let Some(crate::cli::Command::Run(run)) = client.cli.command else {
            panic!("run");
        };
        assert_eq!(run.agents_socket, Some(agents().socket));
        assert_eq!(run.process_uid, Some(997));
        let second = crate::cli::parse_from(words(agents_args(&agents())))
            .expect("the second service's line parses");
        let Some(crate::cli::Command::Run(run)) = second.cli.command else {
            panic!("run");
        };
        assert_eq!(run.agents, Some(agents().socket));
        assert_eq!(run.client_uid, Some(998));
    }

    /// A re-registration reads the account from the unit the Client wrote: the last `User=` in
    /// `[Service]`, as systemd reads it.
    /// Verifies: CLT-service-accounts-sysusers-network
    #[test]
    fn the_units_account_is_its_last_service_user() {
        let unit = "[Unit]\nDescription=opamp-fleet\n\n[Service]\nExecStart=/x\n\
                    User=otelcol-contrib\n\n[Install]\nWantedBy=multi-user.target\n";
        assert_eq!(unit_account(unit).as_deref(), Some("otelcol-contrib"));
        assert_eq!(
            unit_account("[Service]\nUser=a\nUser=b\n").as_deref(),
            Some("b")
        );
        assert_eq!(unit_account("[Service]\nUser=a\nUser=\n"), None);
        assert_eq!(
            unit_account("[Unit]\nUser=a\n[Service]\nExecStart=/x\n"),
            None
        );
        assert_eq!(
            unit_account(&systemd_unit(&system_spec("/opt/opamp-fleet"), "root").expect("unit"))
                .as_deref(),
            Some("root"),
            "what the Client writes, it reads back"
        );
    }

    /// The state directory a systemd unit carries is read back from `ExecStart=` exactly as
    /// [`systemd_unit`] wrote it, whatever characters its path holds — and from an unquoted line as
    /// `service-manager`'s own rendering writes one.
    /// Verifies: CLT-installed-service-and-layout
    #[test]
    fn a_units_state_directory_is_read_back_from_its_exec_start() {
        let mut spec = system_spec("/opt/opamp-fleet");
        spec.state_dir = PathBuf::from("/srv/fleet state/100%\"$HOME\"\\\u{7}é");
        let unit = systemd_unit(&spec, "opamp-fleet").expect("unit");
        let words: Vec<PathBuf> = unit_arguments(&unit).iter().map(PathBuf::from).collect();
        assert_eq!(words.last(), Some(&spec.state_dir));
        assert_eq!(words[words.len() - 2], PathBuf::from("--state-dir"));

        let rendered = "[Unit]\nDescription=x\n\n[Service]\nExecStart=/opt/x/current/supervisor \
                        run --service --config /var/lib/x/supervisor.toml --state-dir \
                        /var/lib/x/state\nRestart=on-failure\n";
        assert_eq!(
            unit_arguments(rendered)[3..],
            [
                "--config",
                "/var/lib/x/supervisor.toml",
                "--state-dir",
                "/var/lib/x/state"
            ]
        );
    }

    /// A registration on disk is read back to the state directory and the configuration the Client
    /// wrote into it, and a host with no registration offers none.
    /// Verifies: CLT-installed-service-and-layout
    #[cfg(unix)]
    #[test]
    fn a_registration_on_disk_offers_the_state_directory_it_was_written_with() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("opamp-fleet.service");
        let mut spec = system_spec("/opt/opamp-fleet");
        spec.state_dir = PathBuf::from("/srv/fleet/state");
        std::fs::write(&file, systemd_unit(&spec, "opamp-fleet").expect("unit")).expect("write");
        let arguments = read_arguments(&file, unit_arguments).expect("read");
        assert_eq!(
            arguments.clone().and_then(state_dir_of),
            Some(spec.state_dir)
        );
        assert_eq!(
            arguments.and_then(|arguments| absolute_after(arguments, "--config")),
            Some(spec.config_path)
        );
        assert_eq!(
            read_arguments(&dir.path().join("absent.service"), unit_arguments).expect("read"),
            None
        );
    }

    /// One level under the platform's base, named after the product — no `client` level asserting a
    /// name the file contradicts, and no level holding the constant `default`
    /// (CLT-installed-service-and-layout).
    /// Verifies: CLT-installed-service-and-layout
    #[cfg(target_os = "linux")]
    #[test]
    fn the_default_root_is_one_level_named_after_the_product() {
        let root = default_root(ServiceLevel::System).expect("system root");
        assert_eq!(root, PathBuf::from("/var/lib/opamp-fleet"));
        let user = default_root(ServiceLevel::User).expect("user root");
        assert!(user.ends_with("opamp-fleet"));
        assert!(
            !root.to_string_lossy().contains("/client/"),
            "the component level is gone"
        );
        assert!(
            !root.to_string_lossy().contains("default"),
            "the instance level is gone"
        );
    }

    /// CLT-installed-service-and-layout §12: a system service's binary must not live under
    /// `/var/lib` — SELinux's `var_lib_t` is no entrypoint type, and the service would fail its
    /// first start with `status=203/EXEC` on every enforcing host. The executable layout defaults
    /// to `/opt`; the data root stays under `/var/lib`, so an upgrade re-registers and moves no
    /// state. User scope has no such constraint and keeps one root for both.
    /// Verifies: CLT-installed-service-and-layout
    #[cfg(target_os = "linux")]
    #[test]
    fn the_linux_system_layout_executes_from_opt() {
        let layout = default_layout_root(ServiceLevel::System).expect("layout root");
        assert_eq!(layout, PathBuf::from("/opt/opamp-fleet"));
        assert_ne!(
            layout,
            default_root(ServiceLevel::System).expect("data root"),
            "the split is the fix: data stays in /var/lib, the binary executes from /opt"
        );
        assert_eq!(
            default_layout_root(ServiceLevel::User).expect("user layout"),
            default_root(ServiceLevel::User).expect("user data"),
            "a user service runs in the user's own domain — one root for both"
        );
    }
}
