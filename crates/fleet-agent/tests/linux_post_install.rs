//! What the Linux maintainer scripts say and do (`packaging/linux/`), read as text the way
//! `msi_exe_command.rs` reads the WiX source: the package is not built here, so the guidance the
//! post-install shows an operator is checked by `cargo test` on every platform. The pre-removal is
//! also run, on Unix, from a copy whose payload path names a stub that only records its arguments,
//! so the test touches no installed service.
//!
//! Not structural: it runs the maintainer scripts and decides what they show and do, a
//! behaviour of the packaging, not the code's structure.

use std::path::Path;

fn post_install() -> String {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/linux/postinst");
    std::fs::read_to_string(&script)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", script.display()))
}

/// The lines between each `<<'EOF'` and its `EOF`: what the script prints, not its comments.
fn printed(script: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut inside = false;
    for line in script.lines() {
        if inside {
            if line == "EOF" {
                inside = false;
            } else {
                lines.push(line);
            }
        } else if line.contains("<<'EOF'") {
            inside = true;
        }
    }
    lines
}

/// Every endpoint the post-install shows an operator is one the Client accepts at startup: the
/// startup rule (`ClientConfig::transport`, which `ClientConfig::load` applies) refuses plaintext
/// off the loopback literals, so a `ws://` or `http://localhost` example would teach a value the
/// service then refuses. A placeholder host stands in for the operator's Server.
/// Verifies: CLT-installed-service-and-layout, CLT-service-accounts-sysusers-network
#[test]
fn the_post_install_prints_no_endpoint_the_client_refuses_at_startup() {
    let script = post_install();
    let printed = printed(&script);
    assert!(!printed.is_empty(), "the post-install prints its guidance");
    for endpoint in printed
        .iter()
        .flat_map(|line| line.split_whitespace())
        .filter(|word| word.contains("://"))
    {
        let endpoint = endpoint
            .trim_matches(|c: char| c == '`' || c == '\'' || c == '"')
            .replace("<server>", "fleet.example.com");
        fleet_agent::config::ClientConfig {
            endpoint: endpoint.clone(),
            ..Default::default()
        }
        .transport()
        .unwrap_or_else(|e| panic!("the post-install prints {endpoint}, refused at startup: {e}"));
    }
}

/// The first step the post-install prints is the questionnaire, which asks for the client identity;
/// an endpoint alone is never offered as a complete step, since a Client with nothing more refuses
/// to start. The `--endpoint` it does print is the scripted form, with `--fleet-files`, where the
/// install finds the bootstrap identity it enrols with. The manual alternative names the identity,
/// `[tls] cert_file` and `key_file`, and nothing the Client does not read; a password it names is
/// a `bootstrap.p12`'s, never a credential (CLT-service-accounts-sysusers-network §9).
/// Verifies: SEC-enrolment-bootstrap-or-token, CLT-service-accounts-sysusers-network
/// Verifies: CLT-installed-service-and-layout
#[test]
fn the_post_install_steps_ask_for_the_client_identity() {
    let script = post_install();
    let printed = printed(&script);
    let first_step = printed
        .iter()
        .find(|line| line.trim_start().starts_with("opamp-fleet service install"))
        .expect("a step that writes the configuration");
    assert!(first_step.contains("--interactive"), "{first_step}");
    let text = printed.join("\n");
    let scripted = text
        .replace("\\\n", " ")
        .lines()
        .filter(|line| line.contains("--endpoint"))
        .map(str::to_string)
        .collect::<Vec<_>>();
    assert!(!scripted.is_empty(), "the scripted form is printed");
    for line in &scripted {
        assert!(
            line.contains("--fleet-files"),
            "an endpoint-only install is not offered as a step: {line}"
        );
    }
    assert!(
        text.contains("[tls]") && text.contains("cert_file") && text.contains("key_file"),
        "{text}"
    );
    let lower = text.to_lowercase();
    for absent in ["[auth]", "credential", "bearer_token"] {
        assert!(
            !lower.contains(absent),
            "the post-install names {absent}: {text}"
        );
    }
    for line in printed
        .iter()
        .filter(|l| l.to_lowercase().contains("password"))
    {
        assert!(
            line.contains("bootstrap"),
            "a password the post-install names is a bootstrap.p12's: {line}"
        );
    }
}

fn maintainer_script(name: &str) -> String {
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../packaging/linux")
        .join(name);
    std::fs::read_to_string(&script)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", script.display()))
}

