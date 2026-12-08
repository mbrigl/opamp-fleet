//! The Windows install script of a release (CLT-install-script-holds-its-msi), read as the release
//! renders it.
//!
//! PowerShell is not on every machine that runs this suite, so these tests read the rendered text.
//! The `client-windows` job of `.github/workflows/checks.yml` runs the script.
//!
//! Not structural: it renders the release's install script and decides its text, a
//! behaviour of the release, not the code's structure.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const VERSION: &str = "1.2.3";
const BASE: &str = "https://github.com/owner/repo/releases/download/version/1.2.3";
/// The script's last line, which calls its one function with every parameter.
const CALL: &str = "Install-OpampFleet -Endpoint $Endpoint -NoSelfUpdate:$NoSelfUpdate -FleetFiles $FleetFiles -BootstrapPasswordFile $BootstrapPasswordFile -Proxy $Proxy -NoProxy $NoProxy -ProxyUsername $ProxyUsername -ProxyPasswordFile $ProxyPasswordFile";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    hex::encode(sha2::Sha256::digest(bytes))
}

fn render(checksums: &Path) -> Output {
    Command::new("bash")
        .arg(repo().join("packaging/install/render-ps1.sh"))
        .arg(VERSION)
        .arg(BASE)
        .arg(checksums)
        .output()
        .expect("render")
}

/// The script rendered from a release's checksum lines, which name the `.msi` among other files,
/// one of them in the `<hash> *<name>` form Git Bash writes.
fn rendered() -> (String, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    let msi = sha256(b"the msi");
    let sums = format!(
        "{}  supervisor_{VERSION}_linux_amd64.deb\n{msi} *supervisor_{VERSION}_windows_amd64.msi\n",
        sha256(b"the deb")
    );
    let checksums = dir.path().join("checksums");
    std::fs::write(&checksums, sums).expect("checksums");
    let output = render(&checksums);
    assert!(output.status.success(), "{output:?}");
    (String::from_utf8(output.stdout).expect("utf-8"), msi)
}

/// The release run writes its version, its URL and the `.msi`'s SHA-256 into the script, and a
/// release without the `.msi`'s checksum renders nothing (CLT-install-script-holds-its-msi §1).
// Verifies: CLT-install-script-holds-its-msi
#[test]
fn the_rendered_script_names_the_release_and_its_checksum() {
    let (script, msi) = rendered();
    for placeholder in ["@VERSION@", "@BASE_URL@", "@SHA256_MSI@"] {
        assert!(
            !script.contains(placeholder),
            "{placeholder} filled: {script}"
        );
    }
    for line in [
        format!("$Version = '{VERSION}'"),
        format!("$BaseUrl = '{BASE}'"),
        format!("$Sha256Msi = '{msi}'"),
    ] {
        assert!(script.lines().any(|l| l == line), "{line} in {script}");
    }
    assert!(
        script.contains("$name = \"supervisor_${Version}_windows_amd64.msi\""),
        "{script}"
    );

    let dir = tempfile::tempdir().expect("tempdir");
    let partial = dir.path().join("partial");
    std::fs::write(
        &partial,
        format!("{msi}  supervisor_{VERSION}_linux_amd64.deb\n"),
    )
    .expect("partial");
    let output = render(&partial);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
}

/// At the top level the script only binds its parameters, assigns string literals and defines one
/// function, which its last line calls. A script cut off anywhere earlier runs nothing
/// (CLT-install-script-holds-its-msi §5).
// Verifies: CLT-install-script-holds-its-msi
#[test]
fn the_body_is_one_function_called_on_the_last_line() {
    let (script, _) = rendered();
    let last = script.lines().rev().find(|l| !l.trim().is_empty());
    assert_eq!(last, Some(CALL));

    let mut functions = 0;
    let mut in_param = false;
    let mut runs = Vec::new();
    for line in script.lines() {
        if line.is_empty() || line.starts_with([' ', '\t', '#']) {
            continue;
        }
        if in_param {
            in_param = line != ")";
            continue;
        }
        if line == "param(" {
            in_param = true;
        } else if line.starts_with("function ") {
            assert_eq!(line, "function Install-OpampFleet {");
            functions += 1;
        } else if line != "}" && !is_literal_assignment(line) {
            runs.push(line);
        }
    }
    assert_eq!(functions, 1, "one function: {script}");
    assert_eq!(runs, [CALL], "nothing else runs at the top");
}

