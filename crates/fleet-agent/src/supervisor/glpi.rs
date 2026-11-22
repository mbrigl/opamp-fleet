//! The `glpi` plugin (CLT-glpi-agent-kind §1–§4): the GLPI Agent, delivered as a
//! package tree and run out of this Supervisor's own directory.
//!
//! This is the agent that shows most plainly why a kind beats a recipe. Its two platform
//! invocations differ in nearly everything — the program's name and where it sits in the tree, the
//! working directory, and on Windows four Perl `-I` paths and the script named by path — and not
//! one of those differences is a decision anybody makes. They follow from `EXE_SUFFIX` and from
//! where the AppImage this project repacks puts its interpreter (CLT-glpi-agent-kind §2),
//! so they belong to the side that packs the artifact, not to every host's file.
//!
//! Two flags are supervision requirements rather than preferences, and are therefore not the
//! operator's to drop. Without `--daemon` the agent runs its tasks once and exits, and the watchdog
//! restarts it for ever. Without `--no-fork` it detaches, leaving the Supervisor holding a pid that
//! ends immediately while the real process runs on unsupervised.
//!
//! A third flag is a hardening requirement. `--no-task=deploy` keeps the agent's Deploy task off,
//! whatever the delivered configuration says (CLT-glpi-agent-kind §3).
//!
//! The kind states all of it as data on the Plugin port and does nothing itself
//! (CLT-plugins-act-through-the-core §1): every path is named by its root, and the core expands
//! it, runs the agent, probes it and makes the directories it writes into.

use crate::supervisor::port::{
    kept_link, parse_settings, written_as_semver, Entry, Instance, KindDefaults, KindTiming,
    Manifest, Plugin, Probe, Process, ReadVersion, Root, RootPath, Spec, Value,
};

/// What this project's own packaging puts in the tree, per platform (CLT-glpi-agent-kind §2,
/// `docs/artifacts/glpi-agent.md`). On Linux the repacked AppImage's entry point is
/// `AppRun` at the tree root — it bundles several programs, and `--script=glpi-agent` picks this
/// one. On Windows upstream's zip is installed as published, with the program deep inside the
/// bundled Perl.
///
/// **Never `glpi-agent.bat`**: the batch file is a wrapper, so the supervised child would be
/// `cmd.exe` and the agent would outlive every stop.
#[cfg(windows)]
const PROGRAM: &str = "glpi-agent.exe";
#[cfg(windows)]
const PROGRAM_PATH: &str = "perl/bin/glpi-agent.exe";
// macOS takes the Linux shape too, which is harmless: GLPI ships no darwin package
// (CLT-glpi-agent-kind §7), so no macOS host is handed a tree to run.
#[cfg(not(windows))]
const PROGRAM: &str = "AppRun";
#[cfg(not(windows))]
const PROGRAM_PATH: &str = "AppRun";

/// The one absolute link the repacked Linux tree keeps (CLT-glpi-agent-kind §6): upstream's
/// default runtime reaches the host's own program loader through it, which is how `AppRun` runs
/// the agent on the host's C library. The Client creates exactly this one; the packing side states
/// the same link, and a test on each side holds it to this path and target.
const LOADER_LINK: &str = "runtime/default/lib64/ld-linux-x86-64.so.2";
const LOADER_TARGET: &str = "/lib64/ld-linux-x86-64.so.2";

/// The Agent type every GLPI Configuration is aimed at (CLT-agent-and-gateway-measures) — a
/// property of the packing side, which no host's block states.
const SERVICE_NAME: &str = "glpi-agent";

/// The Configuration `--conf-file` reads, by its name: the one `opamp-fleetctl package fetch`
/// uploads beside the package (CLT-glpi-agent-kind §10). A test on each side holds it to
/// this name — renamed on one side only, the agent would start against a file that does not exist.
const CONFIG_ENTRY: &str = "glpi-agent-conf";

/// Where the agent keeps its own state, in the `data` root. Deliberately **outside** `program/`: a
/// package swap replaces that directory whole and would take the agent's inventory history with
/// it. The agent exits when `--vardir` is missing and never creates it, so the kind names it among
/// the directories the core makes before every spawn (CLT-plugins-act-through-the-core §6).
const STATE_DIR: &str = "agent-state";

