//! Structural: reads the string literals of the shipped code of every crate under `crates/`.
//!
//! What only the contract's crate may spell: a part of the contract stands once, in
//! `fleet-protocol`, and every other crate names it from there
//! (DEV-libraries-packaged-before-published §12). The table [`SPELLED_BY_THE_CONTRACT`] holds each
//! spelling, and each step that moves a part of the contract adds its rows.
//!
//! What it decides: the shipped code of a crate, as `lib.rs` and `main.rs` reach it, without its
//! test code, read as tokens, so the literals inside a macro's arguments are read too. A doc
//! comment, the attribute `#[doc = …]` it becomes, is no literal to this test, nor is any other
//! attribute's. A literal spells a part where the part stands in it as a word: neither before nor
//! after it stands a letter, a digit, `-` or `_`. A part that ends in no such character, as a
//! URI's prefix, may stand before anything. So `{base}/v1/package-floors` spells one, and
//! `/api/v1/package-floors`, a route of the Operator plane, spells none. A part with a hole, as the
//! download route with its Agent type and version, is spelled by its pieces in their order, the
//! hole between them anything but whitespace: so `/api/v1/packages/{}/{}/file` spells the route,
//! and `/api/v1/packages/{agent_type}/{version}`, a route of the Operator plane, does not.
//!
//! What it passes by name: a text that shows a person the form of a part, a help text or an error
//! message, which [`SHOWS_THE_FORM`] holds by its file and its words, each still there.
//!
//! What it misses: a part a crate puts together from pieces in more than one literal, the tests of
//! a crate, which may spell a part to hold an end to it, and the bundled UI, which is no Rust code:
//! the Server's test `the_ui_states_the_signing_file_as_the_contract_does` holds its formats of the
//! signing file to the contract's, and its test
//! `the_ui_takes_the_agent_type_and_the_signature_attribute_from_the_server` finds the page
//! stating neither.
//!
//! What it passes as no part: a name that begins with a spelling of the table and is no key, which
//! [`NOT_KEYS`] holds, as the Client's configuration file `supervisor.toml`; and the one second
//! statement of a part in Rust that DEV-libraries-packaged-before-published §12 allows, the
//! Client's own
//! prefix `supervisor.`, which [`SECOND_STATEMENTS`] holds by its file and which the Client's test
//! `the_client_states_its_agent_type_and_prefix_as_the_contract_does` holds to the contract's.

#[path = "../../fleet-server/tests/source/mod.rs"]
mod source;

use std::path::{Path, PathBuf};

use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens as _;

/// What only `fleet-protocol` may spell, each by its pieces in their order, with the part of the
/// contract it is.
const SPELLED_BY_THE_CONTRACT: &[(&[&str], &str)] = &[
    (&["/v1/package-floors"], "the path of the package floors"),
    (
        &["/v1/package-floors/ml-dsa-65"],
        "the path of the package floors with both signatures",
    ),
    (&["/api/v1/packages/", "/file"], "the download route"),
    (&["ofe1"], "the prefix of an enrolment token"),
    (
        &["urn:opamp-fleet:host:"],
        "the URI prefix of a certificate's host",
    ),
    (
        &["urn:opamp-fleet:renewal:v1:"],
        "the URI prefix of a renewal proof",
    ),
    (
        &["urn:opamp-fleet:bootstrap:v1:"],
        "the URI prefix of a bootstrap proof",
    ),
    (
        &["opamp-fleet-renewal-v1"],
        "the label of a renewal proof's statement",
    ),
    (
        &["opamp-fleet-bootstrap-v1"],
        "the label of a bootstrap proof's statement",
    ),
    (
        &["/v1/gateway/revocations"],
        "the path of the Gateways' revocation list",
    ),
    (
        &["opamp-fleet-signing-v1"],
        "the format of a signing file signed with the Ed25519 key",
    ),
    (
        &["opamp-fleet-signing-v2"],
        "the format of a signing file signed with both keys",
    ),
    (
        &["opamp-fleet-package-v1"],
        "the prefix of a package signature's statement",
    ),
    (
        &["opamp-fleet-floor-v1"],
        "the prefix of a floor signature's statement",
    ),
    (
        &["opamp_fleet.package.signature"],
        "the attribute that asks for both package signatures",
    ),
    (
        &["ed25519+ml-dsa-65"],
        "the value of the attribute that asks for both package signatures",
    ),
    (
        &["supervisor."],
        "the Supervisor's own namespace of attribute keys",
    ),
    (
        &["supervisor.kind."],
        "the prefix of the kinds a Client carries",
    ),
    (
        &["supervisor.package.version"],
        "the version of the Package a Supervisor installed",
    ),
];

