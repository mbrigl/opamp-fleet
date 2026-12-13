//! Structural: reads the Dev Container's packages and the syntax of the browser tests' helper.
//!
//! The setup DEV-ui-tests-drive-headless-chromium decides for the tests of the bundled UI: the
//! Dev Container installs Debian's `chromium` with its other system packages (§5), and the helper
//! `tests/browser/mod.rs` names the executable to chromiumoxide itself, starts Chromium with
//! `--no-sandbox` and a profile directory of its own, and keeps chromiumoxide's default arguments
//! (§4). The helper also names each bound chromiumoxide would default, as the convention "A test
//! helper names each bound a dependency waits on" of `docs/CONVENTIONS.md` asks.

use std::collections::BTreeSet;
use std::path::PathBuf;

use syn::visit::Visit;

/// The repository's root.
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The system packages the `packages` command of `postCreateCommand` installs, read from the Dev
/// Container's configuration `jsonc`, whose comments stand on lines of their own.
fn dev_container_packages(jsonc: &str) -> BTreeSet<String> {
    let json: String = jsonc
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .map(|line| format!("{line}\n"))
        .collect();
    let config: serde_json::Value = serde_json::from_str(&json).expect("the configuration parses");
    let command = config["postCreateCommand"]["packages"]
        .as_str()
        .expect("a packages command");
    command
        .split("&&")
        .filter_map(|step| step.split_once("apt-get install"))
        .flat_map(|(_, args)| args.split_whitespace())
        .filter(|word| !word.starts_with('-'))
        .map(String::from)
        .collect()
}

/// The Dev Container installs Debian's `chromium` with the other system packages of its
/// `postCreateCommand` (DEV-ui-tests-drive-headless-chromium §5).
/// Verifies: DEV-ui-tests-drive-headless-chromium
#[test]
fn the_dev_container_installs_chromium() {
    let path = root().join(".devcontainer/devcontainer.json");
    let jsonc = std::fs::read_to_string(&path).expect("read the Dev Container's configuration");
    let packages = dev_container_packages(&jsonc);
    assert!(
        packages.contains("chromium"),
        "the Dev Container installs no chromium: {packages:?}"
    );
}

/// The reader takes the words of the install alone, not its options, the update before it, or a
/// comment.
#[test]
fn the_package_reader_reads_the_install_alone() {
    let jsonc = "{\n  // chromium in a comment\n  \"postCreateCommand\": {\n    \"packages\": \
                 \"sudo apt-get update -qq && sudo apt-get install -y -qq socat\"\n  }\n}\n";
    assert_eq!(
        dev_container_packages(jsonc),
        BTreeSet::from(["socat".to_string()])
    );
}

/// What a helper's syntax names: the methods it calls, the last segments of the paths it names,
/// and its string literals.
#[derive(Default)]
struct Named {
    methods: BTreeSet<String>,
    paths: BTreeSet<String>,
    strings: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for Named {
    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        self.methods.insert(call.method.to_string());
        syn::visit::visit_expr_method_call(self, call);
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        if let Some(last) = path.segments.last() {
            self.paths.insert(last.ident.to_string());
        }
        syn::visit::visit_path(self, path);
    }

    fn visit_lit_str(&mut self, lit: &'ast syn::LitStr) {
        self.strings.insert(lit.value());
    }
}

/// What the helper source `src` breaks of DEV-ui-tests-drive-headless-chromium §4.
fn helper_breaks(src: &str) -> Vec<String> {
    let file = syn::parse_file(src).expect("the helper parses");
    let mut named = Named::default();
    named.visit_file(&file);
    let mut found = Vec::new();
    for (method, why) in [
        ("chrome_executable", "names no executable to chromiumoxide"),
        ("no_sandbox", "starts Chromium without --no-sandbox"),
        ("user_data_dir", "names no profile directory of its own"),
    ] {
        if !named.methods.contains(method) {
            found.push(format!("calls no `{method}`: it {why}"));
        }
    }
    for (name, why) in [
        (
            "disable_default_args",
            "drops chromiumoxide's default arguments",
        ),
        ("chrome_detection", "relies on chromiumoxide's detection"),
        ("default_executable", "relies on chromiumoxide's detection"),
    ] {
        if named.methods.contains(name) || named.paths.contains(name) {
            found.push(format!("names `{name}`: it {why}"));
        }
    }
    for (literal, why) in [
        ("CHROME", "reads no CHROME"),
        ("chromium", "looks for no `chromium` on PATH"),
    ] {
        if !named.strings.contains(literal) {
            found.push(format!("holds no string {literal:?}: it {why}"));
        }
    }
    found
}