/// The agent's own log, and the size in MiB it rotates at. A daemon with no console has nowhere
/// else to write, which is why this is not optional. It lies in a directory of its own in the
/// `data` root, which the core makes before every spawn and shares with the process account's
/// group where one is registered (CLT-plugins-act-through-the-core §6).
const LOG_DIR: &str = "agent-log";
const LOG_FILE: &str = "agent-log/glpi-agent.log";
const LOG_MAX_SIZE: &str = "16";

/// The task the agent never runs, named on its command line (CLT-glpi-agent-kind §3). The
/// Deploy task runs the installers and commands a GLPI server sends, as the account the agent runs
/// under, root where a host needs the whole agent. A delivered configuration whose `server =`
/// names another GLPI server would hand that server the host. The agent reads its command line
/// after its configuration file and keeps it over every reload, so no configuration turns the task
/// back on.
const NO_TASK: &str = "--no-task=deploy";

/// How the GLPI Agent is asked for its version — and, run against a *staged* program before the
/// running one is stopped, this kind's preflight (CLT-plugins-act-through-the-core §33). It
/// answers the question a repacked tree raises: does this host satisfy the interpreter we shipped
/// it?
///
/// It is asked of the agent started exactly as the daemon is, after the same [`lead`]: on Windows
/// the program is the bundled Perl, which answers a bare `--version` with its own banner
/// (`v5.38.2`), and on Linux `AppRun` without `--script` is the AppImage's installer, which
/// answers with *its* version line. Either would report a version that is not the agent's, and
/// prove at preflight only that the interpreter starts.
const VERSION_ARGS: &[&str] = &["--version"];

/// The version the GLPI Agent's banner names, written as SemVer by the rule a Package version is
/// written by (CLT-glpi-agent-kind §4, PKG-versions-high-water-mark-floor §6). The banner's first line is
/// `GLPI Agent (1.19-1)` from the 1.19 AppImage: the number sits in parentheses, mostly has two
/// components, and may carry the package revision of upstream's build, so the strict SemVer read
/// of the version probe would find nothing in it. It is the upstream version, which a later
/// repack of the same release does not change; the Server decides by the
/// `supervisor.package.version` the Supervisor reports
/// (SRV-deployments-and-pinned-rollouts §14 and §25).
///
/// The read is strict in its own way. The first line has to be exactly that shape, and the number
/// has to be what a release tag is (CLT-glpi-agent-kind §7), two or three numeric parts,
/// followed at most by one package revision `-<digits>`, which is dropped: `1.19` and `1.19-1`
/// both read as `1.19.0`. Kept, the revision would be a SemVer pre-release and rank the build
/// *below* the release it was built from. Anything else reports none rather than a guess — a
/// development build's `1.22-dev`, a `1.19-1-gabcdef` or `1.19-1.2`, whose meaning upstream does
/// not document, and the banner of a program that is not the agent at all. The
/// `supervisor.package.version` then tracks the install alone. This is the one attribute the kind
/// reads from its agent, and a `service.*` key, which the description admits
/// (CLT-agent-and-gateway-measures §8).
fn version_of_banner(text: &str) -> Option<String> {
    let line = text.trim_start().lines().next()?.trim_end();
    let number = line.strip_prefix("GLPI Agent (")?.strip_suffix(')')?;
    let numeric = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let release = match number.split_once('-') {
        Some((release, revision)) => numeric(revision).then_some(release)?,
        None => number,
    };
    let parts: Vec<&str> = release.split('.').collect();
    ((2..=3).contains(&parts.len()) && parts.iter().all(|part| numeric(part)))
        .then(|| written_as_semver(release))
        .flatten()
}

/// The keys a `command` recipe carries and this kind supplies (CLT-glpi-agent-kind §1), each
/// with what answers it — refused by name, so an operator rewriting a `command` block is told where
/// each value went rather than meeting serde's "unknown field".
const RETIRED: &[(&str, &str)] = &[
    (
        "args",
        "the kind builds the agent's invocation whole, per platform",
    ),
    (
        "version_args",
        "the GLPI Agent prints its version for `--version`, which the kind asks for",
    ),
    (
        "working_dir",
        "a Managed Process starts in the directory its program lives in, and this kind names the \
         tree root where its program sits deeper than that",
    ),
    (
        "env",
        "the tree this kind delivers is self-contained and needs no environment of ours",
    ),
    (
        "reload_signal",
        "the GLPI Agent applies a configuration by restarting",
    ),
];

