//! Structural: reads the string literals of every Rust source under `crates/` and `fuzz/`.
//!
//! A string literal holds no run of four or more spaces after a character that is not a space or
//! a newline. A literal written over two lines needs a `\` at the end of the first; where a
//! rewrap lost it, the indentation of the second line stays in the literal, and an operator reads
//! the gap in a message. It happened seven times, and no review caught it before a reader did.
//!
//! What it decides: each file is read as tokens, so the literals inside a macro's arguments, such
//! as those of `format!` and `assert!`, are read too, and a comment is no token. A string, byte
//! string and C string literal is judged by its value: a line joined by `\` leaves no spaces in
//! it, and spaces after a newline, written as `\n` or as a line break, indent a line and pass. A
//! raw literal passes whatever it holds, so a literal that holds such a run on purpose is written
//! raw. A doc comment, the attribute `#[doc = …]` it becomes, is no literal to this test.
//!
//! What it misses: a continuation lost right after an escaped `\n` leaves its spaces after a
//! newline, so it passes as an indented line.
//!
//! Why it lives here: the rule binds the literals of every crate alike, and no crate owns it. It
//! lives with the dependency-direction test, the other one that reads the whole workspace, whose
//! tokens keep their lines.

use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use proc_macro2::{Delimiter, TokenStream, TokenTree};

/// The shortest run of spaces that a literal must not hold after a character other than a space or
/// a newline.
const RUN: usize = 4;

/// Whether `value` holds a run of `RUN` or more spaces after a character other than a space or a
/// newline.
fn holds_run(value: &str) -> bool {
    let mut before = None;
    let mut spaces = 0;
    for c in value.chars() {
        if c == ' ' {
            spaces += 1;
            if spaces >= RUN && before.is_some_and(|b| b != '\n') {
                return true;
            }
        } else {
            before = Some(c);
            spaces = 0;
        }
    }
    false
}

/// The value of a string, byte string or C string literal that is not raw; `None` for any other.
fn cooked_value(literal: &proc_macro2::Literal) -> Option<String> {
    let text = literal.to_string();
    if text.trim_start_matches(['b', 'c']).starts_with('r') {
        return None;
    }
    match syn::Lit::new(literal.clone()) {
        syn::Lit::Str(lit) => Some(lit.value()),
        syn::Lit::ByteStr(lit) => Some(String::from_utf8_lossy(&lit.value()).into_owned()),
        syn::Lit::CStr(lit) => Some(lit.value().to_string_lossy().into_owned()),
        _ => None,
    }
}

/// The lines of the literals in `tokens` that hold a run, appended to `lines`. A bracket group
/// right after `#` or `#!` whose first token is `doc` is a doc attribute and is not read.
fn walk(tokens: TokenStream, lines: &mut Vec<usize>) {
    // The punctuation of the last two tokens, `None` for any other token.
    let mut last: [Option<char>; 2] = [None, None];
    for tree in tokens {
        let punct = match &tree {
            TokenTree::Punct(punct) => Some(punct.as_char()),
            _ => None,
        };
        match tree {
            TokenTree::Group(group) => {
                let attribute = last[1] == Some('#') || last == [Some('#'), Some('!')];
                let doc = matches!(
                    group.stream().into_iter().next(),
                    Some(TokenTree::Ident(ident)) if ident == "doc"
                );
                if !(group.delimiter() == Delimiter::Bracket && attribute && doc) {
                    walk(group.stream(), lines);
                }
            }
            TokenTree::Literal(literal)
                if cooked_value(&literal).is_some_and(|value| holds_run(&value)) =>
            {
                lines.push(literal.span().start().line);
            }
            _ => {}
        }
        last = [last[1], punct];
    }
}