/// The helper names the executable to chromiumoxide itself, from `CHROME` or `chromium` on
/// `PATH`, starts Chromium with `--no-sandbox` and a profile directory of its own, and keeps the
/// default arguments, `--disable-dev-shm-usage` among them (DEV-ui-tests-drive-headless-chromium
/// §4).
/// Verifies: DEV-ui-tests-drive-headless-chromium
#[test]
fn the_browser_helper_names_chromium_itself_without_sandbox_and_with_the_default_arguments() {
    let path = root().join("crates/fleet-server/tests/browser/mod.rs");
    let src = std::fs::read_to_string(&path).expect("read the browser tests' helper");
    let broken = helper_breaks(&src);
    assert!(
        broken.is_empty(),
        "the browser tests' helper breaks DEV-ui-tests-drive-headless-chromium §4: {broken:#?}"
    );
}

/// The helper rule finds a helper that leaves chromiumoxide to detect the browser and drops its
/// default arguments, and a word in a comment satisfies nothing.
#[test]
fn the_helper_rule_finds_detection_and_dropped_arguments() {
    let src = "// chrome_executable no_sandbox user_data_dir CHROME chromium\n\
               fn start() { let c = BrowserConfig::builder().disable_default_args().build(); }\n\
               fn find() { chromiumoxide::detection::default_executable(Default::default()); }\n";
    let broken = helper_breaks(src);
    for expected in [
        "calls no `chrome_executable`",
        "calls no `no_sandbox`",
        "calls no `user_data_dir`",
        "names `disable_default_args`",
        "names `default_executable`",
        "holds no string \"CHROME\"",
        "holds no string \"chromium\"",
    ] {
        assert!(
            broken.iter().any(|why| why.starts_with(expected)),
            "{expected} not found in {broken:#?}"
        );
    }
}

/// The bounds chromiumoxide defaults that the helper source `src` leaves to it.
fn defaulted_bounds(src: &str) -> Vec<String> {
    let file = syn::parse_file(src).expect("the helper parses");
    let mut named = Named::default();
    named.visit_file(&file);
    ["launch_timeout", "request_timeout"]
        .into_iter()
        .filter(|method| !named.methods.contains(*method))
        .map(|method| format!("calls no `{method}`: it leaves chromiumoxide's default bound"))
        .collect()
}

/// The helper names each bound chromiumoxide would default: the browser's start and one
/// DevTools request. chromiumoxide's 20 seconds of start were reached by a browser that works,
/// beside the rest of the suite in CI (f9257a1e6).
#[test]
fn the_browser_helper_names_each_bound_chromiumoxide_defaults() {
    let path = root().join("crates/fleet-server/tests/browser/mod.rs");
    let src = std::fs::read_to_string(&path).expect("read the browser tests' helper");
    let defaulted = defaulted_bounds(&src);
    assert!(
        defaulted.is_empty(),
        "the browser tests' helper leaves a bound to chromiumoxide: {defaulted:#?}"
    );
}

/// The bound rule finds a helper that names neither bound, and a word in a comment names none;
/// a helper that calls both passes.
#[test]
fn the_bound_rule_finds_a_defaulted_bound() {
    let src = "// launch_timeout request_timeout\n\
               fn start() { let c = BrowserConfig::builder().build(); }\n";
    assert_eq!(
        defaulted_bounds(src),
        [
            "calls no `launch_timeout`: it leaves chromiumoxide's default bound",
            "calls no `request_timeout`: it leaves chromiumoxide's default bound",
        ]
    );
    let src = "fn start() {\n\
               let c = BrowserConfig::builder()\n\
               .launch_timeout(START_BOUND)\n\
               .request_timeout(REQUEST_BOUND)\n\
               .build();\n\
               }\n";
    assert!(defaulted_bounds(src).is_empty());
}
