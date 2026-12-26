//! The install script and the winget manifest of a release (CLT-install-uninstall-scripts), run
//! and read as the release renders them.
//!
//! The script runs under `/bin/sh` with a `PATH` of stubs alone: `uname`, `id`, the package
//! managers, `curl` and `opamp-fleet` record what they are asked and answer as a host would, so a
//! test decides which host the script believes it is on. The few real tools the script needs
//! (`mktemp`, `rm`, `sha256sum`, `cut`, `cat`, and `cp` for the `curl` stub) are linked in beside
//! them.
//!
//! Not structural: it renders the release's install script and runs it under stubs, a
//! behaviour of the release, not the code's structure.
#![cfg(unix)]

#[path = "../../hivevm-transport/src/client/connect_proxy.rs"]
mod connect_proxy;

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const VERSION: &str = "1.2.3";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The four Linux packages of a release, as files with distinct contents.
const PACKAGES: [(&str, &str); 4] = [
    ("amd64", "deb"),
    ("arm64", "deb"),
    ("amd64", "rpm"),
    ("arm64", "rpm"),
];

fn package_name(arch: &str, format: &str) -> String {
    format!("supervisor_{VERSION}_linux_{arch}.{format}")
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    hex::encode(sha2::Sha256::digest(bytes))
}

/// A host the script runs on: the release's files to download, the stubs, and their log.
struct Host {
    dir: tempfile::TempDir,
    script: PathBuf,
}

impl Host {
    /// A release of the four packages, its script rendered from their checksums, and a host
    /// with `tools` beside the stubs every host has.
    fn new(tools: &[&str]) -> Host {
        Host::build(tools, &[])
    }

    /// [`Host::new`], with `fetchers`, `curl` or `wget`, the host's real ones in place of the
    /// `curl` stub. Every real tool then records what it is asked before it runs, as the stubs
    /// do, so the log holds the command line of every process the script starts.
    fn with_real(tools: &[&str], fetchers: &[&str]) -> Host {
        Host::build(tools, fetchers)
    }