/// The texts that show a person the form of a part and may spell it, by the file under `crates/`
/// and the literal's words.
const SHOWS_THE_FORM: &[(&str, &str)] = &[
    (
        "fleet-agent/src/config/mod.rs",
        "its first line is no enrolment token (ofe1.<id>.<secret>)",
    ),
    (
        "fleet-agent/src/config/init.rs",
        "File whose first line is the enrolment token (ofe1.…)",
    ),
];

/// The second statements DEV-libraries-packaged-before-published §12 allows in Rust, by the file
/// under
/// `crates/` and the literal: the Client states the prefix `supervisor.` itself, which its test
/// `the_client_states_its_agent_type_and_prefix_as_the_contract_does` holds to the contract's.
const SECOND_STATEMENTS: &[(&str, &str)] =
    &[("fleet-agent/src/supervisor/agent.rs", "supervisor.")];

/// The names that begin with a spelling of the table and spell no part, where no character of a
/// word follows them: the Client's configuration file and its program, and the table
/// `[supervisor.attributes]` of a block of that file, begin with `supervisor.` and are no keys.
const NOT_KEYS: &[&str] = &["supervisor.toml", "supervisor.exe", "supervisor.attributes"];

/// The crate that spells them.
const THE_CONTRACT: &str = "fleet-protocol";

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// Whether `c` is part of a path's segment.
fn in_a_word(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_'
}

/// Whether `value` holds the `pieces` in their order as a word: neither before the first nor
/// after the last a character that is part of a path's segment. A spelling whose last character is
/// none, as `urn:opamp-fleet:host:`, may stand before anything.
fn spells(value: &str, pieces: &[&str]) -> bool {
    fn rest(value: &str, from: usize, pieces: &[&str]) -> bool {
        let Some((piece, others)) = pieces.split_first() else {
            // A spelling that ends in no word's character, as a URI's prefix before its value,
            // ends where it ends.
            let last = value[..from].chars().next_back();
            return last.is_none_or(|c| !in_a_word(c))
                || value[from..].chars().next().is_none_or(|c| !in_a_word(c));
        };
        // The hole holds no whitespace, so two paths of one text are not one part.
        value[from..]
            .match_indices(piece)
            .take_while(|(at, _)| !value[from..from + at].contains(char::is_whitespace))
            .any(|(at, _)| rest(value, from + at + piece.len(), others))
    }
    let Some((first, others)) = pieces.split_first() else {
        return false;
    };
    value.match_indices(first).any(|(at, _)| {
        !NOT_KEYS.iter().any(|name| {
            value[at..].starts_with(name)
                && value[at + name.len()..]
                    .chars()
                    .next()
                    .is_none_or(|c| !in_a_word(c))
        }) && value[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !in_a_word(c))
            && rest(value, at + first.len(), others)
    })
}

/// A spelling as a report shows it: its pieces with the hole between them.
fn shown(pieces: &[&str]) -> String {
    pieces.join("…")
}

/// A literal that spells a part of the table.
struct Spelled {
    /// The line of the literal.
    line: usize,
    /// The literal's value.
    value: String,
    /// The spelling and the part, as `"<spelling>, <part>"`.
    part: String,
}