/// `$Name = '<text>'`: a single-quoted string, which PowerShell expands nothing in.
fn is_literal_assignment(line: &str) -> bool {
    let Some((name, value)) = line.split_once(" = ") else {
        return false;
    };
    name.strip_prefix('$')
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric()))
        && value.len() >= 2
        && value.starts_with('\'')
        && value.ends_with('\'')
        && !value[1..value.len() - 1].contains('\'')
}

/// The parameters of the script's top-level `param(...)` block, by name, each with its type.
fn parameters(script: &str) -> Vec<String> {
    script
        .lines()
        .skip_while(|line| *line != "param(")
        .skip(1)
        .take_while(|line| *line != ")")
        .map(|line| line.trim().trim_end_matches(',').to_string())
        .collect()
}

/// The script takes the fleet's files and the password file as paths, `-FleetFiles <dir>` and
/// `-BootstrapPasswordFile <file>`, beside `-Endpoint` and `-NoSelfUpdate`, and hands each to its
/// one function; it takes no password (CLT-msi-enrols-in-one-step §2 and §5).
// Verifies: CLT-msi-enrols-in-one-step
#[test]
fn the_rendered_script_declares_the_fleet_files_and_the_password_file() {
    let (script, _) = rendered();
    assert_eq!(
        parameters(&script),
        [
            "[string]$Endpoint = ''",
            "[switch]$NoSelfUpdate",
            "[string]$FleetFiles = ''",
            "[string]$BootstrapPasswordFile = ''",
            "[string]$Proxy = ''",
            "[string]$NoProxy = ''",
            "[string]$ProxyUsername = ''",
            "[string]$ProxyPasswordFile = ''",
        ],
        "{script}"
    );
    for passed in [
        "-FleetFiles $FleetFiles",
        "-BootstrapPasswordFile $BootstrapPasswordFile",
    ] {
        assert!(CALL.contains(passed), "{passed} in {CALL}");
    }
    for property in ["FLEETFILES=", "BOOTSTRAPPASSWORDFILE="] {
        assert!(script.contains(property), "{property} in {script}");
    }
}

/// The script takes `-Proxy`, `-NoProxy`, `-ProxyUsername` and `-ProxyPasswordFile`, downloads
/// through the proxy with `Invoke-WebRequest -Proxy`, with `-ProxyCredential` only for a loopback
/// IP literal, passes the four properties on with `-Endpoint`, and takes no password
/// (CLT-proxy-tunnel-in-fleet-transport §10).
// Verifies: CLT-proxy-tunnel-in-fleet-transport
#[test]
fn the_rendered_script_takes_the_proxy_and_downloads_through_it() {
    let (script, _) = rendered();
    for passed in [
        "-Proxy $Proxy",
        "-NoProxy $NoProxy",
        "-ProxyUsername $ProxyUsername",
        "-ProxyPasswordFile $ProxyPasswordFile",
    ] {
        assert!(CALL.contains(passed), "{passed} in {CALL}");
    }
    for property in ["PROXY=", "NOPROXY=", "PROXYUSERNAME=", "PROXYPASSWORDFILE="] {
        assert!(script.contains(property), "{property} in {script}");
    }
    for text in [
        "Invoke-WebRequest -Uri $url -OutFile $file -UseBasicParsing @through",
        "$through['Proxy'] = $Proxy",
        "$through['ProxyCredential'] = $credential",
        "[Net.IPAddress]::IsLoopback($address)",
        "Get-Content -LiteralPath $ProxyPasswordFile -TotalCount 1 -Encoding UTF8",
        "$form = $proxyHost -cmatch \"^$octet(\\.$octet){3}\\z\"",
    ] {
        assert!(script.contains(text), "{text} in {script}");
    }
    assert!(
        !parameters(&script)
            .iter()
            .any(|p| p.contains("$Password") || p.contains("$ProxyPassword ")),
        "no parameter takes a password"
    );
}
