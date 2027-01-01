//! Structural: reads the operator tool's manifest and the workspace's graph.
//!
//! The operator tool depends on neither end (DEV-libraries-packaged-before-published §6).
//!
//! What it shares with the Client is in the libraries and the contract, so its `[dependencies]`, in
//! every target table, name neither `fleet-agent` nor `fleet-server`. They name no `hivevm-opamp`
//! or `hivevm-opamp-connect` either: the tool speaks no OpAMP, and builds its HTTPS clients with
//! `hivevm-tls`. Its `[dev-dependencies]` may name all of them: the end-to-end tests run the real
//! Server and the real Client in-process, and a development dependency links into no artifact. It
//! names `hivevm-transport` with `response` alone, so it links no WebSocket and no server stack
//! through it.

use std::path::Path;

/// The two ends, which the tool's shipped binary must not link.
const ENDS: &[&str] = &["fleet-agent", "fleet-server"];

/// What the tool's manifest must not name outside its development dependencies: the two ends, and
/// `hivevm-opamp` or `hivevm-opamp-connect` (DEV-libraries-packaged-before-published §6).
const NOT_NAMED: &[&str] = &[
    "fleet-agent",
    "fleet-server",
    "hivevm-opamp",
    "hivevm-opamp-connect",
];

/// Every crate of [`NOT_NAMED`] a dependency table of `manifest` names, with the table it is named
/// in: the top-level `[dependencies]` and each `[target.<cfg>.dependencies]`. Development and
/// build dependencies are not read.
fn ends_named(manifest: &str) -> Vec<String> {
    let manifest: toml::Table = manifest.parse().expect("the manifest parses");
    let mut tables = Vec::new();
    if let Some(deps) = manifest.get("dependencies").and_then(toml::Value::as_table) {
        tables.push(("[dependencies]".to_string(), deps));
    }
    if let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) {
        for (cfg, target) in targets {
            if let Some(deps) = target.get("dependencies").and_then(toml::Value::as_table) {
                tables.push((format!("[target.{cfg}.dependencies]"), deps));
            }
        }
    }
    let mut named = Vec::new();
    for (table, deps) in tables {
        for (key, value) in deps {
            // A renamed dependency keeps its package name in `package`.
            let package = value
                .get("package")
                .and_then(toml::Value::as_str)
                .unwrap_or(key);
            if NOT_NAMED.contains(&package) {
                named.push(format!("{table} names {package}"));
            }
        }
    }
    named
}

/// The tool's manifest names neither end, nor `hivevm-opamp` or `hivevm-opamp-connect`, outside its
/// development dependencies.
/// Verifies: DEV-libraries-packaged-before-published
#[test]
fn the_operator_tool_depends_on_neither_end() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let manifest = std::fs::read_to_string(&path).expect("read the tool's manifest");
    let named = ends_named(&manifest);
    assert!(
        named.is_empty(),
        "{}: the operator tool depends on an end: {named:?}",
        path.display()
    );
}

/// The reader finds an end in each table that ships, under a rename too, and lets the
/// development dependencies name both.
#[test]
fn an_end_in_any_shipped_table_is_found() {
    assert!(ends_named(
        "[dependencies]\nfleet-core = { path = \"x\" }\n[dev-dependencies]\nfleet-agent = { path = \"y\" }\nfleet-server = { path = \"z\" }\n"
    )
    .is_empty());
    assert_eq!(
        ends_named("[dependencies]\nfleet-agent = { path = \"y\" }\n"),
        ["[dependencies] names fleet-agent"]
    );
    assert_eq!(
        ends_named("[target.'cfg(unix)'.dependencies]\nserver = { package = \"fleet-server\", path = \"z\" }\n"),
        ["[target.cfg(unix).dependencies] names fleet-server"]
    );
}

/// The reader finds `hivevm-opamp` in a table that ships, under a rename too, and lets the
/// development dependencies name it.
#[test]
fn opamp_in_a_shipped_table_is_found() {
    assert!(ends_named("[dev-dependencies]\nhivevm-opamp = { path = \"x\" }\n").is_empty());
    assert_eq!(
        ends_named("[dependencies]\nhivevm-opamp = { path = \"x\", features = [\"client\"] }\n"),
        ["[dependencies] names hivevm-opamp"]
    );
    assert_eq!(
        ends_named(
            "[target.'cfg(windows)'.dependencies]\nwire = { package = \"hivevm-opamp\", path = \"x\" }\n"
        ),
        ["[target.cfg(windows).dependencies] names hivevm-opamp"]
    );
}