    fn build(tools: &[&str], fetchers: &[&str]) -> Host {
        let dir = tempfile::tempdir().expect("tempdir");
        let files = dir.path().join("release");
        std::fs::create_dir_all(&files).expect("release dir");
        let mut sums = String::new();
        for (arch, format) in PACKAGES {
            let name = package_name(arch, format);
            let bytes = format!("the {format} for {arch}").into_bytes();
            sums.push_str(&format!("{}  {name}\n", sha256(&bytes)));
            std::fs::write(files.join(&name), bytes).expect("package");
        }
        let checksums = dir.path().join("checksums");
        std::fs::write(&checksums, sums).expect("checksums");
        let rendered = render(&checksums);
        assert!(rendered.status.success(), "{rendered:?}");
        let script = dir.path().join("install.sh");
        std::fs::write(&script, &rendered.stdout).expect("script");

        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).expect("bin");
        let log = dir.path().join("log");
        let stub = |name: &str, body: &str| {
            let path = bin.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("stub");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        };
        let reals = ["mktemp", "rm", "sha256sum", "cut", "cat", "cp"];
        for real in reals.iter().chain(fetchers) {
            let found = ["/usr/bin", "/bin"]
                .iter()
                .map(|d| Path::new(d).join(real))
                .find(|p| p.exists())
                .unwrap_or_else(|| panic!("{real} on this host"));
            if fetchers.is_empty() {
                std::os::unix::fs::symlink(found, bin.join(real)).expect("link");
            } else {
                stub(
                    real,
                    &format!(r#"echo "{real} $*" >> {log:?}; exec {found:?} "$@""#),
                );
            }
        }
        stub(
            "uname",
            r#"case "$1" in -s) echo "${STUB_OS:-Linux}" ;; -m) echo "${STUB_MACHINE:-x86_64}" ;; esac"#,
        );
        stub("id", r#"echo "${STUB_UID:-0}""#);
        // `curl ... -o <file> <url>`: the file of that name from the release directory.
        if fetchers.is_empty() {
            stub(
                "curl",
                &format!(
                    r#"echo "curl $*" >> {log:?}
while [ $# -gt 1 ]; do case "$1" in -o) out=$2; shift 2 ;; *) shift ;; esac; done
cp {files:?}/"${{1##*/}}" "$out""#
                ),
            );
        }
        for tool in tools {
            stub(tool, &format!(r#"echo "{tool} $*" >> {log:?}"#));
        }
        Host { dir, script }
    }

    fn run(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        let mut command = Command::new("/bin/sh");
        command
            .arg(&self.script)
            .args(args)
            .env_clear()
            .env("PATH", self.dir.path().join("bin"));
        for (key, value) in env {
            command.env(key, value);
        }
        command.output().expect("run the script")
    }

    /// What the stubs were asked, one line each.
    fn log(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.path().join("log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn release(&self) -> PathBuf {
        self.dir.path().join("release")
    }
}

fn render(checksums: &Path) -> Output {
    Command::new("bash")
        .arg(repo().join("packaging/install/render.sh"))
        .arg(VERSION)
        .arg("https://github.com/owner/repo/releases/download/version/1.2.3")
        .arg(checksums)
        .output()
        .expect("render")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The `.deb` where `dpkg` exists, installed with `apt-get`, which resolves its dependencies, and
/// with `dpkg -i` without it; the `.rpm` with `rpm -U` where only `rpm` exists. The package of the
/// host's architecture in each case (CLT-install-uninstall-scripts §2, §3).
// Verifies: CLT-install-uninstall-scripts
#[test]
fn the_script_installs_the_deb_where_dpkg_exists_else_the_rpm() {
    let host = Host::new(&["dpkg", "apt-get", "rpm"]);
    let output = host.run(&[], &[]);
    assert!(output.status.success(), "{}", stderr(&output));
    let log = host.log();
    assert!(
        log.iter().any(|l| l.starts_with("curl ")
            && l.contains("--proto =https")
            && l.ends_with(&format!("/{}", package_name("amd64", "deb")))),
        "over HTTPS alone (§4): {log:?}"
    );
    assert!(
        log.iter()
            .any(|l| l.starts_with("apt-get install -y /")
                && l.ends_with(&package_name("amd64", "deb"))),
        "{log:?}"
    );
    assert!(!log.iter().any(|l| l.starts_with("rpm ")), "{log:?}");
    assert!(
        !log.iter().any(|l| l.starts_with("opamp-fleet ")),
        "{log:?}"
    );

    let host = Host::new(&["dpkg"]);
    let output = host.run(&[], &[("STUB_MACHINE", "aarch64")]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        host.log()
            .iter()
            .any(|l| l.starts_with("dpkg -i /") && l.ends_with(&package_name("arm64", "deb"))),
        "{:?}",
        host.log()
    );

    let host = Host::new(&["rpm"]);
    let output = host.run(&[], &[]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        host.log()
            .iter()
            .any(|l| l.starts_with("rpm -U --replacepkgs /")
                && l.ends_with(&package_name("amd64", "rpm"))),
        "{:?}",
        host.log()
    );

    let host = Host::new(&[]);
    let output = host.run(&[], &[]);
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains(&format!("supervisor_{VERSION}_linux_amd64.tar.gz")),
        "{}",
        stderr(&output)
    );
}

/// A package whose bytes do not match the checksum written into the script is removed, nothing
/// is installed, and the script fails (CLT-install-uninstall-scripts §4).
// Verifies: CLT-install-uninstall-scripts
#[test]
fn a_package_that_does_not_match_its_checksum_is_not_installed() {
    let host = Host::new(&["dpkg", "apt-get"]);
    std::fs::write(
        host.release().join(package_name("amd64", "deb")),
        b"something else",
    )
    .expect("tamper");
    let output = host.run(&[], &[]);
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("does not match its checksum"),
        "{}",
        stderr(&output)
    );
    let log = host.log();
    assert!(!log.iter().any(|l| l.starts_with("apt-get")), "{log:?}");
    assert!(!log.iter().any(|l| l.starts_with("dpkg")), "{log:?}");
}

/// Another system, another architecture and a user other than root are each refused, naming the
/// reason, before anything is downloaded (CLT-install-uninstall-scripts §2).
// Verifies: CLT-install-uninstall-scripts
#[test]
fn the_script_refuses_another_architecture_and_a_user_other_than_root() {
    for (env, why) in [
        (("STUB_OS", "Darwin"), "installs on Linux"),
        (("STUB_MACHINE", "riscv64"), "no package for riscv64"),
        (("STUB_UID", "1000"), "run it as root"),
    ] {
        let host = Host::new(&["dpkg", "apt-get"]);
        let output = host.run(&[], &[env]);
        assert!(!output.status.success(), "{env:?}");
        assert!(
            stderr(&output).contains(why),
            "{env:?}: {}",
            stderr(&output)
        );
        if env.0 != "STUB_UID" {
            assert!(
                stderr(&output).contains(&format!("supervisor_{VERSION}_<os>_<arch>.tar.gz")),
                "names the release's archives: {}",
                stderr(&output)
            );
        }
        assert!(host.log().is_empty(), "{env:?}: {:?}", host.log());
    }
}

/// `--endpoint` runs `opamp-fleet service install --endpoint` after the package, with the
/// companions it was given and nothing else (CLT-install-uninstall-scripts §5).
// Verifies: CLT-install-uninstall-scripts
#[test]
fn endpoint_and_its_companions_pass_on_to_service_install() {
    let host = Host::new(&["dpkg", "apt-get", "opamp-fleet"]);
    let output = host.run(
        &[
            "--endpoint",
            "wss://fleet.example:4320/v1/opamp",
            "--fleet-files",
            "/root/fleet",
            "--bootstrap-password-file",
            "/root/fleet/bootstrap.pass",
            "--no-self-update",
        ],
        &[],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let log = host.log();
    let install = log
        .iter()
        .position(|l| l.starts_with("apt-get"))
        .expect("installed");
    let configure = log
        .iter()
        .position(|l| l.starts_with("opamp-fleet"))
        .expect("configured");
    assert!(install < configure, "the package first: {log:?}");
    assert_eq!(
        log[configure],
        "opamp-fleet service install --endpoint wss://fleet.example:4320/v1/opamp \
         --fleet-files /root/fleet --bootstrap-password-file /root/fleet/bootstrap.pass \
         --no-self-update"
    );

    let host = Host::new(&["dpkg", "apt-get", "opamp-fleet"]);
    let output = host.run(&["--endpoint", "https://fleet.example/v1/opamp"], &[]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        host.log().contains(
            &"opamp-fleet service install --endpoint https://fleet.example/v1/opamp".to_string()
        ),
        "{:?}",
        host.log()
    );
    assert!(
        !host.log().iter().any(|l| l.contains("systemctl")),
        "it starts no service"
    );
}

/// A companion of `--endpoint` without it, or an option the script does not know, is refused
/// before anything is downloaded (CLT-install-uninstall-scripts §5).
// Verifies: CLT-install-uninstall-scripts
#[test]
fn companions_without_an_endpoint_are_refused_before_any_download() {
    for args in [
        &["--no-self-update"][..],
        &["--fleet-files", "/root/fleet"][..],
        &["--bootstrap-password-file", "/root/pass"][..],
        &["--start"][..],
    ] {
        let host = Host::new(&["dpkg", "apt-get", "opamp-fleet"]);
        let output = host.run(args, &[]);
        assert!(!output.status.success(), "{args:?}");
        assert!(host.log().is_empty(), "{args:?}: {:?}", host.log());
    }
}

/// The rendered script names its release, carries the four checksums, and runs only from its
/// last line; a checksum missing from the list fails the render (CLT-install-uninstall-scripts
/// §1, §10).
// Verifies: CLT-install-uninstall-scripts
#[test]
fn the_rendered_script_names_its_release_and_runs_only_on_its_last_line() {
    let host = Host::new(&[]);
    let script = std::fs::read_to_string(&host.script).expect("script");
    for placeholder in ["@VERSION@", "@BASE_URL@", "@SHA256_"] {
        assert!(
            !script.contains(placeholder),
            "{placeholder} filled: {script}"
        );
    }
    assert!(script.contains(&format!("VERSION='{VERSION}'")));
    assert!(
        script.contains("BASE_URL='https://github.com/owner/repo/releases/download/version/1.2.3'")
    );
    for (arch, format) in PACKAGES {
        let bytes = std::fs::read(host.release().join(package_name(arch, format))).expect("pkg");
        assert!(script.contains(&sha256(&bytes)), "{arch} {format}");
    }
    let last = script.lines().rev().find(|l| !l.trim().is_empty());
    assert_eq!(last, Some("main \"$@\""));
    let top_level_calls: Vec<&str> = script
        .lines()
        .filter(|l| !l.starts_with([' ', '\t', '#', '}']) && !l.is_empty())
        .filter(|l| !l.contains("()") && !l.contains('=') && !l.starts_with("set -eu"))
        .collect();
    assert_eq!(
        top_level_calls,
        ["main \"$@\""],
        "nothing else runs at the top"
    );

    let partial = host.dir.path().join("partial");
    std::fs::write(&partial, "0000  nothing\n").expect("partial");
    let rendered = render(&partial);
    assert_eq!(rendered.status.code(), Some(1), "{rendered:?}");
}

/// The three winget files carry every field the 1.28.0 schema requires, the `.msi`'s identity as
/// its `.wxs` states it, and the URL and checksum of the release's `.msi`. The manifest sets no
/// property of the `.msi`, and the manual passes them with `--custom`: an enrolment's three, and
/// `SELFUPDATE=0` (CLT-install-uninstall-scripts §16 to §18).
// Verifies: CLT-install-uninstall-scripts
#[test]
fn the_winget_manifest_carries_every_required_field_and_the_msi_identity() {
    let out = tempfile::tempdir().expect("tempdir");
    let url = "https://github.com/owner/repo/releases/download/version/1.2.3/supervisor_1.2.3_windows_amd64.msi";
    let sha = "ab".repeat(32);
    let rendered = Command::new("bash")
        .arg(repo().join("packaging/winget/render.sh"))
        .args([VERSION, url, &sha])
        .arg(out.path())
        .output()
        .expect("render");
    assert!(rendered.status.success(), "{rendered:?}");
    let read = |name: &str| std::fs::read_to_string(out.path().join(name)).expect(name);
    let field = |text: &str, key: &str| -> Option<String> {
        text.lines()
            .map(|l| l.trim_start_matches("- ").trim())
            .find_map(|l| l.strip_prefix(&format!("{key}: ")))
            .map(|v| v.trim_matches('\'').to_string())
    };
    let wxs =
        std::fs::read_to_string(repo().join("packaging/windows/supervisor.wxs")).expect("wxs");

    let required: [(&str, &[&str]); 3] = [
        (
            "OpAMPFleet.Agent.yaml",
            &[
                "PackageIdentifier",
                "PackageVersion",
                "DefaultLocale",
                "ManifestType",
                "ManifestVersion",
            ],
        ),
        (
            "OpAMPFleet.Agent.installer.yaml",
            &[
                "PackageIdentifier",
                "PackageVersion",
                "InstallerType",
                "Architecture",
                "InstallerUrl",
                "InstallerSha256",
                "ManifestType",
                "ManifestVersion",
            ],
        ),
        (
            "OpAMPFleet.Agent.locale.en-US.yaml",
            &[
                "PackageIdentifier",
                "PackageVersion",
                "PackageLocale",
                "Publisher",
                "PackageName",
                "License",
                "ShortDescription",
                "ManifestType",
                "ManifestVersion",
            ],
        ),
    ];
    for (file, keys) in required {
        let text = read(file);
        assert!(!text.contains('@'), "every placeholder filled in {file}");
        for key in keys {
            assert!(
                field(&text, key).is_some_and(|v| !v.is_empty()),
                "{key} in {file}"
            );
        }
        assert_eq!(
            field(&text, "PackageIdentifier").as_deref(),
            Some("OpAMPFleet.Agent")
        );
        assert_eq!(field(&text, "PackageVersion").as_deref(), Some(VERSION));
        assert_eq!(field(&text, "ManifestVersion").as_deref(), Some("1.28.0"));
    }

    let installer = read("OpAMPFleet.Agent.installer.yaml");
    for (key, value) in [
        ("InstallerType", "wix"),
        ("Scope", "machine"),
        ("ElevationRequirement", "elevationRequired"),
        ("Architecture", "x64"),
        ("InstallerUrl", url),
    ] {
        assert_eq!(field(&installer, key).as_deref(), Some(value), "{key}");
    }
    assert_eq!(
        field(&installer, "InstallerSha256").as_deref(),
        Some(sha.to_uppercase().as_str())
    );
    assert!(
        field(&installer, "ProductCode").is_none(),
        "a new one every build"
    );
    assert!(
        field(&installer, "InstallerSwitches").is_none(),
        "no endpoint is set"
    );
    let upgrade = field(&installer, "UpgradeCode").expect("UpgradeCode");
    assert!(
        wxs.contains(&format!(
            "UpgradeCode=\"{}\"",
            upgrade.trim_matches(['{', '}'])
        )),
        "{upgrade} is the .wxs's"
    );

    let locale = read("OpAMPFleet.Agent.locale.en-US.yaml");
    let publisher = field(&locale, "Publisher").expect("Publisher");
    let name = field(&locale, "PackageName").expect("PackageName");
    assert!(
        wxs.contains(&format!("Manufacturer=\"{publisher}\"")),
        "{publisher}"
    );
    assert!(wxs.contains(&format!("<Package Name=\"{name}\"")), "{name}");
    assert_eq!(field(&locale, "License").as_deref(), Some("Apache-2.0"));

    for file in [
        "OpAMPFleet.Agent.yaml",
        "OpAMPFleet.Agent.installer.yaml",
        "OpAMPFleet.Agent.locale.en-US.yaml",
    ] {
        // The fields alone: a comment of the manifest may name `--custom` for a reader.
        let text: String = read(file)
            .lines()
            .filter(|l| !l.trim_start().starts_with('#'))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !text.contains("InstallerSwitches"),
            "{file} passes no switch to the .msi"
        );
        for property in [
            "INSTALLFOLDER",
            "ENDPOINT",
            "SELFUPDATE",
            "FLEETFILES",
            "BOOTSTRAPPASSWORDFILE",
        ] {
            assert!(!text.contains(property), "{file} sets no {property}");
        }
    }
    let manual = std::fs::read_to_string(repo().join("docs/manual/client-install-packages.md"))
        .expect("manual");
    let enrolment = r#"winget install OpAMPFleet.Agent --custom "ENDPOINT=<URL> FLEETFILES=<dir> BOOTSTRAPPASSWORDFILE=<file>""#;
    assert!(manual.contains(enrolment), "the manual shows {enrolment}");
    assert!(
        manual.lines().any(
            |l| l.contains(r#"winget install OpAMPFleet.Agent --custom ""#)
                && l.contains("SELFUPDATE=0")
        ),
        "the manual passes SELFUPDATE=0 with --custom"
    );
}

/// The proxy's password in the tests below, which no command line may hold.
const PROXY_PASSWORD: &str = "pr0xy \"script\" \\ pw";
/// `Basic` of `fleet:` and [`PROXY_PASSWORD`].
const PROXY_BASIC: &str = "Basic ZmxlZXQ6cHIweHkgInNjcmlwdCIgXCBwdw==";

/// A password file holding [`PROXY_PASSWORD`] on its first line, after a UTF-8 byte order mark,
/// with a CRLF and a second line.
fn proxy_password_file(host: &Host) -> String {
    let file = host.dir.path().join("proxy.pass");
    std::fs::write(&file, format!("\u{feff}{PROXY_PASSWORD}\r\nsecond line\n")).expect("password");
    file.display().to_string()
}

/// `--proxy`, `--no-proxy`, `--proxy-username` and `--proxy-password-file` pass on to `service
/// install` beside `--endpoint`, and the fetch goes through the proxy with the credential on
/// curl's stdin: no command line holds the password (CLT-proxy-tunnel-in-fleet-transport §10).
// Verifies: CLT-proxy-tunnel-in-fleet-transport
#[test]
fn the_proxy_options_pass_on_to_service_install() {
    let host = Host::new(&["dpkg", "apt-get", "opamp-fleet"]);
    let password_file = proxy_password_file(&host);
    let output = host.run(
        &[
            "--endpoint",
            "wss://fleet.example:4320/v1/opamp",
            "--proxy",
            "http://127.0.0.1:3128",
            "--no-proxy",
            "fleet.lan,10.0.0.0/8",
            "--proxy-username",
            "fleet",
            "--proxy-password-file",
            &password_file,
        ],
        &[],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let log = host.log();
    assert!(
        log.iter().any(|l| l.starts_with("curl ")
            && l.contains("--proto =https --proxy http://127.0.0.1:3128 --noproxy  -K - -o")),
        "{log:?}"
    );
    assert!(
        log.contains(&format!(
            "opamp-fleet service install --endpoint wss://fleet.example:4320/v1/opamp \
             --proxy http://127.0.0.1:3128 --no-proxy fleet.lan,10.0.0.0/8 \
             --proxy-username fleet --proxy-password-file {password_file}"
        )),
        "{log:?}"
    );
    assert!(
        !log.iter().any(|l| l.contains("pr0xy")),
        "a command line holds the password: {log:?}"
    );
    assert!(!stderr(&output).contains("pr0xy"), "{}", stderr(&output));
}

/// Runs the script on `host` with `args` against a release under `.invalid`, which only the
/// proxy can reach, on a blocking thread beside the runtime the proxy runs on.
async fn run_fetching(host: Host, args: Vec<String>) -> (Host, Output) {
    tokio::task::spawn_blocking(move || {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = host.run(
            &args,
            &[("OPAMP_FLEET_DOWNLOAD_BASE", "https://release.invalid/v")],
        );
        (host, output)
    })
    .await
    .expect("the script ran")
}

/// With `--proxy`, the script's own fetch goes through the proxy by `CONNECT` with the host's
/// real `curl`, and with its real `wget` where `curl` is missing: the proxy is asked for the
/// release's host, and its refusal fails the script before anything is installed
/// (CLT-proxy-tunnel-in-fleet-transport §10).
// Verifies: CLT-proxy-tunnel-in-fleet-transport
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_fetch_goes_through_the_proxy_with_curl_and_with_wget() {
    for fetcher in ["curl", "wget"] {
        let proxy = connect_proxy::RecordingProxy::start(connect_proxy::Answer::Raw(
            b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n".to_vec(),
        ))
        .await;
        let host = Host::with_real(&["dpkg", "apt-get"], &[fetcher]);
        let (host, output) = run_fetching(host, vec!["--proxy".into(), proxy.url()]).await;
        assert!(!output.status.success(), "{fetcher}: {}", stderr(&output));
        assert_eq!(
            proxy.targets(),
            ["release.invalid:443"],
            "{fetcher}: {}",
            stderr(&output)
        );
        assert_eq!(proxy.authorizations(), [None], "{fetcher}");
        let log = host.log();
        assert!(log.iter().any(|l| l.starts_with(fetcher)), "{log:?}");
        assert!(!log.iter().any(|l| l.starts_with("apt-get")), "{log:?}");
    }
}

/// A username and a password file send Basic for the script's fetch to a proxy on a loopback IP
/// literal, and no command line of a process the script starts holds the password. To a proxy
/// elsewhere, a name included, the script fails before it fetches, naming the loopback rule
/// (CLT-proxy-tunnel-in-fleet-transport §7, §10).
// Verifies: CLT-proxy-tunnel-in-fleet-transport
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn basic_goes_to_a_loopback_proxy_alone_and_on_no_command_line() {
    let proxy = connect_proxy::RecordingProxy::start(connect_proxy::Answer::Raw(
        b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n".to_vec(),
    ))
    .await;
    let host = Host::with_real(&["dpkg", "apt-get"], &["curl"]);
    let password_file = proxy_password_file(&host);
    let (host, output) = run_fetching(
        host,
        vec![
            "--proxy".into(),
            proxy.url(),
            "--proxy-username".into(),
            "fleet".into(),
            "--proxy-password-file".into(),
            password_file.clone(),
        ],
    )
    .await;
    assert!(!output.status.success(), "{}", stderr(&output));
    assert_eq!(
        proxy.targets(),
        ["release.invalid:443"],
        "{}",
        stderr(&output)
    );
    assert_eq!(
        proxy.authorizations(),
        [Some(PROXY_BASIC.to_string())],
        "the first line of the file, its byte order mark and its CR dropped"
    );
    let log = host.log();
    assert!(log.iter().any(|l| l.starts_with("mktemp")), "{log:?}");
    assert!(
        !log.iter().any(|l| l.contains("pr0xy")),
        "a command line holds the password: {log:?}"
    );
    assert!(!stderr(&output).contains("pr0xy"), "{}", stderr(&output));

    for elsewhere in [
        "http://proxy.corp:3128",
        "http://localhost:3128",
        "http://10.0.0.1:3128",
        "http://[::1]:1@evil.example:80",
        "http://127.999.0.1:3128",
    ] {
        let host = Host::with_real(&["dpkg", "apt-get"], &["curl"]);
        let password_file = proxy_password_file(&host);
        let output = host.run(
            &[
                "--proxy",
                elsewhere,
                "--proxy-username",
                "fleet",
                "--proxy-password-file",
                &password_file,
            ],
            &[],
        );
        assert!(!output.status.success(), "{elsewhere}");
        assert!(
            stderr(&output).contains("loopback IP literal"),
            "{elsewhere}: {}",
            stderr(&output)
        );
        assert!(host.log().is_empty(), "{elsewhere}: {:?}", host.log());
    }
}

/// With a username and a password file and only `wget` on the host, the script fails before it
/// fetches, naming `curl`: `wget` takes the password on its command line
/// (CLT-proxy-tunnel-in-fleet-transport §10).
// Verifies: CLT-proxy-tunnel-in-fleet-transport
#[test]
fn basic_with_wget_alone_fails_naming_curl() {
    let host = Host::with_real(&["dpkg", "apt-get"], &["wget"]);
    let password_file = proxy_password_file(&host);
    let output = host.run(
        &[
            "--proxy",
            "http://127.0.0.1:3128",
            "--proxy-username",
            "fleet",
            "--proxy-password-file",
            &password_file,
        ],
        &[],
    );
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("needs curl"),
        "{}",
        stderr(&output)
    );
    assert!(host.log().is_empty(), "{:?}", host.log());
}

/// Without `--endpoint`, `--proxy` serves the fetch alone, its credential too, and nothing is
/// passed on; a companion of `--proxy` without it, half of Basic, a proxy URL of another form,
/// and a password file without a password are refused before any download
/// (CLT-proxy-tunnel-in-fleet-transport §10).
// Verifies: CLT-proxy-tunnel-in-fleet-transport
#[test]
fn the_proxy_without_an_endpoint_serves_the_fetch_alone() {
    let host = Host::new(&["dpkg", "apt-get", "opamp-fleet"]);
    let password_file = proxy_password_file(&host);
    let output = host.run(
        &[
            "--proxy",
            "http://[::1]:3128",
            "--proxy-username",
            "fleet",
            "--proxy-password-file",
            &password_file,
        ],
        &[],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let log = host.log();
    assert!(
        log.iter()
            .any(|l| l.starts_with("curl ") && l.contains("--proxy http://[::1]:3128")),
        "{log:?}"
    );
    assert!(log.iter().any(|l| l.starts_with("apt-get")), "{log:?}");
    assert!(!log.iter().any(|l| l.starts_with("opamp-fleet")), "{log:?}");

    let empty = host.dir.path().join("empty.pass");
    std::fs::write(&empty, "\nsecond line\n").expect("empty");
    let empty = empty.display().to_string();
    for args in [
        &["--no-proxy", "fleet.lan"][..],
        &[
            "--proxy-username",
            "fleet",
            "--proxy-password-file",
            &password_file,
        ][..],
        &[
            "--proxy",
            "http://127.0.0.1:3128",
            "--proxy-username",
            "fleet",
        ][..],
        &[
            "--proxy",
            "http://127.0.0.1:3128",
            "--proxy-password-file",
            &password_file,
        ][..],
        &["--proxy", "https://127.0.0.1:3128"][..],
        &["--proxy", "127.0.0.1:3128"][..],
        &[
            "--proxy",
            "http://127.0.0.1:3128",
            "--proxy-username",
            "fleet",
            "--proxy-password-file",
            &empty,
        ][..],
    ] {
        let host = Host::new(&["dpkg", "apt-get", "opamp-fleet"]);
        let output = host.run(args, &[]);
        assert!(!output.status.success(), "{args:?}");
        assert!(host.log().is_empty(), "{args:?}: {:?}", host.log());
    }
}

/// A `--proxy` that is not exactly `http://<host>:<port>` with an optional `/`, the host a name,
/// an IPv4 literal of four octets or a bracketed IPv6 literal and the port 1 to 65535, fails
/// before anything is fetched: user information, a path, a query, a fragment, an address of
/// another form and a port out of range (CLT-proxy-tunnel-in-fleet-transport §1, §10).
// Verifies: CLT-proxy-tunnel-in-fleet-transport
#[test]
fn a_malformed_proxy_fails_before_any_fetch() {
    for proxy in [
        "http://user:secret@127.0.0.1:3128",
        "http://[::1]:1@evil.example:80",
        "http://127.0.0.1:3128/path",
        "http://127.0.0.1:3128?q=1",
        "http://127.0.0.1:3128#f",
        "http://127.999.0.1:3128",
        "http://127.1:3128",
        "http://2130706433:3128",
        "http://proxy.corp",
        "http://proxy.corp:0",
        "http://proxy.corp:65536",
        "http://proxy.corp:03128",
        "http://[zz]:3128",
        "http://-proxy.corp:3128",
    ] {
        let host = Host::new(&["dpkg", "apt-get", "opamp-fleet"]);
        let output = host.run(&["--proxy", proxy], &[]);
        assert!(!output.status.success(), "{proxy}");
        assert!(
            stderr(&output).contains("--proxy takes http://<host>:<port>"),
            "{proxy}: {}",
            stderr(&output)
        );
        assert!(host.log().is_empty(), "{proxy}: {:?}", host.log());
    }
    for proxy in [
        "http://127.0.0.1:3128/",
        "http://[fd00::1]:3128",
        "http://proxy.corp:65535",
    ] {
        let host = Host::new(&["dpkg", "apt-get"]);
        let output = host.run(&["--proxy", proxy], &[]);
        assert!(output.status.success(), "{proxy}: {}", stderr(&output));
    }
}
