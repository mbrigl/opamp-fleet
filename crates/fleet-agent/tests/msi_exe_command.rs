//! The MSI's custom-action command lines, parsed the way Windows will parse them
//! (`packaging/windows/supervisor.wxs`, CLT-installed-service-and-layout,
//! CLT-service-accounts-sysusers-network).
//!
//! A guard on the hazard CLT-installed-service-and-layout §12 rules out.
//!
//! `[INSTALLFOLDER]` always resolves with a trailing backslash, and the C runtime that builds a
//! process's argv treats a backslash before a quote as an escaped, literal quote — so
//! `--root &quot;[INSTALLFOLDER]&quot;` would not end the argument at the closing quote. The root
//! would swallow the rest of the command line, `service install` would stage into an impossible
//! path, and every MSI install would die with error 1722 ("A program run as part of the setup did
//! not finish as expected").
//!
//! The MSI passes no root at all: `Program Files` holds the payload and the layout goes under
//! `%ProgramData%`, so no directory property reaches a command line. That is the stronger fix — a
//! doubled backslash is one edit away from being undoubled, while an argument that is not there
//! cannot be mis-split. Both facts are asserted below, because the day someone adds `--root` here,
//! they bring error 1722 with it.
//!
//! This test formats each ExeCommand the way msiexec does, splits it under the CRT's documented
//! rules, and feeds the result to the real CLI parser — pure string handling, so the Windows
//! failure is caught on every platform.
//!
//! Not structural: it decides what Windows makes of the MSI's command lines, a behaviour
//! of the packaging, not the code's structure.

use std::collections::BTreeMap;
use std::path::Path;

use fleet_agent::cli::{self, Command, ServiceAction};

/// A realistic resolution of `ProgramFiles64Folder\opamp-fleet`: a space in the path, and — the
/// whole point — the trailing backslash every Windows Installer directory property carries. Still
/// substituted below even though no command line names it any more, so that a reintroduced
/// `--root` would be parsed under the conditions that broke it.
const INSTALLFOLDER: &str = r"C:\Program Files\opamp-fleet\";
const ENDPOINT: &str = "wss://fleet.example.com/v1/opamp";
/// A `FLEETFILES` as an operator types it: a space, and a trailing backslash, which before a
/// closing quote the C runtime reads as a literal quote (CLT-install-uninstall-scripts §11).
const FLEETFILES: &str = r"C:\ProgramData\fleet files\";
const BOOTSTRAPPASSWORDFILE: &str = r"C:\ProgramData\fleet files\bootstrap.pass";
/// The custom actions that run `service install`, one per set of flags.
const REGISTER_ACTIONS: [&str; 4] = [
    "RegisterServiceWithEndpoint",
    "RegisterServiceWithFleetFiles",
    "RegisterServiceWithFleetFilesAndPassword",
    "RegisterService",
];
const PROGRAM: &str = r"C:\Program Files\opamp-fleet\supervisor.exe";
/// The flags of the proxy's properties, each set in the execute sequence where its property is
/// (CLT-proxy-tunnel-in-fleet-transport §10).
const PROXY_FLAGS: [&str; 4] = [
    "PROXYFLAG",
    "NOPROXYFLAG",
    "PROXYUSERNAMEFLAG",
    "PROXYPASSWORDFILEFLAG",
];

/// Split a command line into arguments by the C runtime's rules ("Parsing C++ command-line
/// arguments"): whitespace separates arguments outside quotes; 2n backslashes before a quote
/// become n backslashes and the quote opens/closes; 2n+1 backslashes before a quote become n
/// backslashes and a literal quote; backslashes not before a quote are literal.
fn split_as_crt(line: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut arg = String::new();
    let mut in_arg = false;
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                in_arg = true;
                let mut n = 1;
                while chars.peek() == Some(&'\\') {
                    chars.next();
                    n += 1;
                }
                if chars.peek() == Some(&'"') {
                    arg.push_str(&"\\".repeat(n / 2));
                    if n % 2 == 1 {
                        chars.next();
                        arg.push('"');
                    }
                    // n even: the quote stays for the next iteration and opens/closes there.
                } else {
                    arg.push_str(&"\\".repeat(n));
                }
            }
            '"' => {
                in_arg = true;
                if in_quotes && chars.peek() == Some(&'"') {
                    chars.next();
                    arg.push('"');
                } else {
                    in_quotes = !in_quotes;
                }
            }
            ' ' | '\t' if !in_quotes => {
                if in_arg {
                    args.push(std::mem::take(&mut arg));
                    in_arg = false;
                }
            }
            _ => {
                in_arg = true;
                arg.push(c);
            }
        }
    }
    if in_arg {
        args.push(arg);
    }
    args
}

