//! Structural: each item of the contract comes with a fixed example that the crate's own tests
//! read, and each example under `examples/` belongs to an item and is read
//! (DEV-libraries-packaged-before-published §12 and §16).
//!
//! What it decides: [`ITEMS`] names each module of `lib.rs` with its examples; an example is read
//! when a source of its module under `src/`, or a test under `tests/` but this one, names its
//! file by its path under `examples/` or through the macro `example!`, so a file name the code
//! itself uses is no read.
//! What it misses: whether a test that names a file asserts anything of it.

use std::path::{Path, PathBuf};

/// Each module of the contract with the fixed examples its tests read.
const ITEMS: &[(&str, &[&str])] = &[
    (
        "attributes",
        &["client-attributes.txt", "managed-attributes.txt"],
    ),
    ("bootstrap_proof", &["bootstrap-request.pem"]),
    (
        "csr",
        &[
            "renewal-request.pem",
            "ml-dsa-renewal-request.pem",
            "bootstrap-request.pem",
        ],
    ),
    (
        "download",
        &[
            "download-path.txt",
            "range.txt",
            "content-range.txt",
            "content-range-past-the-end.txt",
        ],
    ),
    ("enrolment_token", &["enrolment-token.txt"]),
    (
        "floors",
        &[
            "floors.json",
            "floor-pairs.json",
            "floors-of-a-later-release.json",
        ],
    ),
    (
        "host",
        &[
            "host-certificate.pem",
            "host.txt",
            "hostless-certificate.pem",
            "derived-host.txt",
        ],
    ),
    ("identity", &["bootstrap.p12", "bootstrap-certificate.pem"]),
    ("naming", &["ca-common-name.txt", "leaf-common-name.txt"]),
    (
        "package",
        &[
            "package-statement.txt",
            "floor-statement.txt",
            "ed25519-public-key.hex",
            "ml-dsa-65-public-key.hex",
            "package-signature.hex",
            "floor-signature.hex",
            "package-signature-pair.hex",
            "floor-signature-pair.hex",
        ],
    ),
    (
        "pkcs12",
        &[
            "bootstrap.p12",
            "bootstrap-openssl-3.p12",
            "bootstrap-openssl-3-legacy.p12",
        ],
    ),
    (
        "pki_status",
        &["pki-status-line.txt", "bootstrap-certificate.pem"],
    ),
    (
        "renewal",
        &["renewal-request.pem", "ml-dsa-renewal-request.pem"],
    ),
    (
        "revocation_list",
        &[
            "revocation-list.json",
            "revocation-list-of-a-later-release.json",
        ],
    ),
    (
        "signing_file",
        &["signing-file-v1.json", "signing-file-v2.json"],
    ),
];

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The text of each `.rs` file under `dir`.
fn sources(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return found;
    };
    for entry in entries {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            found.extend(sources(&path));
        } else if path.extension().is_some_and(|e| e == "rs") {
            let text = std::fs::read_to_string(&path).expect("a source");
            found.push((path, text));
        }
    }
    found
}

/// The modules `lib.rs` declares.
fn modules() -> Vec<String> {
    let lib = std::fs::read_to_string(crate_dir().join("src/lib.rs")).expect("lib.rs");
    lib.lines()
        .filter_map(|line| line.strip_prefix("pub mod "))
        .map(|rest| rest.trim_end_matches(';').to_string())
        .collect()
}

/// Each module of the contract is an item of [`ITEMS`] with an example, and the table names no
/// module the crate does not declare.
/// Verifies: DEV-libraries-packaged-before-published
#[test]
fn each_item_of_the_contract_has_a_fixed_example() {
    let named: Vec<&str> = ITEMS.iter().map(|(module, _)| *module).collect();
    let declared = modules();
    assert_eq!(
        declared, named,
        "the modules of lib.rs, as ITEMS names them"
    );
    for (module, examples) in ITEMS {
        assert!(!examples.is_empty(), "{module} has no fixed example");
    }
}

/// Each example of an item stands under `examples/` and a test of its module, or a test of the
/// crate, reads it.
/// Verifies: DEV-libraries-packaged-before-published
#[test]
fn each_example_of_an_item_is_read_by_a_test() {
    let dir = crate_dir();
    let tests: Vec<(PathBuf, String)> = sources(&dir.join("tests"))
        .into_iter()
        .filter(|(path, _)| !path.ends_with("examples.rs"))
        .collect();
    let mut unread = Vec::new();
    for (module, examples) in ITEMS {
        let mut own = sources(&dir.join("src").join(module));
        let file = dir.join("src").join(format!("{module}.rs"));
        own.push((
            file.clone(),
            std::fs::read_to_string(&file).expect("the module's file"),
        ));
        for example in *examples {
            assert!(
                dir.join("examples").join(example).is_file(),
                "{example} is no file under examples/"
            );
            let read = own.iter().chain(&tests).any(|(_, text)| {
                text.contains(&format!("examples/{example}\""))
                    || text.contains(&format!("example!(\"{example}\")"))
            });
            if !read {
                unread.push(format!("{module}: {example}"));
            }
        }
    }
    assert!(unread.is_empty(), "examples no test reads: {unread:#?}");
}

/// Each file under `examples/` is an example of an item, so none stands that no test reads.
/// Verifies: DEV-libraries-packaged-before-published
#[test]
fn each_file_under_examples_is_an_example_of_an_item() {
    let mut stray = Vec::new();
    for entry in std::fs::read_dir(crate_dir().join("examples")).expect("examples/") {
        let name = entry
            .expect("an entry")
            .file_name()
            .to_string_lossy()
            .into_owned();
        if !ITEMS
            .iter()
            .any(|(_, examples)| examples.contains(&name.as_str()))
        {
            stray.push(name);
        }
    }
    assert!(stray.is_empty(), "files no item names: {stray:?}");
}