/// The value of a string or byte string literal, `None` for any other.
fn value(literal: &proc_macro2::Literal) -> Option<String> {
    match syn::Lit::new(literal.clone()) {
        syn::Lit::Str(lit) => Some(lit.value()),
        syn::Lit::ByteStr(lit) => Some(String::from_utf8_lossy(&lit.value()).into_owned()),
        _ => None,
    }
}

/// Each spelling of the table among the literals of `tokens`. An attribute, `#` and its bracketed
/// group, is skipped.
fn spelled(tokens: TokenStream) -> Vec<Spelled> {
    fn walk(tokens: TokenStream, found: &mut Vec<Spelled>) {
        let mut trees = tokens.into_iter().peekable();
        while let Some(tree) = trees.next() {
            match tree {
                TokenTree::Punct(punct) if punct.as_char() == '#' => {
                    if let Some(TokenTree::Punct(bang)) = trees.peek() {
                        if bang.as_char() == '!' {
                            trees.next();
                        }
                    }
                    if matches!(trees.peek(), Some(TokenTree::Group(group))
                        if group.delimiter() == proc_macro2::Delimiter::Bracket)
                    {
                        trees.next();
                    }
                }
                TokenTree::Group(group) => walk(group.stream(), found),
                TokenTree::Literal(literal) => {
                    let Some(value) = value(&literal) else {
                        continue;
                    };
                    // The longest spelling a literal holds names it, so the path of the pairs is
                    // not reported as the path of the floors too.
                    let named = SPELLED_BY_THE_CONTRACT
                        .iter()
                        .filter(|(pieces, _)| spells(&value, pieces))
                        .max_by_key(|(pieces, _)| pieces.iter().map(|p| p.len()).sum::<usize>());
                    if let Some((pieces, part)) = named {
                        found.push(Spelled {
                            line: literal.span().start().line,
                            value,
                            part: format!("{}, {part}", shown(pieces)),
                        });
                    }
                }
                _ => {}
            }
        }
    }
    let mut found = Vec::new();
    walk(tokens, &mut found);
    found
}

/// No crate but `fleet-protocol` spells a part of the contract in its shipped code: each names it
/// from there (DEV-libraries-packaged-before-published §12).
/// A text of [`SHOWS_THE_FORM`] and a statement of [`SECOND_STATEMENTS`] are passed.
/// Verifies: DEV-libraries-packaged-before-published
#[test]
fn only_the_contract_spells_its_parts() {
    let crates = crates_dir();
    let mut found = Vec::new();
    let mut read = 0;
    for entry in std::fs::read_dir(&crates).expect("the crates") {
        let dir = entry.expect("an entry").path();
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        if name == THE_CONTRACT || !dir.join("Cargo.toml").exists() {
            continue;
        }
        for (file, code) in source::production_files(&dir.join("src")) {
            read += 1;
            let path = file.strip_prefix(&crates).unwrap().display().to_string();
            let under = path.replace('\\', "/");
            found.extend(
                spelled(code.to_token_stream())
                    .into_iter()
                    .filter(|it| {
                        let it = (under.as_str(), it.value.as_str());
                        !SHOWS_THE_FORM.contains(&it) && !SECOND_STATEMENTS.contains(&it)
                    })
                    .map(|it| format!("{path}:{}: {}", it.line, it.part)),
            );
        }
    }
    assert!(
        read > 100,
        "the shipped code of the crates is read: {read} files"
    );
    assert!(
        found.is_empty(),
        "a crate spells a part of the contract that only {THE_CONTRACT} may: {found:#?}"
    );
}