/// What the script runs: the lines outside its heredocs and comments, trimmed, each `\`
/// continuation joined onto its line.
fn commands(script: &str) -> Vec<String> {
    let mut commands = Vec::new();
    let mut inside = false;
    let mut pending = String::new();
    for line in script.lines() {
        if inside {
            inside = line != "EOF";
            continue;
        }
        if line.contains("<<'EOF'") {
            inside = true;
        }
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(head) = line.strip_suffix('\\') {
            pending.push_str(head.trim_end());
            pending.push(' ');
            continue;
        }
        pending.push_str(line);
        commands.push(std::mem::take(&mut pending));
    }
    commands
}

/// The account exists before the first `service install` runs, created as a system account with
/// no password and no login shell, its home the data root.
/// Verifies: CLT-service-accounts-sysusers-network
#[test]
fn the_post_install_creates_the_account_before_it_registers() {
    let commands = commands(&post_install());
    let position = |needle: &str| {
        commands
            .iter()
            .position(|c| c.contains(needle))
            .unwrap_or_else(|| panic!("no {needle} in {commands:#?}"))
    };
    let getent = position("getent passwd opamp-fleet");
    let group = position("getent group opamp-fleet");
    let useradd = position("useradd ");
    assert!(getent < group && group < useradd, "{commands:#?}");
    let adds: Vec<&String> = commands
        .iter()
        .filter(|c| c.starts_with("useradd "))
        .collect();
    assert_eq!(
        adds,
        [
            "useradd --system --gid opamp-fleet --no-create-home --home-dir /var/lib/opamp-fleet \
             --shell /usr/sbin/nologin opamp-fleet",
            "useradd --system --user-group --no-create-home --home-dir /var/lib/opamp-fleet \
             --shell /usr/sbin/nologin opamp-fleet",
        ],
        "a lone group is joined, otherwise one is created with the account"
    );
    for (index, command) in commands.iter().enumerate() {
        if command.contains("supervisor service install") {
            assert!(index > useradd, "{command} runs before the account exists");
        }
    }
}

/// `--run-as opamp-fleet` is passed only where no unit is registered; a re-registration runs
/// `service install` without it, which keeps the account the unit names.
/// Verifies: CLT-service-accounts-sysusers-network
#[test]
fn the_post_install_names_the_account_only_where_no_unit_is_registered() {
    let commands = commands(&post_install());
    let start = commands
        .iter()
        .position(|c| c == "if [ -e /etc/systemd/system/opamp-fleet.service ]; then")
        .unwrap_or_else(|| panic!("no test for the unit in {commands:#?}"));
    assert_eq!(
        commands[start + 1..start + 5],
        [
            "/usr/libexec/opamp-fleet/supervisor service install",
            "else",
            "/usr/libexec/opamp-fleet/supervisor service install --run-as opamp-fleet",
            "fi",
        ]
    );
    let installs = commands
        .iter()
        .filter(|c| c.contains("supervisor service install"))
        .count();
    assert_eq!(installs, 2, "{commands:#?}");
}

/// The account outlives the package: no hook removes it or its group, on removal or on purge.
/// Verifies: CLT-service-accounts-sysusers-network
#[test]
fn no_maintainer_script_removes_the_account() {
    for name in ["postinst", "prerm", "postrm", "posttrans"] {
        for command in commands(&maintainer_script(name)) {
            for removes in ["userdel", "groupdel", "deluser", "delgroup"] {
                assert!(!command.contains(removes), "{name}: {command}");
            }
        }
    }
}

/// The pre-removal stops and unregisters only on a real removal: dpkg's `remove` and rpm's `0`.
/// An upgrade — dpkg's `upgrade`, `failed-upgrade` and `deconfigure`, and any rpm count above 0,
/// which says how many instances stay — falls straight through, or an `apt upgrade` or an
/// `rpm -U` beside a second instance would leave the Client stopped.
/// Verifies: CLT-service-accounts-sysusers-network
#[cfg(unix)]
#[test]
fn the_pre_removal_acts_only_on_a_real_removal() {
    use std::os::unix::fs::PermissionsExt as _;

    const PAYLOAD: &str = "/usr/libexec/opamp-fleet/supervisor";
    let original = maintainer_script("prerm");
    assert!(
        original.contains(PAYLOAD),
        "the pre-removal names the payload"
    );
    let dir = tempfile::tempdir().expect("tempdir");
    let calls = dir.path().join("calls");
    let stub = dir.path().join("supervisor");
    std::fs::write(
        &stub,
        format!("#!/bin/sh\necho \"$*\" >> '{}'\n", calls.display()),
    )
    .expect("write the stub");
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let script = dir.path().join("prerm");
    std::fs::write(
        &script,
        original.replace(PAYLOAD, &stub.display().to_string()),
    )
    .expect("write the copy");
    for (argument, removal) in [
        ("remove", true),
        ("0", true),
        ("upgrade", false),
        ("failed-upgrade", false),
        ("deconfigure", false),
        ("1", false),
        ("2", false),
    ] {
        // The stub's record shows whether the script went on past its fall-through.
        let _ = std::fs::remove_file(&calls);
        let status = std::process::Command::new("sh")
            .arg(&script)
            .arg(argument)
            .status()
            .expect("run the pre-removal");
        assert!(status.success(), "{argument}: {status}");
        let record = std::fs::read_to_string(&calls).unwrap_or_default();
        let stopped = record.lines().any(|line| line == "service stop");
        assert_eq!(
            stopped, removal,
            "{argument}: stopped the service = {stopped}\n{record}"
        );
        let unregistered = record.lines().any(|line| line == "service uninstall");
        assert_eq!(unregistered, removal, "{argument}: {record}");
    }
}

