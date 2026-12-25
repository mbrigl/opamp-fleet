#!/usr/bin/env bash
#
# The check of the GitHub adapter: the rules that read the files GitHub reads under .github/
# (NUC-host-is-an-adapter §2). They stood in scripts/check-docs.sh, which reads no file of the
# adapter any more, and keep their rule and reason with the area github in place of docs, so that
# 'docs/template-identity:codeowners' is now 'github/template-identity:codeowners'. Each finding
# ends in '[<key>:<reason>]', and each rule is one item below. The cases stand in the table
# scripts/host/github/fixtures/check-github.txt.
#
#   github/check-lists
#      The workflows agree with the local runner and the required checks
#      (NUC-checks-are-bash §5, NUC-host-is-an-adapter §4). Every job of a workflow under
#      .github/workflows/ runs the list of scripts/check-all.sh on a one-line 'run: bash
#      scripts/check-all.sh' step, or on a one-line 'run: nuc gate --ci' step with three variables
#      in double quotes, '--verbose' before '--ci' or at the end, and runs no other script under
#      scripts/ itself. The required status checks named between the 'required-checks' markers in
#      CONTRIBUTING.md name the jobs of .github/workflows/checks.yml. A script a job runs beside
#      the runner is a second list that drifts from the first, and a job that does not run the
#      runner's list does work CI does and the local gate cannot (AGENTS.md, section 5). A
#      toolchain is set up as steps of that job, which run no script. A workflow check-all.sh
#      names on a '# Not a gate:' line, one that publishes rather than checks, is exempt, while
#      each script it runs must be one check-all.sh runs, by a 'run' line or as a script it finds
#      in a subdirectory of scripts/host/. A job with a matrix reports one check run per entry,
#      so CONTRIBUTING.md names it by those, '<job> (<values>)', and never by its bare name. A
#      step counts as running a script only on a line 'run: bash scripts/<name>.sh': a script
#      named in a block scalar ('run: |') or on a folded continuation line is not seen. A job
#      is seen only where its name stands without quotes, indented by two spaces, with nothing
#      but a comment after the colon. The rule docs/check-lists of scripts/check-docs.sh holds
#      the local runner to the scripts under scripts/.
#   github/template-identity
#      Setup done: once TEMPLATE-SETUP.md is gone, .github/CODEOWNERS has an active rule and no
#      longer its TODO (step 1 of the setup), and the issue template
#      .github/ISSUE_TEMPLATE/template-finding.md, whose findings go to the template's repository,
#      is gone (NUC-template-learns-from-projects §6). The rule docs/template-identity of
#      scripts/check-docs.sh holds the other placeholders. A file that does not exist has nothing
#      to check.
#   github/opens-no-issue
#      No file of the template opens an issue on its own: only a human sends a finding
#      (NUC-template-learns-from-projects §4). While TEMPLATE-SETUP.md exists, the rule reads every
#      text file under .github/ in the forms of scripts/lib/issue.sh, each its reason, as the rule
#      docs/opens-no-issue of scripts/check-docs.sh reads the scripts, hooks, and skills. After the
#      setup the files are the project's, and the rule reads none.
#
# Pure bash + coreutils/grep/sed/awk, plus git to list the files. Usage:
#     scripts/host/github/check-github.sh [--root <dir>]
# The root defaults to this repository; scripts/host/github/test-check-github.sh passes fixtures.
# Exit code 0 when all rules pass, 1 otherwise, and 2 on an argument it does not read or a root
# that is no directory.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=../../lib/bash.sh
source "$(dirname "${BASH_SOURCE[0]}")/../../lib/bash.sh"

# shellcheck source-path=SCRIPTDIR source=../../lib/check.sh
source "$(dirname "${BASH_SOURCE[0]}")/../../lib/check.sh"
# shellcheck source-path=SCRIPTDIR source=../../lib/host.sh
source "$(dirname "${BASH_SOURCE[0]}")/../../lib/host.sh"
# shellcheck source-path=SCRIPTDIR source=../../lib/issue.sh
source "$(dirname "${BASH_SOURCE[0]}")/../../lib/issue.sh"