/// A path in the tree, the `program` root: the live tree for the daemon and the version probe,
/// the staged one for the preflight, as the core resolves it (CLT-plugins-act-through-the-core
/// §34).
fn in_tree(path: &str) -> Value {
    Value::Rooted(RootPath {
        root: Root::Program,
        path: path.to_string(),
    })
}

/// A file in the `config` root, where the written configuration entries lie.
fn in_config(path: &str) -> Value {
    Value::Rooted(RootPath {
        root: Root::Config,
        path: path.to_string(),
    })
}

/// A file in the `data` root.
fn in_data(path: &str) -> Value {
    Value::Rooted(RootPath {
        root: Root::Data,
        path: path.to_string(),
    })
}

/// What makes this platform's program the agent: the arguments in front of the agent's own, and
/// where it starts. The daemon, the version probe and the preflight all start with it, which is
/// what makes the version the probe reads the running agent's. A parameter rather than a `cfg`, so
/// both platforms' shape is asserted on every host.
///
/// On Linux the AppImage bundles several programs behind one entry point, and `--script` selects
/// the agent. It starts nowhere in particular: the program *is* the tree root's `AppRun`, so the
/// general derivation (CLT-plugins-act-through-the-core §6) already lands there.
///
/// On Windows the bundled Perl finds nothing on its own: four library roots, each as `-I` and the
/// directory, then the script named by path rather than by `--script`. The program sits at
/// `perl/bin/`, below what the bundled Perl expects as its base, so the kind names the tree root,
/// which is the directory upstream's own portable `.bat` launcher moves to before invoking the
/// agent.
fn lead(windows: bool) -> (Vec<Value>, Option<RootPath>) {
    if windows {
        let mut args = Vec::new();
        for lib in ["perl/agent", "perl/site/lib", "perl/vendor/lib", "perl/lib"] {
            args.push(Value::Text("-I".to_string()));
            args.push(in_tree(lib));
        }
        args.push(in_tree("perl/bin/glpi-agent"));
        (
            args,
            Some(RootPath {
                root: Root::Program,
                path: String::new(),
            }),
        )
    } else {
        (vec![Value::Text("--script=glpi-agent".to_string())], None)
    }
}

/// How the agent is asked for its version: the [`lead`], then [`VERSION_ARGS`].
fn probe(windows: bool) -> Probe {
    let (mut args, working_dir) = lead(windows);
    args.extend(VERSION_ARGS.iter().map(|a| Value::Text((*a).to_string())));
    Probe {
        args,
        env: Vec::new(),
        working_dir,
    }
}

/// What a start of the agent runs, per platform — derived whole, which is what the tests below
/// assert. The tail is common to both: where the configuration is, where state goes, and the file
/// logging a console-less daemon needs. Each option and its path are two arguments, which the
/// agent's option parser reads as one (`Getopt::Long`), so every path stays a value the core
/// expands.
fn spec(windows: bool) -> Spec {
    let (mut args, working_dir) = lead(windows);
    // Not defaults an operator may drop: see this module's header.
    args.extend(
        ["--daemon", "--no-fork", NO_TASK]
            .iter()
            .map(|a| Value::Text((*a).to_string())),
    );
    args.push(Value::Text("--conf-file".to_string()));
    args.push(in_config(CONFIG_ENTRY));
    args.push(Value::Text("--vardir".to_string()));
    args.push(in_data(STATE_DIR));
    args.push(Value::Text("--logger=file".to_string()));
    args.push(Value::Text("--logfile".to_string()));
    args.push(in_data(LOG_FILE));
    args.push(Value::Text(format!("--logfile-maxsize={LOG_MAX_SIZE}")));
    Spec {
        args,
        env: Vec::new(),
        working_dir,
    }
}

/// The `glpi` kind.
#[derive(Default)]
pub struct Glpi;