/// The splitter against the reference table in Microsoft's "Parsing C++ command-line arguments" —
/// what makes the assertions below evidence about the `.wxs` rather than about this file.
#[test]
fn splitter_follows_the_crt_reference_table() {
    assert_eq!(split_as_crt(r#""abc" d e"#), ["abc", "d", "e"]);
    assert_eq!(split_as_crt(r#"a\\\b d"e f"g h"#), [r"a\\\b", "de fg", "h"]);
    assert_eq!(split_as_crt(r#"a\\\"b c d"#), [r#"a\"b"#, "c", "d"]);
    assert_eq!(split_as_crt(r#"a\\\\"b c" d e"#), [r"a\\b c", "d", "e"]);
}

fn package_source() -> String {
    let wxs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/windows/supervisor.wxs");
    std::fs::read_to_string(&wxs).unwrap_or_else(|e| panic!("cannot read {}: {e}", wxs.display()))
}

/// Every `ExeCommand` in the package source, keyed by its custom action's `Id`, with the XML
/// entities decoded.
fn exe_commands() -> BTreeMap<String, String> {
    package_source()
        .split("<CustomAction")
        .skip(1)
        .filter_map(|block| {
            let element = &block[..block.find('>').expect("unterminated CustomAction element")];
            Some((attribute(element, "Id")?, attribute(element, "ExeCommand")?))
        })
        .collect()
}

fn attribute(element: &str, name: &str) -> Option<String> {
    let opener = format!("{name}=\"");
    let start = element.find(&opener)? + opener.len();
    let value = &element[start..start + element[start..].find('"')?];
    Some(
        value
            .replace("&quot;", "\"")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&"),
    )
}

/// A type 18 custom action's command line is the quoted file followed by the ExeCommand, with the
/// bracketed properties formatted in. `self_update_flag` is what `[SELFUPDATEFLAG]` resolves to:
/// the empty string when the consent stands (an unset property formats to nothing), and the flag
/// itself when the checkbox was cleared or `SELFUPDATE=0` was given.
fn parse_with(exe_command: &str, self_update_flag: &str) -> cli::Parsed {
    parse_formatted(exe_command, self_update_flag, FLEETFILES)
}

/// [`parse_with`], with `[FLEETFILES]` resolved to `fleet_files`.
fn parse_formatted(exe_command: &str, self_update_flag: &str, fleet_files: &str) -> cli::Parsed {
    let line = format!("\"{PROGRAM}\" {exe_command}")
        .replace("[INSTALLFOLDER]", INSTALLFOLDER)
        .replace("[ENDPOINT]", ENDPOINT)
        .replace("[FLEETFILES]", fleet_files)
        .replace("[BOOTSTRAPPASSWORDFILE]", BOOTSTRAPPASSWORDFILE)
        .replace("[SELFUPDATEFLAG]", self_update_flag);
    // The proxy's flags, unset: an unset property formats to nothing.
    let line = PROXY_FLAGS
        .iter()
        .fold(line, |line, flag| line.replace(&format!("[{flag}]"), ""));
    cli::parse_from(split_as_crt(&line)).unwrap_or_else(|e| panic!("the CLI refuses `{line}`: {e}"))
}

/// The ordinary resolution: every answer left at its default, so the self-update flag is absent.
fn parse(exe_command: &str) -> cli::Parsed {
    parse_with(exe_command, "")
}

/// What the `.wxs` sets `SELFUPDATEFLAG` to, read from the source rather than restated here — a
/// flag this test spelled itself would pass while the package shipped a typo.
fn self_update_flag() -> String {
    let element = set_property("SELFUPDATEFLAG");
    attribute(&element, "Value").expect("SELFUPDATEFLAG has no Value")
}

/// One `SetProperty` element from the package source, by the property it sets. By Id rather than by
/// position: the package has several, and a test that took "the first one" would silently start
/// asserting about a different property the day another is added.
fn set_property(id: &str) -> String {
    package_source()
        .split("<SetProperty")
        .skip(1)
        .map(|block| {
            block[..block.find('>').expect("unterminated SetProperty element")].to_string()
        })
        .find(|element| attribute(element, "Id").as_deref() == Some(id))
        .unwrap_or_else(|| panic!("no SetProperty for {id} in the package source"))
}

fn install_args(parsed: cli::Parsed) -> cli::InstallArgs {
    match parsed.cli.command {
        Some(Command::Service {
            action: ServiceAction::Install(args),
        }) => args,
        other => panic!("expected `service install`, parsed {other:?}"),
    }
}

/// Verifies: CLT-installed-service-and-layout, CLT-install-uninstall-scripts
#[test]
fn register_service_with_endpoint_survives_the_crt() {
    let args = install_args(parse(&exe_commands()["RegisterServiceWithEndpoint"]));
    assert_eq!(args.endpoint.as_deref(), Some(ENDPOINT));
    assert!(!args.interactive);
}

/// Verifies: CLT-installed-service-and-layout, CLT-install-uninstall-scripts
#[test]
fn register_service_survives_the_crt() {
    let args = install_args(parse(&exe_commands()["RegisterService"]));
    assert_eq!(args.endpoint, None);
}

/// CLT-installed-service-and-layout §12: the MSI names neither root, so the install takes the
/// platform defaults — `%ProgramData%\opamp-fleet` for both halves — and `Program Files` holds only
/// the payload.
///
/// This is also what keeps error 1722 out. A directory property resolves with a trailing backslash,
/// and there is no command line for one to reach.
/// Verifies: CLT-installed-service-and-layout, CLT-service-accounts-sysusers-network
#[test]
fn the_msi_names_no_root_so_no_directory_property_reaches_a_command_line() {
    for (id, command) in exe_commands() {
        assert!(
            !command.contains("[INSTALLFOLDER]"),
            "{id} passes a directory property again — the trailing backslash that resolves into \
             it is what produced error 1722 (CLT-installed-service-and-layout §12)"
        );
        assert!(
            !command.contains("--root") && !command.contains("--data-root"),
            "{id} names a root; the MSI takes the platform defaults so an archive install and a \
             packaged one put the same things in the same places"
        );
    }
    let args = install_args(parse(&exe_commands()["RegisterService"]));
    assert_eq!(args.root, None);
    assert_eq!(args.data_root, None);
}

/// The endpoint prefill (CLT-installed-service-and-layout): the development Server over TLS on the
/// loopback literal, held to the loader's own endpoint rule so the dialog can never offer a value
/// that `service install --endpoint` would then reject. And it must stay confined to the UI
/// sequence: leaking it into a silent install would write the development default on every
/// unattended host, the state CLT-installed-service-and-layout refuses to manufacture.
/// Verifies: CLT-installed-service-and-layout
#[test]
fn endpoint_prefill_is_the_development_server_and_interactive_only() {
    let element = set_property("ENDPOINT");
    let element = element.as_str();
    let value = attribute(element, "Value").expect("the prefill has no Value");
    assert_eq!(value, "wss://127.0.0.1:4320/v1/opamp");
    fleet_agent::config::ClientConfig {
        endpoint: value,
        ..Default::default()
    }
    .transport()
    .expect("the loader rejects the prefilled endpoint");
    assert_eq!(attribute(element, "Sequence").as_deref(), Some("ui"));
}

/// CLT-self-update-one-lifecycle: the consent stands unless the install was told otherwise, and the
/// MSI's answer travels as a flag appended to the same command line. Two things have to hold, and
/// the second is the one that would break silently: the withdrawing line must parse to
/// `--no-self-update`, and the *consenting* line must be character for character what this package
/// sent before the flag existed — an unset formatted property resolves to nothing, so no `--`
/// argument may appear.
/// Verifies: CLT-self-update-one-lifecycle
#[test]
fn the_self_update_answer_rides_both_register_actions() {
    let commands = exe_commands();
    let flag = self_update_flag();
    assert_eq!(flag, " --no-self-update", "the package's own spelling");

    for id in REGISTER_ACTIONS {
        let command = &commands[id];
        assert!(
            command.contains("[SELFUPDATEFLAG]"),
            "{id} does not carry the self-update answer"
        );

        // Consent: the flag resolves to nothing and the arguments are the ones from before.
        let standing = install_args(parse(command));
        assert_eq!(standing.root, None);
        assert!(
            !standing.no_self_update,
            "{id} withdrew a consent nobody withdrew"
        );

        // Withdrawal: the same line with the property set.
        let withdrawn = install_args(parse_with(command, &flag));
        assert_eq!(withdrawn.root, None);
        assert!(withdrawn.no_self_update, "{id} did not pass the withdrawal");
    }

    // The endpoint answer is untouched by either, which is what appending rather than branching
    // buys.
    assert_eq!(
        install_args(parse_with(&commands["RegisterServiceWithEndpoint"], &flag))
            .endpoint
            .as_deref(),
        Some(ENDPOINT)
    );
}

/// The MSI trap the package comments name: a condition on a bare property name is true for any
/// non-empty value, so the withdrawal has to test for the literal `"0"` an administrator types as
/// well as for the empty property a cleared checkbox leaves. A condition of just `NOT SELFUPDATE`
/// would honour the checkbox and silently ignore `SELFUPDATE=0`.
/// Verifies: CLT-self-update-one-lifecycle
#[test]
fn the_withdrawal_condition_reads_both_spellings_of_off() {
    let condition = attribute(&set_property("SELFUPDATEFLAG"), "Condition")
        .expect("SELFUPDATEFLAG has no Condition");
    assert!(
        condition.contains("NOT SELFUPDATE"),
        "a cleared checkbox leaves the property empty: {condition}"
    );
    assert!(
        condition.contains("SELFUPDATE=\"0\""),
        "an administrator types SELFUPDATE=0, which is non-empty and therefore truthy: {condition}"
    );

    // Default-on for every install path — unlike the endpoint prefill, whose UI-only scope is the
    // point of `endpoint_prefill_is_the_development_server_and_interactive_only`. A silent install
    // that names nothing must still get a fleet-updatable Client (CLT-self-update-one-lifecycle).
    // The default lives on the `Property` element, which both sequences see; the flag it feeds is
    // computed in the execute sequence alone, because `InstallInitialize` — the place a SetProperty
    // feeding a deferred action belongs before — exists only there.
    let source = package_source();
    let property = source
        .split("<Property")
        .skip(1)
        .map(|block| block[..block.find('>').expect("unterminated Property")].to_string())
        .find(|element| attribute(element, "Id").as_deref() == Some("SELFUPDATE"))
        .expect("no SELFUPDATE property");
    assert_eq!(attribute(&property, "Value").as_deref(), Some("1"));
    assert_eq!(
        attribute(&set_property("SELFUPDATEFLAG"), "Sequence").as_deref(),
        Some("execute"),
        "the UI sequence has no InstallInitialize to schedule against"
    );
}

/// Verifies: CLT-installed-service-and-layout, CLT-service-accounts-sysusers-network
/// Verifies: CLT-install-uninstall-scripts
#[test]
fn stop_and_unregister_survive_the_crt() {
    let commands = exe_commands();
    assert!(matches!(
        parse(&commands["StopService"]).cli.command,
        Some(Command::Service {
            action: ServiceAction::Stop(_)
        })
    ));
    assert!(matches!(
        parse(&commands["UnregisterService"]).cli.command,
        Some(Command::Service {
            action: ServiceAction::Uninstall(_)
        })
    ));
}

/// The condition each custom action is scheduled under, keyed by its `Action`, with the XML
/// entities decoded.
fn scheduled() -> BTreeMap<String, String> {
    package_source()
        .split("<Custom ")
        .skip(1)
        .filter_map(|block| {
            let element = &block[..block.find("/>").expect("unterminated Custom element")];
            Some((
                attribute(element, "Action")?,
                attribute(element, "Condition")?,
            ))
        })
        .collect()
}

/// The stop and the deregistration run on a real removal alone: a major upgrade removes the old
/// product with `REMOVE` set to `ALL` too, and sets `UPGRADINGPRODUCTCODE` while it does, so a
/// condition on `REMOVE` alone would unregister both services in the middle of every upgrade.
/// The registration runs on every install that removes nothing, an upgrade among them.
/// Verifies: CLT-installed-service-and-layout, CLT-service-accounts-sysusers-network
#[test]
fn the_msi_stops_and_unregisters_only_on_a_real_removal() {
    let scheduled = scheduled();
    for action in ["StopService", "UnregisterService"] {
        assert_eq!(
            scheduled.get(action).map(String::as_str),
            Some(r#"REMOVE="ALL" AND NOT UPGRADINGPRODUCTCODE"#),
            "{action}"
        );
    }
    for action in REGISTER_ACTIONS {
        let condition = scheduled.get(action).expect(action);
        assert!(
            condition.starts_with("NOT REMOVE AND "),
            "{action}: {condition}"
        );
    }
}

/// The endpoint dialog asks for no client identity and names where it goes instead: the client
/// certificate and its key, as `cert_file` and `key_file`, in the configuration under
/// `%ProgramData%` — not in the installation folder, which holds only the payload. It mentions no
/// credential, since the Client reads none.
/// Verifies: CLT-installed-service-and-layout, CLT-install-uninstall-scripts
#[test]
fn the_endpoint_dialog_names_the_identity_and_no_credential() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/windows/EndpointDlg.wxs");
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    let texts: Vec<String> = source
        .split("<Control")
        .skip(1)
        .filter_map(|block| attribute(&block[..block.find('>')?], "Text"))
        .collect();
    let shown = texts.join("\n");
    for named in [
        "client certificate",
        "cert_file",
        "key_file",
        "%ProgramData%",
    ] {
        assert!(
            shown.contains(named),
            "the dialog does not name {named}: {shown}"
        );
    }
    assert!(
        !shown.contains("installation folder"),
        "the configuration is not in the installation folder: {shown}"
    );
    let lower = source.to_lowercase();
    for absent in ["credential", "[auth]", "bearer", "password"] {
        assert!(!lower.contains(absent), "EndpointDlg.wxs mentions {absent}");
    }
}

/// Whether an MSI condition of this package holds, where `set` says which properties are set:
/// conjunctions joined by `OR`, atoms joined by `AND` — which binds tighter, as in Windows
/// Installer — each `NOT <atom>`, `P<>""`, `P=""` or a bare property name.
fn holds(condition: &str, set: &dyn Fn(&str) -> bool) -> bool {
    fn atom(atom: &str, set: &dyn Fn(&str) -> bool) -> bool {
        if let Some(inner) = atom.strip_prefix("NOT ") {
            return !holds(inner, set);
        }
        if let Some(property) = atom.strip_suffix("<>\"\"") {
            return set(property);
        }
        if let Some(property) = atom.strip_suffix("=\"\"") {
            return !set(property);
        }
        assert!(
            !atom.is_empty() && atom.chars().all(|c| c.is_ascii_uppercase()),
            "an atom this reading does not know: {atom}"
        );
        set(atom)
    }
    condition
        .split(" OR ")
        .any(|all| all.split(" AND ").all(|a| atom(a.trim(), set)))
}

/// Each `Launch` condition of the package with its message, entities decoded.
fn launch_conditions() -> Vec<(String, String)> {
    package_source()
        .split("<Launch ")
        .skip(1)
        .map(|block| {
            let element = &block[..block.find("/>").expect("unterminated Launch element")];
            (
                attribute(element, "Condition").expect("a Launch without a Condition"),
                attribute(element, "Message").expect("a Launch without a Message"),
            )
        })
        .collect()
}

/// CLT-install-uninstall-scripts §11, decided over every install the properties can ask for: the
/// launch conditions refuse `FLEETFILES` without `ENDPOINT` and `BOOTSTRAPPASSWORDFILE` without
/// `FLEETFILES`, each with a message naming both. Every other install runs exactly one `service
/// install`, and it carries each flag only where its property is set — `--no-wait` with
/// `--fleet-files` — and no flag with an empty value. `FLEETFILES` with a trailing backslash and a
/// space reaches `--fleet-files` whole, past the C runtime's split, as `<dir>\.`, which names the
/// same directory.
/// Verifies: CLT-install-uninstall-scripts
#[test]
fn each_install_runs_one_service_install_with_the_flags_its_properties_ask_for() {
    let commands = exe_commands();
    let scheduled = scheduled();
    let launch = launch_conditions();
    for (_, message) in &launch {
        assert!(
            [
                "FLEETFILES needs ENDPOINT",
                "BOOTSTRAPPASSWORDFILE needs FLEETFILES"
            ]
            .iter()
            .any(|named| message.starts_with(named)),
            "a launch message names the property and the one it needs: {message}"
        );
    }

    for case in 0..8u8 {
        let endpoint = case & 1 != 0;
        let fleet_files = case & 2 != 0;
        let password_file = case & 4 != 0;
        let set = |property: &str| match property {
            "ENDPOINT" => endpoint,
            "FLEETFILES" => fleet_files,
            "BOOTSTRAPPASSWORDFILE" => password_file,
            "REMOVE" => false,
            other => panic!("a condition reads {other}"),
        };
        let refused: Vec<&String> = launch
            .iter()
            .filter(|(condition, _)| !holds(condition, &set))
            .map(|(_, message)| message)
            .collect();
        let should_refuse = (fleet_files && !endpoint) || (password_file && !fleet_files);
        assert_eq!(
            !refused.is_empty(),
            should_refuse,
            "ENDPOINT {endpoint}, FLEETFILES {fleet_files}, BOOTSTRAPPASSWORDFILE \
             {password_file}: refused by {refused:?}"
        );
        if should_refuse {
            continue;
        }

        let running: Vec<&str> = REGISTER_ACTIONS
            .into_iter()
            .filter(|action| holds(&scheduled[*action], &set))
            .collect();
        assert_eq!(
            running.len(),
            1,
            "ENDPOINT {endpoint}, FLEETFILES {fleet_files}, BOOTSTRAPPASSWORDFILE \
             {password_file}: {running:?} run"
        );
        let command = &commands[running[0]];
        for (property, is_set) in [
            ("[ENDPOINT]", endpoint),
            ("[FLEETFILES]", fleet_files),
            ("[BOOTSTRAPPASSWORDFILE]", password_file),
        ] {
            assert_eq!(
                command.contains(property),
                is_set,
                "{property} in {command}"
            );
        }

        for typed in [FLEETFILES, r"C:\fleet"] {
            let args = install_args(parse_formatted(command, "", typed));
            assert_eq!(args.endpoint.is_some(), endpoint, "{command}");
            assert_eq!(
                args.no_wait, fleet_files,
                "--no-wait rides with --fleet-files"
            );
            assert_eq!(
                args.fleet_files.as_deref(),
                fleet_files
                    .then(|| std::path::PathBuf::from(format!("{typed}.")))
                    .as_deref(),
                "--fleet-files whole: {command}"
            );
            assert_eq!(
                args.bootstrap_password_file.as_deref(),
                password_file.then_some(Path::new(BOOTSTRAPPASSWORDFILE)),
                "{command}"
            );
        }
    }
}

/// The two properties of the fleet's files are public and `Secure`, so that a command line sets
/// them for the execute sequence, and empty by default: no install names fleet files it was not
/// given (CLT-install-uninstall-scripts §11).
/// Verifies: CLT-install-uninstall-scripts
#[test]
fn the_fleet_files_properties_are_secure_and_empty_by_default() {
    let source = package_source();
    for id in ["FLEETFILES", "BOOTSTRAPPASSWORDFILE"] {
        let property = source
            .split("<Property")
            .skip(1)
            .map(|block| block[..block.find('>').expect("unterminated Property")].to_string())
            .find(|element| attribute(element, "Id").as_deref() == Some(id))
            .unwrap_or_else(|| panic!("no {id} property"));
        assert_eq!(
            attribute(&property, "Secure").as_deref(),
            Some("yes"),
            "{id}"
        );
        assert_eq!(attribute(&property, "Value"), None, "{id}");
    }
}

/// What `--fleet-files` receives from the `.msi` names the directory itself: the install resolves
/// it with `std::path::absolute` before it looks in it or prints a path from it (`main.rs`), and
/// on Windows that drops the `.` the `.msi` appends, a trailing one included, so every path it
/// prints reads `C:\fleet\…` (CLT-install-uninstall-scripts §11). Only Windows resolves so.
/// Verifies: CLT-install-uninstall-scripts
#[cfg(windows)]
#[test]
fn the_appended_dot_resolves_to_the_directory_itself() {
    for (formatted, resolved) in [
        (r"C:\fleet.", r"C:\fleet"),
        (r"C:\fleet\.", r"C:\fleet"),
        (
            r"C:\ProgramData\fleet files\.",
            r"C:\ProgramData\fleet files",
        ),
    ] {
        assert_eq!(
            std::path::absolute(formatted).expect("absolute"),
            Path::new(resolved),
            "{formatted}"
        );
    }
}

/// The proxy's properties as a rollout types them, with a space in the password file's path.
const PROXY: &str = "http://127.0.0.1:3128";
const NOPROXY: &str = "fleet.lan,10.0.0.0/8";
const PROXYUSERNAME: &str = "fleet";
const PROXYPASSWORDFILE: &str = r"C:\ProgramData\fleet files\proxy.pass";
/// What the password file holds, which no command line may.
const PROXY_PASSWORD: &str = "pr0xy-msi-password";

/// `command` as msiexec formats it with `set` the properties given and every other unset: each
/// proxy flag is what its `SetProperty` formats to where its condition holds, and nothing where
/// it does not, as an unset property formats to nothing.
fn formatted_with_proxy(command: &str, set: &[(&str, &str)]) -> String {
    let value = |property: &str| {
        set.iter()
            .find(|(name, _)| *name == property)
            .map(|(_, value)| *value)
    };
    let format = |text: &str| {
        let mut text = text.to_string();
        for property in [
            "ENDPOINT",
            "FLEETFILES",
            "BOOTSTRAPPASSWORDFILE",
            "PROXY",
            "NOPROXY",
            "PROXYUSERNAME",
            "PROXYPASSWORDFILE",
        ] {
            text = text.replace(&format!("[{property}]"), value(property).unwrap_or(""));
        }
        text
    };
    let mut line = format(&format!("\"{PROGRAM}\" {command}")).replace("[SELFUPDATEFLAG]", "");
    for flag in PROXY_FLAGS {
        let element = set_property(flag);
        let condition = attribute(&element, "Condition").expect("a condition");
        let resolved = if holds(&condition, &|property| value(property).is_some()) {
            format(&attribute(&element, "Value").expect("a value"))
        } else {
            String::new()
        };
        line = line.replace(&format!("[{flag}]"), &resolved);
    }
    line
}

/// `msiexec ... PROXY=… NOPROXY=… PROXYUSERNAME=… PROXYPASSWORDFILE=…` hands every registration
/// the four options, each from its own property and each only where its property is set, past
/// the C runtime's split; the password file's path is passed and never what it holds. A property
/// without what it needs is refused by `service install` itself
/// (CLT-proxy-tunnel-in-fleet-transport §10).
/// Verifies: CLT-proxy-tunnel-in-fleet-transport
#[test]
fn the_proxy_properties_ride_every_registration_as_the_install_s_options() {
    let commands = exe_commands();
    let all = [
        ("ENDPOINT", ENDPOINT),
        ("FLEETFILES", r"C:\fleet"),
        ("BOOTSTRAPPASSWORDFILE", BOOTSTRAPPASSWORDFILE),
        ("PROXY", PROXY),
        ("NOPROXY", NOPROXY),
        ("PROXYUSERNAME", PROXYUSERNAME),
        ("PROXYPASSWORDFILE", PROXYPASSWORDFILE),
    ];
    for id in REGISTER_ACTIONS {
        let command = &commands[id];
        for flag in PROXY_FLAGS {
            assert!(command.contains(&format!("[{flag}]")), "{id} lacks {flag}");
        }
        let line = formatted_with_proxy(command, &all);
        assert!(!line.contains(PROXY_PASSWORD), "{line}");
        let parsed = cli::parse_from(split_as_crt(&line));
        if id == "RegisterService" {
            assert!(parsed.is_err(), "the proxy without the endpoint: {line}");
            continue;
        }
        let args = install_args(parsed.unwrap_or_else(|e| panic!("{line}: {e}")));
        assert_eq!(args.proxy.as_deref(), Some(PROXY), "{id}");
        assert_eq!(args.no_proxy, ["fleet.lan", "10.0.0.0/8"], "{id}");
        assert_eq!(args.proxy_username.as_deref(), Some(PROXYUSERNAME), "{id}");
        assert_eq!(
            args.proxy_password_file.as_deref(),
            Some(Path::new(PROXYPASSWORDFILE)),
            "{id}"
        );
        assert_eq!(args.endpoint.as_deref(), Some(ENDPOINT), "{id}");
    }

    let endpoint_only = &commands["RegisterServiceWithEndpoint"];
    let proxy_alone =
        formatted_with_proxy(endpoint_only, &[("ENDPOINT", ENDPOINT), ("PROXY", PROXY)]);
    let args = install_args(cli::parse_from(split_as_crt(&proxy_alone)).expect(&proxy_alone));
    assert_eq!(args.proxy.as_deref(), Some(PROXY));
    assert!(args.no_proxy.is_empty() && args.proxy_username.is_none());
    assert!(
        !proxy_alone.contains("--no-proxy"),
        "no flag with an empty value"
    );
    for half in [
        [("PROXYUSERNAME", PROXYUSERNAME)],
        [("PROXYPASSWORDFILE", PROXYPASSWORDFILE)],
    ] {
        let line = formatted_with_proxy(
            endpoint_only,
            &[[("ENDPOINT", ENDPOINT), ("PROXY", PROXY)].as_slice(), &half].concat(),
        );
        assert!(cli::parse_from(split_as_crt(&line)).is_err(), "{line}");
    }
    let without_proxy = formatted_with_proxy(
        endpoint_only,
        &[("ENDPOINT", ENDPOINT), ("NOPROXY", NOPROXY)],
    );
    assert!(
        cli::parse_from(split_as_crt(&without_proxy)).is_err(),
        "{without_proxy}"
    );
}

/// The proxy's properties are public and `Secure`, so that a command line sets them for the
/// execute sequence, and empty by default; their flags are set in the execute sequence alone,
/// before `InstallInitialize`, as `SELFUPDATEFLAG` is (CLT-proxy-tunnel-in-fleet-transport §10).
/// Verifies: CLT-proxy-tunnel-in-fleet-transport
#[test]
fn the_proxy_properties_are_secure_and_empty_by_default() {
    let source = package_source();
    for id in ["PROXY", "NOPROXY", "PROXYUSERNAME", "PROXYPASSWORDFILE"] {
        let property = source
            .split("<Property")
            .skip(1)
            .map(|block| block[..block.find('>').expect("unterminated Property")].to_string())
            .find(|element| attribute(element, "Id").as_deref() == Some(id))
            .unwrap_or_else(|| panic!("no {id} property"));
        assert_eq!(
            attribute(&property, "Secure").as_deref(),
            Some("yes"),
            "{id}"
        );
        assert_eq!(attribute(&property, "Value"), None, "{id}");
    }
    for flag in PROXY_FLAGS {
        let element = set_property(flag);
        assert_eq!(
            attribute(&element, "Sequence").as_deref(),
            Some("execute"),
            "{flag}"
        );
        assert_eq!(
            attribute(&element, "Before").as_deref(),
            Some("InstallInitialize"),
            "{flag}"
        );
    }
}