/// The contract's crate spells each part of the table, so a row stands for a spelling that is
/// there to be moved.
/// Verifies: DEV-libraries-packaged-before-published
#[test]
fn the_contract_spells_each_part_of_the_table() {
    let mut spelled_there = Vec::new();
    for (_, code) in source::production_files(&crates_dir().join(THE_CONTRACT).join("src")) {
        spelled_there.extend(
            spelled(code.to_token_stream())
                .into_iter()
                .map(|it| it.part),
        );
    }
    for (pieces, part) in SPELLED_BY_THE_CONTRACT {
        let spelling = shown(pieces);
        assert!(
            spelled_there.contains(&format!("{spelling}, {part}")),
            "{THE_CONTRACT} spells {spelling}: {spelled_there:#?}"
        );
    }
}

/// Each name of [`NOT_KEYS`] stands in the shipped code of a crate but the contract's, so the list
/// passes nothing that is gone.
/// Verifies: DEV-libraries-packaged-before-published
#[test]
fn each_name_that_is_no_key_is_still_there() {
    let crates = crates_dir();
    let mut values = Vec::new();
    for entry in std::fs::read_dir(&crates).expect("the crates") {
        let dir = entry.expect("an entry").path();
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        if name == THE_CONTRACT || !dir.join("Cargo.toml").exists() {
            continue;
        }
        for (_, code) in source::production_files(&dir.join("src")) {
            let mut stack = vec![code.to_token_stream()];
            while let Some(tokens) = stack.pop() {
                for tree in tokens {
                    match tree {
                        TokenTree::Group(group) => stack.push(group.stream()),
                        TokenTree::Literal(literal) => values.extend(value(&literal)),
                        _ => {}
                    }
                }
            }
        }
    }
    for name in NOT_KEYS {
        assert!(
            values.iter().any(|value| value.contains(name)),
            "no shipped literal names {name:?}"
        );
    }
}

/// Each text of [`SHOWS_THE_FORM`] and each statement of [`SECOND_STATEMENTS`] stands in the
/// shipped code of its file and spells a part, so the lists pass nothing that is gone.
/// Verifies: DEV-libraries-packaged-before-published
#[test]
fn each_text_that_shows_the_form_is_still_there() {
    let crates = crates_dir();
    for (file, words) in SHOWS_THE_FORM.iter().chain(SECOND_STATEMENTS) {
        let (crate_name, _) = file.split_once('/').expect("a crate's file");
        let code = source::production_files(&crates.join(crate_name).join("src"))
            .into_iter()
            .find(|(path, _)| path.ends_with(file.split_once('/').unwrap().1))
            .map(|(_, code)| code)
            .unwrap_or_else(|| panic!("{file} is shipped code"));
        assert!(
            spelled(code.to_token_stream())
                .iter()
                .any(|it| it.value == *words),
            "{file} shows the form in {words:?}"
        );
    }
}

