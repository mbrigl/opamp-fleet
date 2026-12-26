//! Structural: reads `nuc.toml`, the workflows, `CONTRIBUTING.md` and the product's check scripts.
//!
//! Where the product's checks run (OPS-product-checks-in-ci-workflow): `nuc.toml` declares each for
//! the local gate, the `checks` job of `checks.yml` skips them by one variable, and the jobs of
//! `ci.yml` and the product's other workflows run their scripts. Read as text, line by line — the
//! files are the contract, and parsing TOML or YAML would add a dependency to state what a line
//! says.

use std::path::{Path, PathBuf};

/// The labels of clause 1, as the runner of template release v0.14.5 gave them.
const LABELS: [&str; 13] = [
    "Build, test and lint",
    "Client on its platform",
    "Release build of the Client",
    "Release build of the Server",
    "Release build of the HA Server",
    "Glibc floor of the Client",
    "Supply chain",
    "Fuzzing",
    "Interop with opamp-go and the Collector",
    "Service smoke test",
    "G-20 failover and load",
    "S3 store",
    "PostgreSQL store",
];

/// The workflows of clause 5 that are no gate.
const NOT_GATES: [&str; 7] = [
    "audit.yml",
    "ci.yml",
    "fuzz.yml",
    "g20.yml",
    "interop.yml",
    "release.yml",
    "service-smoke.yml",
];

/// The jobs of clause 3, each with the one step that runs its script.
const JOBS: [(&str, &str); 6] = [
    ("rust", "run: bash scripts/check-rust.sh"),
    (
        "client-windows",
        "run: bash scripts/check-client-platform.sh",
    ),
    ("client-macos", "run: bash scripts/check-client-platform.sh"),
    ("s3-store", "run: bash scripts/check-store.sh s3"),
    (
        "postgres-store",
        "run: bash scripts/check-store.sh postgres",
    ),
    (
        "actions",
        "run: bash scripts/host/github/check-action-refs.sh --resolve",
    ),
];

const VARIABLE: &str = "FLEET_GATE_SKIPS_PRODUCT";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    let file = root().join(path);
    std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()))
}

/// The lines of a YAML file that are no comment.
fn yaml_lines(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect()
}

/// The lines of the job `name` of a workflow: from its key, two spaces in, to the next key at that
/// indent or the end of the file.
fn job<'w>(lines: &[&'w str], name: &str) -> Vec<&'w str> {
    let key = format!("  {name}:");
    let start = lines
        .iter()
        .position(|line| *line == key)
        .unwrap_or_else(|| panic!("no job {name}"));
    let rest = &lines[start + 1..];
    let end = rest
        .iter()
        .position(|line| line.starts_with("  ") && !line.starts_with("   ") && line.ends_with(':'))
        .unwrap_or(rest.len());
    rest[..end].to_vec()
}

/// The job names of a workflow: each key two spaces in below `jobs:`.
fn jobs<'w>(lines: &[&'w str]) -> Vec<&'w str> {
    let start = lines
        .iter()
        .position(|line| *line == "jobs:")
        .expect("no jobs");
    lines[start + 1..]
        .iter()
        .filter(|line| line.starts_with("  ") && !line.starts_with("   ") && line.ends_with(':'))
        .map(|line| line.trim().trim_end_matches(':'))
        .collect()
}

/// The `run` array of the `[[check]]` table labelled `label`: the line after its label.
fn declared(toml: &str, label: &str) -> Vec<String> {
    let lines: Vec<&str> = toml.lines().collect();
    let at = lines
        .iter()
        .position(|line| *line == format!("label = \"{label}\""))
        .unwrap_or_else(|| panic!("nuc.toml declares no check {label:?}"));
    assert_eq!(
        lines[at - 1],
        "[[check]]",
        "{label:?} is no [[check]] table"
    );
    let run = lines[at + 1]
        .strip_prefix("run = [")
        .and_then(|run| run.strip_suffix(']'))
        .unwrap_or_else(|| panic!("{label:?} has no run line after its label"));
    run.split(", ")
        .map(|word| word.trim_matches('"').to_owned())
        .collect()
}