impl Plugin for Glpi {
    /// What `opamp-fleetctl package fetch --agent glpi-agent` packs decides, per platform
    /// (CLT-glpi-agent-kind §2 and §4): the program's file name, where it sits inside the
    /// tree, and the Agent type it presents.
    fn manifest(&self) -> Manifest {
        Manifest {
            defaults: KindDefaults {
                program: Some(PROGRAM),
                program_path: Some(PROGRAM_PATH),
                // A tree, so no single-file member to name.
                member: None,
                // Upstream's zip keeps no link; the repacked AppImage keeps the host loader's.
                tree_links: if cfg!(windows) {
                    &[]
                } else {
                    const { &[kept_link(LOADER_LINK, LOADER_TARGET)] }
                },
                service_name: Some(SERVICE_NAME),
                // Wrapped, with nothing to correct: the fleet's `[supervisors]`/`[updates]` policy
                // stands, and the block says nothing about it
                // (CLT-plugins-act-through-the-core §23).
                timing: Some(KindTiming::default()),
                // The GLPI Agent speaks no OpAMP to us; its Endpoint is bound and nothing connects.
                endpoint_port: false,
            },
            // The GLPI Agent has no reload signal of its own, so a configuration applies by the
            // core's restart (CLT-plugins-act-through-the-core §7).
            reload_signal: None,
            // The agent's daemon forks a child for each task run, and its tasks start programs of
            // their own. Its `SIGTERM` handler passes the signal on to its children, but the
            // escalation to `SIGKILL` reaches the pid alone, so the kind leads a group and is
            // stopped as one (CLT-glpi-agent-kind §3, CLT-plugins-act-through-the-core §32).
            own_process_group: true,
            // The GLPI Agent never connects to its Supervisor Endpoint, so the token would only
            // reach every program the agent's tasks start (CLT-glpi-agent-kind §12,
            // CLT-modes-and-gateway §28).
            endpoint_token: false,
            data_dirs: &[STATE_DIR, LOG_DIR],
            ..Manifest::of("glpi", "command")
        }
    }

    fn check(&self, name: &str, settings: toml::Table) -> Result<(), String> {
        parse_settings::<GlpiSettings>(name, "glpi", RETIRED, settings).map(|_| ())
    }

    fn instantiate(&self, name: &str, settings: toml::Table) -> Result<Box<dyn Instance>, String> {
        // Strictly empty: a kind that knows its agent has no escape hatch
        // (CLT-plugins-act-through-the-core §20), so anything left here is a key nobody supplies.
        let _: GlpiSettings = parse_settings(name, "glpi", RETIRED, settings)?;
        Ok(Box::new(GlpiInstance))
    }
}

/// This kind has no settings at all (CLT-glpi-agent-kind §1): the block is `type` and
/// `name`.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct GlpiSettings {}

/// One GLPI Agent Supervisor. It holds nothing: everything it states is the kind's.
struct GlpiInstance;

impl Instance for GlpiInstance {
    fn process(&self) -> Process {
        let read: ReadVersion = Box::new(version_of_banner);
        Process {
            probe: Some(probe(cfg!(windows))),
            read_version: Some(read),
        }
    }

