//! Structural: reads the string literals of every Rust source under `crates/`.
//!
//! A string literal holds no run of four or more spaces after a character that is not a space or
//! a newline. A literal written over two lines needs a `\` at the end of the first; where a
//! rewrap lost it, the indentation of the second line stays in the literal, and an operator reads
//! the gap in a message. It happened seven times, and no review caught it before a reader did.
//!
//! What it decides: each file is read as tokens, so the literals inside a macro's arguments, such
//! as those of `format!` and `assert!`, are read too, and a comment is no token. A literal is
//! judged by its value: a line joined by `\` leaves no spaces in it, and spaces after a newline,
//! written as `\n` or as a line break, indent a line and pass. A raw string passes whatever it
//! holds, so a literal that holds such a run on purpose is written raw. A doc comment is no literal
//! to this test.
//!
//! Why it lives here: the rule binds the literals of every crate alike, and no crate owns it. It
//! lives with the dependency-direction test, the other one that reads the whole workspace, whose
//! tokens keep their lines.

use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};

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

/// Whether the bracket group is the attribute a doc comment becomes, `doc = "…"`.
fn is_doc(group: &Group) -> bool {
    group.delimiter() == Delimiter::Bracket
        && matches!(group.stream().into_iter().next(), Some(TokenTree::Ident(ident)) if ident == "doc")
}

/// The lines of the literals in `tokens` that hold a run, appended to `lines`.
fn walk(tokens: TokenStream, lines: &mut Vec<usize>) {
    for tree in tokens {
        match tree {
            TokenTree::Group(group) if !is_doc(&group) => walk(group.stream(), lines),
            TokenTree::Literal(literal) => {
                let raw = literal.to_string().starts_with('r');
                if let syn::Lit::Str(text) = syn::Lit::new(literal.clone()) {
                    if !raw && holds_run(&text.value()) {
                        lines.push(literal.span().start().line);
                    }
                }
            }
            _ => {}
        }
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
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    sources(&crates, &mut files);
    files.sort();
    assert!(
        files.len() > 100,
        "the walk found only {} sources",
        files.len()
    );
    let refused: Vec<String> = files
        .iter()
        .flat_map(|file| {
            let code = fs::read_to_string(file).unwrap_or_else(|e| panic!("read {file:?}: {e}"));
            let shown = file.strip_prefix(&crates).unwrap_or(file);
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
    let leading = r#"const A: &str = "    indented";"#;
    for code in [joined, raw, raw_hashed, escaped, broken, doc, leading] {
        assert_eq!(
            refusals(Path::new("f.rs"), code),
            Vec::<String>::new(),
            "{code}"
        );
    }
}