/// The rule finds a path in a literal, in a macro's argument and after a URL's base, names the
/// longer of two paths once, finds a part with a hole by its pieces, and passes a doc comment, an
/// attribute, a route of the Operator plane and a path or a word that only begins with a spelling.
#[test]
fn the_spelling_rule_finds_a_path_and_passes_what_only_resembles_it() {
    let code: syn::File = syn::parse_str(
        r#"
/// Serves `/v1/package-floors`.
#[doc = "/v1/package-floors"]
const A: &str = "/v1/package-floors";
const B: &str = "/v1/package-floors/ml-dsa-65";
const C: &str = "/api/v1/package-floors";
const D: &str = "/v1/package-floors-old";
fn f() {
    tracing::warn!("cannot fetch GET /v1/package-floors now");
}
fn g() { let _ = format!("{base}/v1/package-floors"); }
const E: &str = "/api/v1/packages/{agent_type}/{version}/file";
const F: &str = "/api/v1/packages/{agent_type}/{version}";
const G: &str = "/api/v1/packages/{agent_type}/{version}/files";
fn h() { let _ = format!("/api/v1/packages/{}/{}/file?os={}", t, v, o); }
const I: &str = "ofe1.aWQ.c2VjcmV0";
const J: &str = "ofe10";
fn k() { let _ = format!("urn:opamp-fleet:host:{host}"); }
const L: &str = "urn:opamp-fleet:hostile";
const K: &str = "/api/v1/packages/ x\n see <dir>/file";
const M: &str = "supervisor.kind.collector";
const N: &str = "cannot read supervisor.toml";
fn p() { let _ = key.starts_with("supervisor."); }
"#,
    )
    .expect("the code parses");
    let found: Vec<String> = spelled(code.to_token_stream())
        .into_iter()
        .map(|it| format!("{}: {}", it.line, it.part))
        .collect();
    assert_eq!(
        found,
        [
            "4: /v1/package-floors, the path of the package floors",
            "5: /v1/package-floors/ml-dsa-65, the path of the package floors with both signatures",
            "9: /v1/package-floors, the path of the package floors",
            "11: /v1/package-floors, the path of the package floors",
            "12: /api/v1/packages/…/file, the download route",
            "15: /api/v1/packages/…/file, the download route",
            "16: ofe1, the prefix of an enrolment token",
            "18: urn:opamp-fleet:host:, the URI prefix of a certificate's host",
            "21: supervisor.kind., the prefix of the kinds a Client carries",
            "23: supervisor., the Supervisor's own namespace of attribute keys",
        ]
    );
}

/// The download range moved to the contract: no shipped code names `Ranged`, `ranged` or
/// `content_range` through the shared crate, which is gone.
/// Verifies: DEV-libraries-packaged-before-published
#[test]
fn the_download_range_is_gone_from_the_core() {
    gone_from_the_core(&["Ranged", "ranged", "content_range"]);
}

/// The path of the shared crate each program once named, `fleet_core`.
const THE_SHARED_CRATE: &str = "fleet_core";

/// Each path of shipped code under `crates/` that names one of the `moved` items through the
/// shared crate, `fleet_core::<item>`, as `<file>: fleet_core::<item>`.
fn named_through_the_core(crates: &Path, moved: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for dir in sorted_dirs(crates) {
        for (file, code) in source::production_files(&dir.join("src")) {
            let mut text = String::new();
            source::spaced(code.to_token_stream(), &mut text);
            for item in moved {
                let path = format!("{THE_SHARED_CRATE} :: {item} ");
                if text.contains(&path) {
                    let at = below(&file, crates.parent().unwrap_or(crates));
                    found.push(format!("{at}: {THE_SHARED_CRATE}::{item}"));
                }
            }
        }
    }
    found
}

/// `path` below `root`, its parts joined by `/` on every platform.
fn below(path: &Path, root: &Path) -> String {
    let below = path.strip_prefix(root).unwrap_or(path);
    let parts: Vec<String> = below
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.join("/")
}

/// The directories under `crates`, in their order.
fn sorted_dirs(crates: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(crates)
        .expect("crates")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    dirs
}

/// Whether the `moved` items are gone with the shared crate: `crates/fleet-core` is no more, and
/// no shipped code names one of them through it.
fn gone_from_the_core(moved: &[&str]) {
    let crates = crates_dir();
    assert!(
        !crates.join("fleet-core").exists(),
        "crates/fleet-core is still there"
    );
    let found = named_through_the_core(&crates, moved);
    assert!(
        found.is_empty(),
        "shipped code names the shared crate: {found:?}"
    );
}