    /// The agent starts whether or not the fleet has delivered anything: with no configuration it
    /// exits and the core reports that, which is the honest state.
    fn spec(&self, _entries: &[Entry]) -> Option<Spec> {
        Some(spec(cfg!(windows)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(arg: &str) -> Value {
        Value::Text(arg.to_string())
    }

    fn rooted(root: Root, path: &str) -> Value {
        Value::Rooted(RootPath {
            root,
            path: path.to_string(),
        })
    }

    /// The block is two lines, so anything in it is a key nobody supplies.
    /// Verifies: CLT-glpi-agent-kind
    #[test]
    fn the_block_has_no_settings() {
        Glpi.check("glpi", toml::Table::new()).expect("empty");
        let extra: toml::Table = toml::from_str("tag = \"edge\"").expect("table");
        let err = Glpi.check("glpi", extra).expect_err("refused");
        assert!(err.contains("tag"), "{err}");
        assert!(Glpi
            .instantiate("glpi", toml::from_str("tag = \"edge\"").expect("table"))
            .is_err());
    }

    /// Every key of a `command` recipe is refused by name with what supplies it — through `check`
    /// too, so an offered Supervisor set is refused before a running process is touched.
    /// Verifies: CLT-glpi-agent-kind
    #[test]
    fn the_recipes_keys_are_refused_by_name() {
        for (key, line) in [
            ("args", "args = [\"--daemon\"]"),
            ("version_args", "version_args = [\"--version\"]"),
            ("working_dir", "working_dir = \"/x\""),
            ("env", "env = { PERL5LIB = \"/x\" }"),
            ("reload_signal", "reload_signal = \"HUP\""),
        ] {
            let table: toml::Table = toml::from_str(line).expect("table");
            let err = Glpi.check("glpi", table).expect_err(key);
            assert!(err.contains(key), "{err}");
            assert!(err.contains("no longer a supervisor key"), "{err}");
        }
    }

    /// What this kind supplies is what `opamp-fleetctl package fetch` packs — the client half of
    /// `docs/artifacts/glpi-agent.md`, whose packing half is
    /// `glpi_finds_both_zip_spellings_and_repacks_only_linux`. An upstream release that moves the
    /// program should turn one of the two red rather than a rollout.
    /// Verifies: CLT-glpi-agent-kind
    #[test]
    fn the_defaults_are_the_artifacts() {
        let defaults = Glpi.defaults();
        assert_eq!(defaults.service_name, Some("glpi-agent"));
        assert!(!defaults.endpoint_port);
        assert_eq!(defaults.member, None, "a tree package names no member");
        #[cfg(not(windows))]
        {
            assert_eq!(defaults.program, Some("AppRun"));
            assert_eq!(defaults.program_path, Some("AppRun"));
            // The one link the repacked tree keeps, the host's program loader, by its exact path
            // and target.
            assert_eq!(
                defaults.tree_links,
                [fleet_util::tree::KeptLink {
                    path: "runtime/default/lib64/ld-linux-x86-64.so.2",
                    target: "/lib64/ld-linux-x86-64.so.2",
                }]
            );
        }
        #[cfg(windows)]
        {
            assert_eq!(defaults.program, Some("glpi-agent.exe"));
            assert_eq!(defaults.program_path, Some("perl/bin/glpi-agent.exe"));
            assert!(defaults.tree_links.is_empty());
        }
    }

    /// The two flags that are supervision requirements, the configuration the fleet delivers, and
    /// the state directory in the `data` root, outside `program/` — on both platforms, the whole
    /// tail after the lead, so the parts whose loss would be a bug rather than a difference of
    /// taste are held in place. Each option and its path are two arguments.
    /// Verifies: CLT-glpi-agent-kind
    #[test]
    fn the_invocation_carries_what_supervision_requires() {
        for windows in [false, true] {
            let args = spec(windows).args;
            let (lead, _) = lead(windows);
            assert_eq!(args[..lead.len()], lead[..], "windows: {windows}");
            assert_eq!(
                args[lead.len()..],
                [
                    text("--daemon"),
                    text("--no-fork"),
                    text("--no-task=deploy"),
                    text("--conf-file"),
                    rooted(Root::Config, "glpi-agent-conf"),
                    text("--vardir"),
                    rooted(Root::Data, "agent-state"),
                    text("--logger=file"),
                    text("--logfile"),
                    rooted(Root::Data, "agent-log/glpi-agent.log"),
                    text("--logfile-maxsize=16"),
                ],
                "windows: {windows}"
            );
            assert!(spec(windows).env.is_empty());
        }
    }

    /// The Deploy task is off on the command line, which the agent reads over its configuration
    /// file, so a delivered configuration naming another GLPI server cannot make the agent run
    /// installers. The agent forks its tasks, so it leads a process group and is stopped as one;
    /// it has no reload signal, so the core applies by restart.
    /// Verifies: CLT-glpi-agent-kind
    #[test]
    fn the_deploy_task_is_off_and_the_agent_is_stopped_as_a_group() {
        for windows in [false, true] {
            assert!(
                spec(windows).args.contains(&text("--no-task=deploy")),
                "windows: {windows}"
            );
        }
        let manifest = Glpi.manifest();
        assert!(manifest.own_process_group);
        assert_eq!(manifest.reload_signal, None);
        assert_eq!((manifest.kind, manifest.program_key), ("glpi", "command"));
    }

    /// The agent logs to a file of its own, in `agent-log/` in the `data` root, and both that
    /// directory and the state directory are the ones the core makes before every spawn, so a
    /// process account may write them and the agent never meets them missing
    /// (CLT-plugins-act-through-the-core §6).
    /// Verifies: CLT-glpi-agent-kind
    #[test]
    fn the_agent_logs_to_a_file_in_a_directory_made_for_it() {
        let args = spec(cfg!(windows)).args;
        let logfile = args
            .iter()
            .position(|arg| *arg == text("--logfile"))
            .and_then(|at| args.get(at + 1));
        assert_eq!(
            logfile,
            Some(&rooted(Root::Data, "agent-log/glpi-agent.log"))
        );
        assert!(args.contains(&text("--logger=file")));
        assert!(args.contains(&text("--logfile-maxsize=16")));
        assert_eq!(Glpi.manifest().data_dirs, ["agent-state", "agent-log"]);
    }

    /// `--conf-file` reads the Configuration by the name `opamp-fleetctl package fetch` uploads
    /// it under, in the `config` root; the packing side's half of this is
    /// `the_glpi_configuration_is_the_file_the_kind_points_its_agent_at`. The name is written out,
    /// so a rename of the constant fails here.
    /// Verifies: CLT-glpi-agent-kind
    #[test]
    fn the_agent_reads_the_configuration_by_its_contracted_name() {
        assert_eq!(CONFIG_ENTRY, "glpi-agent-conf");
        let args = spec(cfg!(windows)).args;
        let conf = args
            .iter()
            .position(|arg| *arg == text("--conf-file"))
            .and_then(|at| args.get(at + 1));
        assert_eq!(conf, Some(&rooted(Root::Config, "glpi-agent-conf")));
    }

    /// The agent is handed no Supervisor Endpoint token: it never connects to the Endpoint, and a
    /// token in its environment would reach every program the agent's tasks start
    /// (CLT-glpi-agent-kind §12).
    /// Verifies: CLT-glpi-agent-kind
    #[test]
    fn the_agent_is_handed_no_endpoint_token() {
        assert!(!Glpi.manifest().endpoint_token);
    }

    /// The version probe asks the agent started as the daemon is — after the same lead arguments
    /// and in the same working directory, both named in the `program` root, which the core resolves
    /// to the staged tree for the preflight — on both platforms, so what it reads is the agent's
    /// answer and not its interpreter's: a bare `--version` reaches Perl's own banner on Windows
    /// and the AppImage installer's on Linux. The banner is read by the kind's own reading.
    /// Verifies: CLT-glpi-agent-kind
    #[test]
    fn the_version_is_asked_of_the_agent_the_daemon_runs() {
        for windows in [false, true] {
            let (lead, working_dir) = lead(windows);
            let probe = probe(windows);
            let mut asked = lead.clone();
            asked.push(text("--version"));
            assert_eq!(probe.args, asked, "windows: {windows}");
            assert_eq!(probe.working_dir, working_dir, "windows: {windows}");
            assert_eq!(spec(windows).working_dir, working_dir, "windows: {windows}");
            assert!(probe.env.is_empty());
        }
        let process = Glpi
            .instantiate("glpi", toml::Table::new())
            .expect("instance")
            .process();
        let read = process.read_version.expect("the kind reads its banner");
        assert_eq!(read("GLPI Agent (1.19-1)\n").as_deref(), Some("1.19.0"));
    }

    /// The Linux invocation: the AppImage's entry point picks the agent by `--script`, and the
    /// program is the tree root itself, so the general working-directory derivation is right and
    /// the kind names none (`docs/artifacts/glpi-agent.md`).
    /// Verifies: CLT-glpi-agent-kind
    #[test]
    fn linux_runs_the_apprun_entry_point() {
        assert_eq!(lead(false), (vec![text("--script=glpi-agent")], None));
        #[cfg(not(windows))]
        {
            assert_eq!(Glpi.defaults().program, Some("AppRun"));
            assert_eq!(Glpi.defaults().program_path, Some("AppRun"));
        }
    }

    /// The Windows invocation: upstream's zip as published, so the program sits inside the bundled
    /// Perl and the four library roots plus the script path are what the portable launcher sets —
    /// including the working directory, the tree root, which the general derivation cannot supply
    /// here because the program is not at the tree root (`docs/artifacts/glpi-agent.md`).
    /// Verifies: CLT-glpi-agent-kind
    #[test]
    fn windows_runs_the_bundled_perl() {
        let (args, working_dir) = lead(true);
        assert_eq!(
            args,
            vec![
                text("-I"),
                rooted(Root::Program, "perl/agent"),
                text("-I"),
                rooted(Root::Program, "perl/site/lib"),
                text("-I"),
                rooted(Root::Program, "perl/vendor/lib"),
                text("-I"),
                rooted(Root::Program, "perl/lib"),
                rooted(Root::Program, "perl/bin/glpi-agent"),
            ]
        );
        assert_eq!(
            working_dir,
            Some(RootPath {
                root: Root::Program,
                path: String::new(),
            })
        );
        #[cfg(windows)]
        {
            assert_eq!(Glpi.defaults().program, Some("glpi-agent.exe"));
            assert_eq!(
                Glpi.defaults().program_path,
                Some("perl/bin/glpi-agent.exe")
            );
        }
    }

    /// The kind acts only through the host: every input reaches the host function of its name,
    /// the start and the apply on the derived invocation (CLT-plugins-act-through-the-core §1).
    /// Verifies: CLT-plugins-act-through-the-core, CLT-glpi-agent-kind
    #[tokio::test]
    async fn glpi_acts_only_through_the_host() {
        use crate::supervisor::port::recorded::Recorded;
        use crate::supervisor::port::Input;
        let mut instance = Glpi
            .instantiate("glpi", toml::Table::new())
            .expect("instance");
        let host = Recorded::default();
        for input in [
            Input::Start {
                entries: Vec::new(),
                now_unix_secs: 0,
            },
            Input::ApplyConfig {
                hash: vec![1],
                entries: Vec::new(),
            },
            Input::Uninstall,
        ] {
            instance.handle(input, &host).await.expect("handled");
        }
        let spec = spec(cfg!(windows));
        assert_eq!(
            host.calls(),
            vec![
                format!("start {spec:?}"),
                format!("apply_config [1] {:?}", Some(&spec)),
                "uninstall".to_string(),
            ]
        );
    }

    /// The banner `--version` prints names the version in parentheses, mostly in two parts and
    /// with the package revision of upstream's build, as the 1.19 AppImage's `GLPI Agent (1.19-1)`;
    /// it is reported as the upstream version without the revision, written as SemVer, which is
    /// the Package version of the release's first repack. A later repack keeps the banner, so
    /// after one the two differ, and the Server decides by `supervisor.package.version`.
    /// Verifies: CLT-glpi-agent-kind, PKG-versions-high-water-mark-floor
    #[test]
    fn the_version_banner_reads_as_the_package_version() {
        assert_eq!(
            version_of_banner("GLPI Agent (1.19-1)\n").as_deref(),
            Some("1.19.0")
        );
        assert_eq!(
            version_of_banner("GLPI Agent (1.19)\n").as_deref(),
            Some("1.19.0")
        );
        assert_eq!(
            version_of_banner("GLPI Agent (1.7.1-12)").as_deref(),
            Some("1.7.1")
        );
        assert_eq!(
            version_of_banner("GLPI Agent (1.7.1)").as_deref(),
            Some("1.7.1")
        );
        // What the probe hands over is stdout, then stderr; the comments upstream prints below
        // the banner, and Windows line ends, change nothing.
        assert_eq!(
            version_of_banner("GLPI Agent (1.19-1)\r\nProvided by GLPI\r\n ").as_deref(),
            Some("1.19.0")
        );
    }

    /// Only a banner of the agent's own shape, carrying a number a release tag could carry and at
    /// most a numeric package revision, reports a version: a later token is never read in its
    /// place, and no other suffix is guessed at — taken for a pre-release, it would rank below the
    /// release and hold every update back.
    /// Verifies: CLT-glpi-agent-kind
    #[test]
    fn a_banner_that_is_not_a_release_reports_no_version() {
        for none in [
            "GLPI Agent",
            "GLPI Agent ()",
            "GLPI Agent (dev)",
            "GLPI Agent (1)",
            "GLPI Agent (1-1)",
            "GLPI Agent (1.2.3.4)",
            "GLPI Agent (1.2.3.4-1)",
            "GLPI Agent (1.19-)",
            "GLPI Agent (1.19-dev)",
            "GLPI Agent (1.19-1-gabcdef)",
            "GLPI Agent (1.19-1.2)",
            "GLPI Agent (1.19+1)",
            "GLPI Agent (1.22-dev)",
            "GLPI Agent (v1.19)",
            "GLPI Agent (1.19) built 2.0.0",
            "Agent 2",
            // What the programs that share the agent's file print for a bare `--version`.
            "This is perl 5, version 38, subversion 2 (v5.38.2) built for MSWin32-x64-multi-thread",
            "GLPI Agent AppImage installer v1.19",
            // A version on a later line is not the banner's.
            "Can't locate setup.pm in @INC\nGLPI Agent (1.19)",
            "stub_agent version 9.9.9 (test build)",
        ] {
            assert_eq!(version_of_banner(none), None, "{none}");
        }
    }
}