/// Each literal of `code` that holds a run, as `path:line`.
fn refusals(path: &Path, code: &str) -> Vec<String> {
    let tokens = TokenStream::from_str(code).unwrap_or_else(|e| panic!("tokenize {path:?}: {e}"));
    let mut lines = Vec::new();
    walk(tokens, &mut lines);
    lines
        .into_iter()
        .map(|line| format!("{}:{line}", path.display()))
        .collect()
}

/// Every `.rs` file under `dir`, at any depth.
fn sources(dir: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("read {dir:?}: {e}")) {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            sources(&path, files);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            files.push(path);
        }
    }
}

#[test]
fn no_string_literal_holds_a_run_of_spaces() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    // The fuzz targets, not `fuzz/target`, which holds what Cargo builds.
    for dir in ["crates", "fuzz/fuzz_targets"] {
        sources(&workspace.join(dir), &mut files);
    }
    files.sort();
    assert!(
        files
            .iter()
            .any(|file| file.starts_with(workspace.join("fuzz"))),
        "the walk found no fuzz target"
    );
    assert!(
        files.len() > 100,
        "the walk found only {} sources",
        files.len()
    );
    let refused: Vec<String> = files
        .iter()
        .flat_map(|file| {
            let code = fs::read_to_string(file).unwrap_or_else(|e| panic!("read {file:?}: {e}"));
            let shown = file.strip_prefix(&workspace).unwrap_or(file);
            refusals(shown, &code)
        })
        .collect();
    assert!(
        refused.is_empty(),
        "a string literal holds a run of {RUN} or more spaces, as a line continuation that a \
         rewrap lost leaves it; join the lines with a `\\` at the end of the first, or write a \
         literal that holds the run on purpose as a raw string:\n{}",
        refused.join("\n")
    );
}

#[test]
fn a_literal_with_a_run_is_refused_by_file_and_line() {
    let code = r#"fn f() {
    let a = 1;
    g("a message      that goes on", a);
}
"#;
    assert_eq!(refusals(Path::new("x/src/f.rs"), code), ["x/src/f.rs:3"]);
    let code = r#"fn f() { format!("{} and    {}", 1, 2); }"#;
    assert_eq!(refusals(Path::new("f.rs"), code), ["f.rs:1"]);
}

#[test]
fn a_byte_string_a_c_string_and_a_bracket_led_by_doc_are_read() {
    for code in [
        r#"const A: &[u8] = b"a message      that goes on";"#,
        r#"const A: &CStr = c"a message      that goes on";"#,
        r#"fn f() { let a = [doc, "a message      that goes on"]; }"#,
        r#"fn f() { let a = vec![doc, "a message      that goes on"]; }"#,
    ] {
        assert_eq!(refusals(Path::new("f.rs"), code), ["f.rs:1"], "{code}");
    }
}

#[test]
fn a_joined_a_raw_and_an_indented_literal_pass() {
    let joined = r#"const A: &str = "a message \
                 that goes on";"#;
    let raw = r#"const A: &str = r"ok        400 days";"#;
    let raw_hashed = r##"const A: &str = r#"ok        400 days"#;"##;
    let escaped = r#"const A: &str = "lines:\n    one\n    two";"#;
    let broken = r#"const A: &str = "lines:
    one";"#;
    let doc = r#"/// a table:  one      two
fn f() {}"#;
    let inner_doc = r#"//! a table:  one      two"#;
    let doc_attribute = r#"#[doc = "a table:  one      two"] fn f() {}"#;
    let leading = r#"const A: &str = "    indented";"#;
    let raw_bytes = r##"const A: &[u8] = br#"ok        400 days"#;"##;
    let raw_c = r#"const A: &CStr = cr"ok        400 days";"#;
    for code in [
        joined,
        raw,
        raw_hashed,
        escaped,
        broken,
        doc,
        inner_doc,
        doc_attribute,
        leading,
        raw_bytes,
        raw_c,
    ] {
        assert_eq!(
            refusals(Path::new("f.rs"), code),
            Vec::<String>::new(),
            "{code}"
        );
    }
}