/// A removal runs `service stop`, then `service uninstall`
/// (CLT-service-accounts-sysusers-network §4), and stops nothing
/// by its unit name: the stop takes down the second service too, where a process account is
/// registered (CLT-service-accounts-sysusers-network).
/// Verifies: CLT-service-accounts-sysusers-network
#[test]
fn the_pre_removal_stops_both_services_before_it_deregisters() {
    let commands = commands(&maintainer_script("prerm"));
    let position = |needle: &str| {
        commands
            .iter()
            .position(|c| c.starts_with(needle))
            .unwrap_or_else(|| panic!("no {needle} in {commands:#?}"))
    };
    let stop = position("/usr/libexec/opamp-fleet/supervisor service stop");
    let uninstall = position("/usr/libexec/opamp-fleet/supervisor service uninstall");
    assert!(stop < uninstall, "{commands:#?}");
    assert!(
        !commands.iter().any(|c| c.contains("systemctl stop")),
        "{commands:#?}"
    );
}

/// What a copy of the post-install ran, in order, each line a command and its arguments, on a
/// `PATH` that holds only stubs. `getent` answers `account_exists`, `systemctl` reports nothing
/// running, and `systemd-sysusers` is there only where `sysusers` names its exit status. The copy
/// registers through a stub payload, and lays its link and looks for the unit under a temporary
/// directory. Returns the commands and what the copy wrote to stderr.
#[cfg(unix)]
fn run_post_install(sysusers: Option<u8>, account_exists: bool) -> (Vec<String>, String) {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().expect("tempdir");
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).expect("bin");
    let calls = dir.path().join("calls");
    let stub = |name: &str, status: u8| {
        let path = bin.join(name);
        std::fs::write(
            &path,
            format!(
                "#!/bin/sh\necho \"{name} $*\" >> '{}'\nexit {status}\n",
                calls.display()
            ),
        )
        .expect("write a stub");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    };
    stub("getent", if account_exists { 0 } else { 2 });
    stub("useradd", 0);
    stub("systemctl", 3);
    stub("supervisor", 0);
    if let Some(status) = sysusers {
        stub("systemd-sysusers", status);
    }
    for tool in ["cat", "ln"] {
        let real = ["/bin", "/usr/bin"]
            .iter()
            .map(|d| Path::new(d).join(tool))
            .find(|p| p.exists())
            .unwrap_or_else(|| panic!("no {tool} on this host"));
        std::os::unix::fs::symlink(real, bin.join(tool)).expect("link a tool");
    }
    let script = dir.path().join("postinst");
    std::fs::write(
        &script,
        post_install()
            .replace(
                "/usr/libexec/opamp-fleet/supervisor",
                &bin.join("supervisor").display().to_string(),
            )
            .replace(
                "/etc/systemd/system/opamp-fleet.service",
                &dir.path().join("unit").display().to_string(),
            )
            .replace(
                "/usr/bin/opamp-fleet",
                &dir.path().join("link").display().to_string(),
            ),
    )
    .expect("write the copy");
    let out = std::process::Command::new("/bin/sh")
        .arg(&script)
        .arg("configure")
        .env_clear()
        .env("PATH", &bin)
        .output()
        .expect("run the post-install");
    let record = std::fs::read_to_string(&calls).unwrap_or_default();
    assert!(
        out.status.success(),
        "{}\n{}\n{record}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    (
        record.lines().map(str::to_string).collect(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Where `systemd-sysusers` is present, the post-install applies the packaged entry before it
/// checks for the account, so the check finds the account and `useradd` never runs.
/// Verifies: CLT-service-accounts-sysusers-network
#[cfg(unix)]
#[test]
fn the_post_install_runs_sysusers_on_the_packaged_entry_where_present() {
    let (calls, _) = run_post_install(Some(0), true);
    let position = |prefix: &str| {
        calls
            .iter()
            .position(|c| c.starts_with(prefix))
            .unwrap_or_else(|| panic!("no {prefix} in {calls:#?}"))
    };
    let sysusers = position("systemd-sysusers ");
    assert_eq!(
        calls[sysusers],
        "systemd-sysusers /usr/lib/sysusers.d/opamp-fleet.conf"
    );
    assert!(
        sysusers < position("getent passwd opamp-fleet"),
        "{calls:#?}"
    );
    assert!(
        sysusers < position("supervisor service install"),
        "{calls:#?}"
    );
    assert!(
        !calls.iter().any(|c| c.starts_with("useradd")),
        "{calls:#?}"
    );
}

/// Without `systemd-sysusers`, the post-install creates the account with `useradd` as before, and
/// a first registration names it.
/// Verifies: CLT-service-accounts-sysusers-network
#[cfg(unix)]
#[test]
fn the_post_install_falls_back_to_useradd_without_sysusers() {
    let (calls, _) = run_post_install(None, false);
    assert!(!calls.iter().any(|c| c.contains("sysusers")), "{calls:#?}");
    let useradd = calls
        .iter()
        .position(|c| {
            c == "useradd --system --user-group --no-create-home --home-dir /var/lib/opamp-fleet \
                  --shell /usr/sbin/nologin opamp-fleet"
        })
        .unwrap_or_else(|| panic!("no useradd in {calls:#?}"));
    let install = calls
        .iter()
        .position(|c| c == "supervisor service install --run-as opamp-fleet")
        .unwrap_or_else(|| panic!("no first registration in {calls:#?}"));
    assert!(useradd < install, "{calls:#?}");
}

/// A `systemd-sysusers` that fails does not abort the post-install: it warns on stderr, and the
/// account is created with `useradd` before the first registration, as without it.
/// Verifies: CLT-service-accounts-sysusers-network
#[cfg(unix)]
#[test]
fn a_failing_sysusers_warns_and_falls_back_to_useradd() {
    let (calls, stderr) = run_post_install(Some(1), false);
    let position = |wanted: &str| {
        calls
            .iter()
            .position(|c| c.starts_with(wanted))
            .unwrap_or_else(|| panic!("no {wanted} in {calls:#?}"))
    };
    let sysusers = position("systemd-sysusers ");
    let useradd = position("useradd --system --user-group");
    let install = position("supervisor service install --run-as opamp-fleet");
    assert!(sysusers < useradd && useradd < install, "{calls:#?}");
    assert!(
        stderr.contains("warning: systemd-sysusers failed; falling back to useradd"),
        "{stderr}"
    );
}

/// The `.deb` and the `.rpm` both carry the account's declaration at
/// `/usr/lib/sysusers.d/opamp-fleet.conf`, from the file the post-install applies, and that file
/// declares the account `useradd` would create.
/// Verifies: CLT-service-accounts-sysusers-network
#[test]
fn the_packages_ship_the_sysusers_entry() {
    const SOURCE: &str = "../../packaging/linux/sysusers.conf";
    const DEST: &str = "usr/lib/sysusers.d/opamp-fleet.conf";
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let manifest: toml::Table = std::fs::read_to_string(&manifest)
        .expect("read the manifest")
        .parse()
        .expect("parse the manifest");
    let metadata = &manifest["package"]["metadata"];
    let deb = metadata["deb"]["assets"].as_array().expect("deb assets");
    assert!(
        deb.iter().any(|asset| {
            asset.as_array().is_some_and(|a| {
                a.iter().map(toml::Value::as_str).collect::<Vec<_>>()
                    == [Some(SOURCE), Some(DEST), Some("644")]
            })
        }),
        "{deb:#?}"
    );
    let rpm = metadata["generate-rpm"]["assets"]
        .as_array()
        .expect("rpm assets");
    assert!(
        rpm.iter().any(|asset| {
            asset.get("source").and_then(toml::Value::as_str) == Some(SOURCE)
                && asset.get("dest").and_then(toml::Value::as_str) == Some(&format!("/{DEST}"))
                && asset.get("mode").and_then(toml::Value::as_str) == Some("644")
        }),
        "{rpm:#?}"
    );
    let entry = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(SOURCE))
        .expect("read the entry");
    let lines: Vec<&str> = entry
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .collect();
    assert_eq!(
        lines,
        ["u opamp-fleet - - /var/lib/opamp-fleet /usr/sbin/nologin"]
    );
    assert!(post_install().contains(&format!("systemd-sysusers /{DEST}")));
}