# shellcheck source-path=SCRIPTDIR source=../../lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/../../lib/root.sh"
usage="scripts/host/github/check-github.sh [--root <dir>]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 0 "${ARGS[@]}"

check_check_lists() {  # github/check-lists
  local rel_wf=".github/workflows/checks.yml" rel_all="scripts/check-all.sh"
  local wf="$ROOT/$rel_wf" all="$ROOT/$rel_all" readme="$ROOT/CONTRIBUTING.md"
  local f
  for f in "$wf" "$all" "$readme"; do
    if [[ ! -f "$f" ]]; then
      add_error "${f#"$ROOT"/}: not found — the check lists cannot be compared [github/check-lists:absent]"
      return
    fi
  done

  # The workflows: the jobs of checks.yml, which alone are the required checks, and the
  # scripts each job of every workflow runs. A gate job runs the list of the local runner,
  # scripts/check-all.sh, by the runner or by 'nuc gate --ci', and runs no other script under
  # scripts/ itself (NUC-host-is-an-adapter §4): a script a job runs beside the runner is a
  # second list to keep in step, and a job that does not run the runner's list is work CI does
  # and the local gate cannot, as a derived project's toolchain job written inline once left
  # the pre-push hook without the build and the tests. A toolchain is set up as steps of that
  # job, which run no script. A workflow that publishes rather than checks, such as a release,
  # builds and uploads with commands of its own that no push could run; the local runner names
  # it on a line '# Not a gate: .github/workflows/<file>', and its jobs may then run their own
  # commands and scripts, while each script they run must be one the runner runs. checks.yml is
  # the gate and cannot be named.
  local not_gate=() name
  while IFS= read -r name; do
    if [[ "$ROOT/$name" == "$wf" ]]; then
      add_error "$rel_all: '# Not a gate: $name' names the workflow of the required checks [github/check-lists:gate]"
    elif [[ ! "$name" =~ ^\.github/workflows/[A-Za-z0-9._-]+\.ya?ml$ || ! -f "$ROOT/$name" ]]; then
      add_error "$rel_all: '# Not a gate: $name' names no workflow of this repository [github/check-lists:nonworkflow]"
    fi
    not_gate+=("$name")
  done < <(sed -n 's/^#[[:space:]]*Not a gate:[[:space:]]*\([^[:space:]]*\).*/\1/p' "$all")
  local line job="" job_runner=0 in_jobs=0 file rel is_checks is_gate key="" script
  local wf_jobs=() published=() matrix_jobs=()
  # The other call of the runner's list: one line 'run: nuc gate --ci' with three variables in
  # double quotes, '--verbose' before '--ci' or at the end, as nuc reads such a step.
  local gate_ci='^[[:space:]]*(-[[:space:]]+)?run:[[:space:]]+nuc[[:space:]]+gate([[:space:]]+--verbose)?[[:space:]]+--ci([[:space:]]+"\$[A-Z0-9_]+"){3}([[:space:]]+--verbose)?[[:space:]]*$'
  # job_done — report the gate job just parsed when none of its steps ran the runner's list.
  job_done() {
    [[ -n "$job" ]] && ((is_gate && job_runner == 0)) \
      && add_error "$rel: job '$job' does not run the list of $rel_all on a one-line 'run: bash $rel_all' or 'run: nuc gate --ci' step — the local gate cannot run what it does [github/check-lists:inline]"
    job=""
  }
  for file in "$ROOT"/.github/workflows/*.yml "$ROOT"/.github/workflows/*.yaml; do
    [[ -f "$file" ]] || continue
    rel="${file#"$ROOT"/}" in_jobs=0 job="" job_runner=0 is_checks=0 is_gate=1
    [[ "$file" == "$wf" ]] && is_checks=1
    _contains "$rel" "${not_gate[@]}" && is_gate=0
    while IFS= read -r line; do
      [[ "$line" == "jobs:"* ]] && { in_jobs=1; continue; }
      # Another key of the top level ends the jobs: 'on:' may stand below them.
      [[ "$line" =~ ^[^[:space:]#] ]] && in_jobs=0
      ((in_jobs)) || continue
      # A job's name as GitHub allows it: letters, digits, '-', and '_', no digit or '-' first.
      if [[ "$line" =~ ^\ \ ([A-Za-z_][A-Za-z0-9_-]*):([[:space:]]+#.*|[[:space:]]*)$ ]]; then
        job_done
        job="${BASH_REMATCH[1]}"
        job_runner=0
        ((is_checks)) && wf_jobs+=("$job")
        key=""
        continue
      fi
      # A job with a matrix reports one check run per entry, '<job> (<values>)', never '<job>'.
      # The matrix is the one under the job's 'strategy:', in block or in flow style; a 'matrix'
      # elsewhere, such as an output that computes one, is no strategy of this job.
      [[ "$line" =~ ^\ {4}([a-z][a-z-]*): ]] && key="${BASH_REMATCH[1]}"
      if ((is_checks)) && [[ -n "$job" ]] \
        && { [[ "$key" == strategy && "$line" =~ ^\ {6}matrix: ]] \
          || [[ "$line" =~ ^\ {4}strategy:.*[{,][[:space:]]*matrix: ]]; }; then
        _contains "$job" "${matrix_jobs[@]}" || matrix_jobs+=("$job")
      fi
      if [[ "$line" =~ $gate_ci ]]; then
        job_runner=$((job_runner + 1))
        continue
      fi
      [[ "$line" =~ run:[[:space:]]+bash[[:space:]]+(scripts/(host/[A-Za-z0-9._-]+/)?[A-Za-z0-9._-]+\.sh) ]] \
        || continue
      script="${BASH_REMATCH[1]}"
      if [[ "$script" == "$rel_all" ]]; then
        job_runner=$((job_runner + 1))
      elif ((is_gate)); then
        add_error "$rel: job '$job' runs $script itself — a gate job runs the list of $rel_all, which runs it [github/check-lists:direct]"
      else
        published+=("$script")
      fi
    done < "$file"
    job_done
  done
  if ((${#wf_jobs[@]} == 0)); then
    add_error "$rel_wf: no jobs found under 'jobs:' — the check lists cannot be compared [github/check-lists:jobless]"
    return
  fi

  # The local runner: every 'run <label> <script>' line, and every script of a host's
  # subdirectory that it finds there by convention (NUC-host-is-an-adapter §3). A runner that runs
  # nothing is the rule docs/check-lists' to report.
  local all_scripts=() s
  while IFS= read -r line; do
    [[ "$line" =~ ^[[:space:]]*run[[:space:]]+\"[^\"]*\"[[:space:]]+(scripts/[A-Za-z0-9._-]+\.sh) ]] \
      && all_scripts+=("${BASH_REMATCH[1]}")
  done < "$all"
  if ((${#all_scripts[@]})); then
    while IFS= read -r line; do all_scripts+=("$line"); done < <(host_scripts "$ROOT")
    for s in "${published[@]}"; do
      _contains "$s" "${all_scripts[@]}" \
        || add_error "$rel_all: does not run '$s', which a workflow that is no gate runs — CI and the local gate disagree [github/check-lists:unrun]"
    done
  fi

  # The contributing guide: the check names fenced by the 'required-checks' markers, which a
  # maintainer copies into the ruleset. Rulesets name checks as they report: a job by its name, a
  # job with a matrix by one check run per entry, '<job> (<values>)'. A name that does not report
  # is a required check that never arrives and blocks every pull request. Which values a matrix
  # has is the workflow's; the check holds only the form.
  local in_block=0 readme_names=() readme_jobs=() base
  while IFS= read -r line; do
    [[ "$line" == *"required-checks begin"* ]] && { in_block=1; continue; }
    [[ "$line" == *"required-checks end"* ]] && { in_block=0; continue; }
    ((in_block)) || continue
    # shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
    while IFS= read -r name; do
      readme_names+=("$name")
    done < <(grep -oE '`[A-Za-z_][A-Za-z0-9_-]*( \([^`()]+\))?`' <<< "$line" | tr -d '`')
  done < "$readme"
  if ((${#readme_names[@]} == 0)); then
    add_error "CONTRIBUTING.md: no job names between the 'required-checks' markers — the required status checks are unverifiable [github/check-lists:unnamed]"
    return
  fi

  for name in "${readme_names[@]}"; do
    base="${name%% (*}"
    readme_jobs+=("$base")
    if ! _contains "$base" "${wf_jobs[@]}"; then
      add_error "CONTRIBUTING.md: required check '$name' is not a job of $rel_wf — a ruleset would wait for a check that never reports [github/check-lists:unreported]"
    elif [[ "$name" == "$base" ]] && _contains "$base" "${matrix_jobs[@]}"; then
      add_error "CONTRIBUTING.md: required check '$name' is a job with a matrix, which reports as '$name (<values>)' — name each check run [github/check-lists:matrix]"
    elif [[ "$name" != "$base" ]] && ! _contains "$base" "${matrix_jobs[@]}"; then
      add_error "CONTRIBUTING.md: required check '$name' names a check run of '$base', which has no matrix and reports as '$base' [github/check-lists:nomatrix]"
    fi
  done
  for job in "${wf_jobs[@]}"; do
    _contains "$job" "${readme_jobs[@]}" \
      || add_error "CONTRIBUTING.md: job '$job' of $rel_wf is missing from the required checks — it would run without gating a merge [github/check-lists:ungated]"
  done
}

check_template_identity() {  # github/template-identity
  [[ -f "$ROOT/TEMPLATE-SETUP.md" ]] && return
  local owners=".github/CODEOWNERS" finding=".github/ISSUE_TEMPLATE/template-finding.md"
  if [[ -f "$ROOT/$owners" ]]; then
    grep -qE '^# TODO: add a code owner' "$ROOT/$owners" \
      && add_error "$owners: the instruction to add a code owner is still there; remove it once the rules are active [github/template-identity:instruction]"
    grep -qE '^[^#[:space:]]' "$ROOT/$owners" \
      || add_error "$owners: no active rule; name the code owner and uncomment the two rules [github/template-identity:codeowners]"
  fi
  [[ -f "$ROOT/$finding" ]] \
    && add_error "$finding: the template's form for findings about itself is still here; delete it, since a finding goes to the template's repository (NUC-template-learns-from-projects §6) [github/template-identity:finding]"
  return 0
}

check_opens_no_issue() {  # github/opens-no-issue
  [[ -f "$ROOT/TEMPLATE-SETUP.md" ]] || return 0
  local f files=() file line reason
  # The text files under .github/: tracked and new ones, without what .gitignore excludes, or
  # every file outside a work tree. grep -I passes a binary one over.
  while IFS= read -r f; do
    [[ -f "$ROOT/$f" ]] && grep -Iq -- . "$ROOT/$f" 2>/dev/null && files+=("$ROOT/$f")
  done < <(
    if git -C "$ROOT" rev-parse --is-inside-work-tree > /dev/null 2>&1; then
      git -C "$ROOT" ls-files --cached --others --exclude-standard -- .github
    elif [[ -d "$ROOT/.github" ]]; then
      (cd "$ROOT" && find .github -type f | sed 's|^\./||')
    fi | LC_ALL=C sort -u
  )
  while IFS=$'\t' read -r file line reason; do
    add_error "${file#"$ROOT"/}:$line: opens an issue on its own ($reason) — only a human sends a finding, and no file of the template sends anything (NUC-template-learns-from-projects §4) [github/opens-no-issue:$reason]"
  done < <(issue_openers "${files[@]}")
}

check_check_lists
check_template_identity
check_opens_no_issue

if ((${#errors[@]} > 0)); then
  echo "GitHub adapter checks FAILED:"
  echo
  for e in "${errors[@]}"; do echo "  - $e"; done
  echo
  echo "${#errors[@]} problem(s) found."
  exit 1
fi

echo "GitHub adapter checks passed."
exit 0