/// The lines of the array `key` of `nuc.toml`, each item unquoted.
fn array(toml: &str, key: &str) -> Vec<String> {
    let mut lines = toml
        .lines()
        .skip_while(|line| *line != format!("{key} = ["));
    assert!(lines.next().is_some(), "nuc.toml has no {key}");
    lines
        .take_while(|line| *line != "]")
        .map(|line| {
            line.trim()
                .trim_end_matches(',')
                .trim_matches('"')
                .to_owned()
        })
        .collect()
}

#[test]
// Verifies: OPS-product-checks-in-ci-workflow
fn the_product_checks_run_in_jobs_of_ci_yml() {
    let toml = read("nuc.toml");
    let workflows: Vec<(String, String)> = std::fs::read_dir(root().join(".github/workflows"))
        .expect("the workflows")
        .map(|entry| {
            entry
                .expect("a workflow")
                .file_name()
                .into_string()
                .expect("UTF-8")
        })
        .filter(|name| name.ends_with(".yml"))
        .map(|name| {
            let text = read(&format!(".github/workflows/{name}"));
            (name, text)
        })
        .collect();
    let workflow = |name: &str| {
        workflows
            .iter()
            .find(|(file, _)| file == name)
            .map(|(_, text)| text.as_str())
            .unwrap_or_else(|| panic!("no workflow {name}"))
    };

    // Clause 1 and clause 3: each label declared, its script run by a step of a workflow that is no
    // gate, and clause 2: each script skips on the variable before anything else.
    for label in LABELS {
        let run = declared(&toml, label);
        assert_eq!(run[0], "bash", "{label:?} runs by bash");
        let script = &run[1];
        // The arguments of the step: those of the table but --changed, which only the local gate
        // passes; a step that takes them from a matrix is read as running them.
        let arguments: Vec<&str> = run[2..]
            .iter()
            .map(String::as_str)
            .filter(|word| *word != "--changed")
            .collect();
        let arguments = arguments.join(" ");
        let step = format!("run: bash {script}");
        let steps: Vec<String> = workflows
            .iter()
            .filter(|(name, _)| name != "checks.yml")
            .flat_map(|(name, text)| {
                let step = step.as_str();
                yaml_lines(text).into_iter().filter_map(move |line| {
                    let rest = line.trim().strip_prefix(step)?;
                    (rest.is_empty() || rest.starts_with(' '))
                        .then(|| format!("{name}: {}", rest.trim()))
                })
            })
            .collect();
        assert!(
            steps.iter().any(|found| {
                let (_, given) = found.split_once(": ").expect("a step");
                given == arguments || given.contains("${{")
            }),
            "no workflow runs {script} {arguments} of {label:?}; the steps: {steps:?}"
        );
        let text = read(script);
        let code: Vec<&str> = text
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .take(4)
            .collect();
        assert_eq!(
            code,
            [
                "if [[ -n \"${FLEET_GATE_SKIPS_PRODUCT:-}\" ]]; then",
                "  echo \"skipped — a job of its own runs it in CI\"",
                "  exit 0",
                "fi",
            ],
            "{script} skips on {VARIABLE} before anything else"
        );
    }

    // Each label runs a check of its own: no two tables run the same line.
    let mut runs: Vec<Vec<String>> = LABELS.iter().map(|label| declared(&toml, label)).collect();
    runs.sort();
    runs.dedup();
    assert_eq!(
        runs.len(),
        LABELS.len(),
        "two labels of clause 1 run the same line"
    );

    // Clause 2: the gate step of the checks job sets the variable, and no other line does.
    let checks = yaml_lines(workflow("checks.yml"));
    let gate = checks
        .iter()
        .position(|line| {
            line.trim() == "run: nuc gate --verbose --ci \"$INTO\" \"$BASE\" \"$HEAD_SHA\""
        })
        .expect("the gate step of checks.yml");
    let step_end = checks[gate + 1..]
        .iter()
        .position(|line| line.trim_start().starts_with("- "))
        .map_or(checks.len(), |at| gate + 1 + at);
    let set = format!("{VARIABLE}: \"1\"");
    assert!(
        checks[gate + 1..step_end]
            .iter()
            .any(|line| line.trim() == set),
        "the gate step of checks.yml sets {set}"
    );
    let setters: Vec<String> = workflows
        .iter()
        .flat_map(|(name, text)| {
            yaml_lines(text)
                .into_iter()
                .filter(|line| line.contains(VARIABLE))
                .map(move |line| format!("{name}: {}", line.trim()))
        })
        .collect();
    assert_eq!(
        setters,
        [format!("checks.yml: {set}")],
        "only the gate step names {VARIABLE}"
    );

    // Clause 3: the jobs of ci.yml, each with the step that runs its script.
    let ci = yaml_lines(workflow("ci.yml"));
    for (name, step) in JOBS {
        assert!(
            job(&ci, name).iter().any(|line| line.trim() == step),
            "the job {name} of ci.yml runs {step}"
        );
    }

    // Clause 4: ci.yml starts as checks.yml does.
    let triggers = |lines: &[&str]| -> Vec<String> {
        let start = lines.iter().position(|line| *line == "on:").expect("on:");
        lines[start + 1..]
            .iter()
            .take_while(|line| line.starts_with(' ') || line.is_empty())
            .map(|line| line.to_string())
            .collect()
    };
    let ci_triggers = triggers(&ci);
    for trigger in [
        "  pull_request:",
        "  push:",
        "    branches: [main]",
        "  workflow_dispatch:",
        "  schedule:",
    ] {
        assert!(
            ci_triggers.iter().any(|line| line == trigger),
            "ci.yml starts on {trigger:?}"
        );
    }
    assert!(
        ci_triggers
            .iter()
            .any(|line| line.trim().starts_with("- cron: ")),
        "ci.yml runs once a week"
    );
    assert_eq!(
        ci_triggers,
        triggers(&checks),
        "ci.yml starts as checks.yml does"
    );

    // Clause 5: every workflow but checks.yml is no gate, and checks.yml holds one job.
    let not_gates = array(&toml, "not_gates");
    let expected: Vec<String> = NOT_GATES
        .iter()
        .map(|name| format!(".github/workflows/{name}"))
        .collect();
    assert_eq!(
        not_gates, expected,
        "nuc.toml names each workflow but checks.yml under not_gates"
    );
    let mut all: Vec<&str> = workflows
        .iter()
        .map(|(name, _)| name.as_str())
        .filter(|name| *name != "checks.yml")
        .collect();
    all.sort_unstable();
    assert_eq!(
        all, NOT_GATES,
        "the workflows are checks.yml and those of not_gates"
    );
    assert_eq!(
        jobs(&checks),
        ["checks"],
        "checks.yml holds the checks job alone"
    );

    // Clause 6: the markers name the checks job alone, and the text after them the jobs of
    // clause 3.
    let contributing = read("CONTRIBUTING.md");
    let marked = contributing
        .split_once("<!-- required-checks begin")
        .and_then(|(_, rest)| rest.split_once("<!-- required-checks end -->"))
        .map(|(marked, rest)| (marked.split_once("-->").expect("the marker closes").1, rest))
        .expect("the required-checks markers");
    assert_eq!(
        marked.0.trim(),
        "`checks`",
        "the markers name the checks job alone"
    );
    let after: String = marked
        .1
        .split("\n\n")
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for (name, _) in JOBS {
        assert!(
            after.contains(&format!("`{name}`")),
            "CONTRIBUTING.md names the job {name}"
        );
    }
}