/// Each place under the workspace at `root` that names the shared crate: a table of a manifest, the
/// root's, the fuzz workspace's or a crate's, that holds the key `fleet-core` or a path to
/// `crates/fleet-core`, and a file of Rust under `crates/` or `fuzz/` whose tokens name
/// `fleet_core`. A test's literal is no token of a name, so a fixture that spells it is passed.
fn names_of_the_shared_crate(root: &Path) -> Vec<String> {
    fn in_toml(value: &toml::Value, at: &str, found: &mut Vec<String>) {
        match value {
            toml::Value::Table(table) => {
                for (key, value) in table {
                    if key == "fleet-core" {
                        found.push(format!("{at}: the key fleet-core"));
                    }
                    in_toml(value, at, found);
                }
            }
            toml::Value::Array(values) => values.iter().for_each(|v| in_toml(v, at, found)),
            toml::Value::String(text)
                if text == "fleet-core" || text.trim_end_matches('/').ends_with("fleet-core") =>
            {
                found.push(format!("{at}: the value {text:?}"));
            }
            _ => {}
        }
    }
    fn rust_files(dir: &Path, files: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = entries.map(|entry| entry.expect("entry").path()).collect();
        paths.sort();
        for path in paths {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if path.is_dir() && name != "target" {
                rust_files(&path, files);
            } else if name.ends_with(".rs") {
                files.push(path);
            }
        }
    }
    let mut found = Vec::new();
    let mut manifests = vec![
        root.join("Cargo.toml"),
        root.join("fuzz").join("Cargo.toml"),
    ];
    manifests.extend(
        sorted_dirs(&root.join("crates"))
            .into_iter()
            .map(|dir| dir.join("Cargo.toml")),
    );
    for manifest in manifests.iter().filter(|m| m.exists()) {
        let text = std::fs::read_to_string(manifest).expect("manifest");
        let value: toml::Value = toml::from_str(&text).expect("the manifest parses");
        let at = below(manifest, root);
        in_toml(&value, &at, &mut found);
    }
    let mut files = Vec::new();
    rust_files(&root.join("crates"), &mut files);
    rust_files(&root.join("fuzz"), &mut files);
    for file in files {
        let text = std::fs::read_to_string(&file).expect("source");
        let tokens: TokenStream = text.parse().unwrap_or_else(|e| panic!("{file:?}: {e}"));
        let mut stack = vec![tokens];
        while let Some(tokens) = stack.pop() {
            for tree in tokens {
                match tree {
                    TokenTree::Group(group) => stack.push(group.stream()),
                    TokenTree::Ident(ident) if ident == THE_SHARED_CRATE => {
                        let at = below(&file, root);
                        found.push(format!("{at}: {THE_SHARED_CRATE}"));
                    }
                    _ => {}
                }
            }
        }
    }
    found.dedup();
    found
}

/// No manifest of the workspace, the fuzz workspace's among them, and no Rust file under `crates/`
/// or `fuzz/` names the shared crate: step 2 deleted it
/// (DEV-libraries-packaged-before-published §17).
/// Verifies: DEV-libraries-packaged-before-published
#[test]
fn no_manifest_and_no_source_names_the_shared_crate() {
    let root = crates_dir().join("..");
    let found = names_of_the_shared_crate(&root);
    assert!(
        found.is_empty(),
        "the shared crate is named again: {found:#?}"
    );
}

/// The reader of the shared crate's names finds a dependency on it, a member's path to it and a
/// `use` of it, and passes a literal that spells it.
#[test]
fn a_crate_that_names_the_shared_crate_again_is_found() {
    let root = tempfile::tempdir().expect("tempdir");
    let write = |path: &str, text: &str| {
        let path = root.path().join(path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        std::fs::write(path, text).expect("write");
    };
    write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/a\", \"crates/fleet-core\"]\n",
    );
    write(
        "crates/a/Cargo.toml",
        "[package]\nname = \"a\"\n[dev-dependencies]\nfleet-core = { path = \"../x\" }\n",
    );
    write("crates/a/src/lib.rs", "use fleet_core::bucket;\n");
    write("crates/a/tests/t.rs", "const T: &str = \"fleet_core\";\n");
    write("fuzz/Cargo.toml", "[package]\nname = \"fuzz\"\n");
    assert_eq!(
        names_of_the_shared_crate(root.path()),
        [
            "Cargo.toml: the value \"crates/fleet-core\"",
            "crates/a/Cargo.toml: the key fleet-core",
            "crates/a/src/lib.rs: fleet_core",
        ]
    );
    assert_eq!(
        named_through_the_core(&root.path().join("crates"), &["bucket", "password"]),
        ["crates/a/src/lib.rs: fleet_core::bucket"]
    );
}

