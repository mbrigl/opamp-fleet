//! Structural: reads the string literals of the shipped code of every crate under `crates/`.
//!
//! What only the contract's crate may spell: a part of the contract stands once, in
//! `fleet-protocol`, and every other crate names it from there
//! (DEV-client-server-own-repositories §12). The table [`SPELLED_BY_THE_CONTRACT`] holds each
//! spelling, and each step that moves a part of the contract adds its rows.
//!
//! What it decides: the shipped code of a crate, as `lib.rs` and `main.rs` reach it, without its
//! test code, read as tokens, so the literals inside a macro's arguments are read too. A doc
//! comment, the attribute `#[doc = …]` it becomes, is no literal to this test, nor is any other
//! attribute's. A literal spells a path where the path stands in it as a word: neither before nor
//! after it stands a letter, a digit, `-` or `_`. So `{base}/v1/package-floors` spells one, and
//! `/api/v1/package-floors`, a route of the Operator plane, spells none.
//!
//! What it misses: a path a crate puts together from pieces, and the tests of a crate, which may
//! spell a path to hold an end to it.

#[path = "../../fleet-server/tests/source/mod.rs"]
mod source;

use std::path::{Path, PathBuf};

use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens as _;

/// What only `fleet-protocol` may spell, each with the part of the contract it is.
const SPELLED_BY_THE_CONTRACT: &[(&str, &str)] = &[
    ("/v1/package-floors", "the path of the package floors"),
    (
        "/v1/package-floors/ml-dsa-65",
        "the path of the package floors with both signatures",
    ),
];

/// The crate that spells them.
const THE_CONTRACT: &str = "fleet-protocol";

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// Whether `value` holds `spelling` as a word: neither before nor after it a character that is
/// part of a path's segment.
fn spells(value: &str, spelling: &str) -> bool {
    value.match_indices(spelling).any(|(at, _)| {
        let before = value[..at].chars().next_back();
        let after = value[at + spelling.len()..].chars().next();
        before.is_none_or(|c| !(c.is_alphanumeric() || c == '-' || c == '_'))
            && after.is_none_or(|c| !(c.is_alphanumeric() || c == '-' || c == '_'))
    })
}

/// The value of a string or byte string literal, `None` for any other.
fn value(literal: &proc_macro2::Literal) -> Option<String> {
    match syn::Lit::new(literal.clone()) {
        syn::Lit::Str(lit) => Some(lit.value()),
        syn::Lit::ByteStr(lit) => Some(String::from_utf8_lossy(&lit.value()).into_owned()),
        _ => None,
    }
}

/// Each spelling of the table among the literals of `tokens`, by the line of its literal, as
/// `"<line>: <spelling>, <part>"`. An attribute, `#` and its bracketed group, is skipped.
fn spelled(tokens: TokenStream) -> Vec<String> {
    fn walk(tokens: TokenStream, found: &mut Vec<String>) {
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
                        .filter(|(spelling, _)| spells(&value, spelling))
                        .max_by_key(|(spelling, _)| spelling.len());
                    if let Some((spelling, part)) = named {
                        found.push(format!(
                            "{}: {spelling}, {part}",
                            literal.span().start().line
                        ));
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
/// from there (DEV-client-server-own-repositories §12).
/// Verifies: DEV-client-server-own-repositories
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
            let shown = file.strip_prefix(&crates).unwrap().display().to_string();
            found.extend(
                spelled(code.to_token_stream())
                    .into_iter()
                    .map(|why| format!("{shown}:{why}")),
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
/// Verifies: DEV-client-server-own-repositories
#[test]
fn the_contract_spells_each_part_of_the_table() {
    let mut spelled_there = Vec::new();
    for (_, code) in source::production_files(&crates_dir().join(THE_CONTRACT).join("src")) {
        spelled_there.extend(spelled(code.to_token_stream()));
    }
    for (spelling, part) in SPELLED_BY_THE_CONTRACT {
        assert!(
            spelled_there
                .iter()
                .any(|found| found.ends_with(&format!(": {spelling}, {part}"))),
            "{THE_CONTRACT} spells {spelling}: {spelled_there:#?}"
        );
    }
}

/// The rule finds a path in a literal, in a macro's argument and after a URL's base, names the
/// longer of two paths once, and passes a doc comment, an attribute, a route of the Operator plane
/// and a path that only begins with a spelling.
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
"#,
    )
    .expect("the code parses");
    assert_eq!(
        spelled(code.to_token_stream()),
        [
            "4: /v1/package-floors, the path of the package floors",
            "5: /v1/package-floors/ml-dsa-65, the path of the package floors with both signatures",
            "9: /v1/package-floors, the path of the package floors",
            "11: /v1/package-floors, the path of the package floors",
        ]
    );
}