/// The packages `root` links through normal dependencies alone, read from `cargo metadata`'s
/// resolved graph, each with the chain that reaches it.
fn linked(metadata: &serde_json::Value, root: &str) -> Vec<(String, Vec<String>)> {
    let name_of = |id: &str| -> String {
        metadata["packages"]
            .as_array()
            .expect("packages")
            .iter()
            .find(|p| p["id"] == id)
            .and_then(|p| p["name"].as_str())
            .unwrap_or(id)
            .to_string()
    };
    let nodes = metadata["resolve"]["nodes"].as_array().expect("nodes");
    let start = nodes
        .iter()
        .find(|n| name_of(n["id"].as_str().expect("id")) == root)
        .expect("the root is a workspace package");
    let mut seen = std::collections::BTreeSet::new();
    let mut queue = vec![(start, vec![root.to_string()])];
    let mut out = Vec::new();
    while let Some((node, chain)) = queue.pop() {
        for dep in node["deps"].as_array().expect("deps") {
            let normal = dep["dep_kinds"]
                .as_array()
                .expect("dep_kinds")
                .iter()
                .any(|k| k["kind"].is_null());
            let id = dep["pkg"].as_str().expect("pkg");
            if !normal || !seen.insert(id.to_string()) {
                continue;
            }
            let mut next = chain.clone();
            next.push(name_of(id));
            out.push((name_of(id), next.clone()));
            if let Some(child) = nodes.iter().find(|n| n["id"] == id) {
                queue.push((child, next));
            }
        }
    }
    out
}