/// The proofs, the host and the revocation list moved to the contract: no shipped code names
/// `host`, `csr`, `renewal`, `bootstrap_proof` or `revocation_list` through the shared crate.
/// Verifies: DEV-libraries-packaged-before-published
#[test]
fn the_proofs_the_host_and_the_list_are_gone_from_the_core() {
    gone_from_the_core(&[
        "host",
        "csr",
        "renewal",
        "bootstrap_proof",
        "revocation_list",
    ]);
}

/// The audit chain's link went to the Client and to the Server, the error printer and the archive's
/// words to each program: no shipped code names `audit_chain`, `error` or `archive`
/// through the shared crate.
/// Verifies: DEV-libraries-packaged-before-published
#[test]
fn the_audit_chain_the_printer_and_the_archive_words_are_gone_from_the_core() {
    gone_from_the_core(&["audit_chain", "error", "archive"]);
}

/// The rule of a certificate's end moved to `hivevm-pki` and the line `pki status` prints to the
/// contract: no shipped code names `ending` through the shared crate.
/// Verifies: DEV-libraries-packaged-before-published
#[test]
fn the_ending_rule_is_gone_from_the_core() {
    gone_from_the_core(&["ending"]);
}

/// What the Server and the operator tool do on a PKCS#11 token moved to `hivevm-pki`: no shipped
/// code names `pkcs11` through the shared crate.
/// Verifies: DEV-libraries-packaged-before-published
#[test]
fn the_pkcs11_token_is_gone_from_the_core() {
    gone_from_the_core(&["pkcs11"]);
}

/// The token buckets moved to `hivevm-transport` and the password file to `hivevm-nofollow`:
/// no shipped code names `rate` or `password` through the shared crate.
/// Verifies: DEV-libraries-packaged-before-published, DEV-communication-libraries-count-senders
#[test]
fn the_buckets_and_the_password_file_are_gone_from_the_core() {
    gone_from_the_core(&["rate", "password"]);
}

/// The bootstrap file, the bootstrap identity and the names moved to the contract: no shipped
/// code names `pkcs12`, `identity` or `naming` through the shared crate.
/// Verifies: DEV-libraries-packaged-before-published
#[test]
fn the_bootstrap_file_and_the_names_are_gone_from_the_core() {
    gone_from_the_core(&["pkcs12", "identity", "naming"]);
}

/// The shared crate is gone, and no member of the workspace is left for it: the root manifest lists
/// no `crates/fleet-core` (DEV-libraries-packaged-before-published §4 and §17).
/// Verifies: DEV-libraries-packaged-before-published
#[test]
fn the_core_holds_what_step_two_takes_and_no_more() {
    let root = crates_dir().join("..");
    assert!(
        !root.join("crates").join("fleet-core").exists(),
        "crates/fleet-core is still there"
    );
    let manifest: toml::Value =
        toml::from_str(&std::fs::read_to_string(root.join("Cargo.toml")).expect("Cargo.toml"))
            .expect("Cargo.toml parses");
    let members = manifest["workspace"]["members"]
        .as_array()
        .expect("members");
    assert!(
        !members
            .iter()
            .any(|m| m.as_str() == Some("crates/fleet-core")),
        "the workspace still lists crates/fleet-core"
    );
}

/// The statements, the pair check and this project's attribute keys moved to the contract:
/// no shipped code names `package` or `attributes` through the shared crate.
/// Verifies: DEV-libraries-packaged-before-published
#[test]
fn the_statements_and_the_attributes_are_gone_from_the_core() {
    gone_from_the_core(&["package", "attributes"]);
}
