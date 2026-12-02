//! The install script and the winget manifest of a release (CLT-install-script-and-winget), run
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
        for real in ["mktemp", "rm", "sha256sum", "cut", "cat", "cp"] {
            let found = ["/usr/bin", "/bin"]
                .iter()
                .map(|d| Path::new(d).join(real))
                .find(|p| p.exists())
                .unwrap_or_else(|| panic!("{real} on this host"));
            std::os::unix::fs::symlink(found, bin.join(real)).expect("link");
        }
        let log = dir.path().join("log");
        let stub = |name: &str, body: &str| {
            let path = bin.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("stub");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        };
        stub(
            "uname",
            r#"case "$1" in -s) echo "${STUB_OS:-Linux}" ;; -m) echo "${STUB_MACHINE:-x86_64}" ;; esac"#,
        );
        stub("id", r#"echo "${STUB_UID:-0}""#);
        // `curl ... -o <file> <url>`: the file of that name from the release directory.
        stub(
            "curl",
            &format!(
                r#"echo "curl $*" >> {log:?}
while [ $# -gt 1 ]; do case "$1" in -o) out=$2; shift 2 ;; *) shift ;; esac; done
cp {files:?}/"${{1##*/}}" "$out""#
            ),
        );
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
/// host's architecture in each case (CLT-install-script-and-winget §2, §3).
// Verifies: CLT-install-script-and-winget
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
/// is installed, and the script fails (CLT-install-script-and-winget §4).
// Verifies: CLT-install-script-and-winget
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
/// reason, before anything is downloaded (CLT-install-script-and-winget §2).
// Verifies: CLT-install-script-and-winget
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
/// companions it was given and nothing else (CLT-install-script-and-winget §5).
// Verifies: CLT-install-script-and-winget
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
/// before anything is downloaded (CLT-install-script-and-winget §5).
// Verifies: CLT-install-script-and-winget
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
/// last line; a checksum missing from the list fails the render (CLT-install-script-and-winget
/// §1, §6).
// Verifies: CLT-install-script-and-winget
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
/// its `.wxs` states it, and the URL and checksum of the release's `.msi`
/// (CLT-install-script-and-winget §7, §8, CLT-msi-enrols-in-one-step §6).
// Verifies: CLT-install-script-and-winget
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
}