/// What the tool links, through any chain of normal dependencies on the host's platform, includes
/// neither end: a workspace crate the tool depends on cannot bring one in either
/// (DEV-libraries-packaged-before-published §6). The manifest test above covers the tool's tables
/// for
/// every
/// platform.
/// Verifies: DEV-libraries-packaged-before-published
#[test]
fn the_operator_tool_links_neither_end() {
    let rustc = std::process::Command::new(std::env::var("RUSTC").unwrap_or("rustc".into()))
        .arg("-vV")
        .output()
        .expect("run rustc");
    let host = String::from_utf8(rustc.stdout)
        .expect("utf-8")
        .lines()
        .find_map(|l| l.strip_prefix("host: ").map(str::to_owned))
        .expect("the host triple");
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
    // Filtered to the host, the graph needs no package that is not already downloaded.
    let output = std::process::Command::new(std::env::var("CARGO").unwrap_or("cargo".into()))
        .args([
            "metadata",
            "--format-version",
            "1",
            "--locked",
            "--filter-platform",
            &host,
        ])
        .arg("--manifest-path")
        .arg(&workspace)
        .output()
        .expect("run cargo metadata");
    assert!(
        output.status.success(),
        "cargo metadata: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).expect("metadata");
    let ends: Vec<String> = linked(&metadata, "fleet-tools")
        .into_iter()
        .filter(|(name, _)| ENDS.contains(&name.as_str()))
        .map(|(_, chain)| chain.join(" → "))
        .collect();
    assert!(ends.is_empty(), "the operator tool links an end: {ends:?}");
}

/// The walk follows a chain through another package and skips development dependencies.
#[test]
fn a_chain_through_another_package_is_followed() {
    let normal = serde_json::json!([{ "kind": null, "target": null }]);
    let dev = serde_json::json!([{ "kind": "dev", "target": null }]);
    let metadata = serde_json::json!({
        "packages": [
            { "id": "t", "name": "fleet-tools" }, { "id": "u", "name": "fleet-core" },
            { "id": "s", "name": "fleet-server" }, { "id": "a", "name": "fleet-agent" }
        ],
        "resolve": { "nodes": [
            { "id": "t", "deps": [
                { "pkg": "u", "dep_kinds": normal }, { "pkg": "a", "dep_kinds": dev }
            ] },
            { "id": "u", "deps": [{ "pkg": "s", "dep_kinds": normal }] },
            { "id": "s", "deps": [] }, { "id": "a", "deps": [] }
        ] }
    });
    let names: Vec<String> = linked(&metadata, "fleet-tools")
        .into_iter()
        .map(|(name, chain)| format!("{name}: {}", chain.join(" → ")))
        .collect();
    assert_eq!(
        names,
        [
            "fleet-core: fleet-tools → fleet-core",
            "fleet-server: fleet-tools → fleet-core → fleet-server"
        ]
    );
}

/// The features and the direct normal dependencies of the first `hivevm-transport` in the output
/// of `cargo tree --prefix depth -f '{p} [{f}]'`, each dependency by its name.
fn transport_in_tree(tree: &str) -> Option<(Vec<String>, Vec<String>)> {
    let mut lines = tree.lines();
    let (depth, features) = lines.by_ref().find_map(|line| {
        let depth: String = line.chars().take_while(char::is_ascii_digit).collect();
        let rest = &line[depth.len()..];
        rest.starts_with("hivevm-transport ").then(|| {
            let features = rest
                .rsplit_once('[')
                .and_then(|(_, f)| f.split_once(']'))
                .map(|(f, _)| f)
                .unwrap_or_default();
            let features = features
                .split(',')
                .filter(|f| !f.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>();
            (depth.parse::<usize>().expect("a depth"), features)
        })
    })?;
    let mut deps = Vec::new();
    for line in lines {
        let digits: String = line.chars().take_while(char::is_ascii_digit).collect();
        let Ok(d) = digits.parse::<usize>() else {
            continue;
        };
        if d <= depth {
            break;
        }
        if d == depth + 1 {
            let name = line[digits.len()..].split(' ').next().unwrap_or_default();
            deps.push(name.to_owned());
        }
    }
    Some((features, deps))
}

/// The tool names `hivevm-transport` with its `response` feature alone, so what it links through
/// it is `reqwest`, which it names itself, and `thiserror`, which derives the error of the read
/// (DEV-libraries-packaged-before-published §11): no WebSocket and no server stack, neither `axum`
/// nor
/// `tokio-tungstenite` (DEV-libraries-packaged-before-published §6,
/// DEV-communication-libraries-count-senders §11).
/// Read from the tool's own resolved graph, as `cargo build -p fleet-tools` resolves it, on the
/// host's platform.
/// Verifies: DEV-libraries-packaged-before-published
#[test]
fn the_operator_tool_takes_hivevm_transport_with_response_alone() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let manifest: toml::Table = std::fs::read_to_string(&path)
        .expect("read the tool's manifest")
        .parse()
        .expect("the manifest parses");
    let named = &manifest["dependencies"]["hivevm-transport"];
    assert_eq!(
        named.get("features").and_then(toml::Value::as_array),
        Some(&vec![toml::Value::from("response")]),
        "{}: hivevm-transport with `response` alone",
        path.display()
    );

    // `cargo tree -e normal`, not `cargo metadata`: it resolves the features as `cargo build -p
    // fleet-tools` does, without the development units, where the metadata unifies them across
    // the workspace and its tests (the dev-dependency on `hivevm-transport` turns on `server`). It
    // reads the host's platform only, as the build does.
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
    let output = std::process::Command::new(std::env::var("CARGO").unwrap_or("cargo".into()))
        .args(["tree", "-p", "fleet-tools", "-e", "normal", "--locked"])
        .args(["--prefix", "depth", "-f", "{p} [{f}]"])
        .arg("--manifest-path")
        .arg(&workspace)
        .output()
        .expect("run cargo tree");
    assert!(
        output.status.success(),
        "cargo tree: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let tree = String::from_utf8(output.stdout).expect("utf-8");
    let (features, deps) = transport_in_tree(&tree).expect("the tool links hivevm-transport");
    assert_eq!(
        features,
        ["response"],
        "the features hivevm-transport is built with"
    );
    assert_eq!(
        deps,
        ["reqwest", "thiserror"],
        "what the tool links through hivevm-transport"
    );
}

/// The reader takes the features and the direct dependencies of `hivevm-transport` and stops at
/// the next package at its depth or above.
#[test]
fn the_transport_is_read_out_of_a_tree() {
    let tree = "0fleet-tools v0.8.11 (/x) []\n\
                1hivevm-transport v0.1.0 (/y) [client,response]\n\
                2reqwest v0.13.5 [gzip] (*)\n\
                2tokio-tungstenite v0.30.0 []\n\
                3tungstenite v0.30.0 []\n\
                1fleet-core v0.8.11 (/z) []\n\
                2axum v0.8.0 []\n";
    assert_eq!(
        transport_in_tree(tree),
        Some((
            vec!["client".to_owned(), "response".to_owned()],
            vec!["reqwest".to_owned(), "tokio-tungstenite".to_owned()]
        ))
    );
    assert_eq!(transport_in_tree("0fleet-tools v0.8.11 (/x) []\n"), None);
}
