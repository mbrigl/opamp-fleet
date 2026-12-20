#!/usr/bin/env bash
#
# Self-test of scripts/check-hooks.sh.
#
# Each case copies the repository's own hooks, their blob list, and its nuc.toml into a throwaway
# git repository, changes one thing, runs the check against it, and asserts the exit code and the
# key and data of the line that names the break. The cases stand in the table
# scripts/fixtures/check-hooks.txt, which says its format and what each case breaks, so that a
# port of the check is held to them. The table is read twice, the second time against a copy of
# the check that rewords its messages.
#
# Verifies: NUC-hooks-run-nuc
# Inputs: scripts/check-hooks.sh scripts/lib/ scripts/fixtures/check-hooks.txt .githooks/ nuc.toml
#
# Usage:
#     scripts/test-check-hooks.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
CHECK="$ROOT/scripts/check-hooks.sh"
TABLE="$ROOT/scripts/fixtures/check-hooks.txt"

# repo <name> — a fixture repository with the repository's hooks, blob list, and nuc.toml, printed
# as its path.
repo() {
  local dir="$work/$1"
  mkdir -p "$dir"
  git -C "${dir:?}" init -q -b main
  cp -R "$ROOT/.githooks" "$dir/"
  cp "$ROOT/nuc.toml" "$dir/"
  echo "$dir"
}

# rules_of <dir> [<rule>] — the hook/ rules the fixture's blob list names but the one given, quoted
# and comma-separated.
rules_of() {
  awk -v but="${2:-}" '$1 == "rule" && $2 != but { printf "%s\"%s\"", (n++ ? ", " : ""), $2 }' "$1/.githooks/nuc.blobs"
}

# rule_of <dir> — the last hook/ rule the fixture's blob list names.
rule_of() { awk '$1 == "rule" { rule = $2 } END { print rule }' "$1/.githooks/nuc.blobs"; }

# placeholders <dir> <text> — sets TEXT to the text with each placeholder of the table replaced by
# the data of the fixture's blob list.
placeholders() {
  local major minor patch rule
  IFS=. read -r major minor patch < <(awk '$1 == "release" { sub(/^v/, "", $2); print $2 }' "$1/.githooks/nuc.blobs")
  rule="$(rule_of "$1")"
  TEXT="$2"
  TEXT="${TEXT//<release>/$major.$minor.$patch}"
  TEXT="${TEXT//<next-patch>/$major.$minor.$((patch + 1))}"
  TEXT="${TEXT//<next-minor>/$major.$((minor + 1)).0}"
  TEXT="${TEXT//<next-major>/$((major + 1)).0.0}"
  TEXT="${TEXT//<rules>/$(rules_of "$1")}"
  TEXT="${TEXT//<other rules>/$(rules_of "$1" "$rule")}"
  TEXT="${TEXT//<rule>/$rule}"
}

# step <dir> <step> — apply one step of a tree to the fixture. A crlf step sets CRLF, which the run
# of the check reads.
step() {
  local dir="$1" op arg path text list="$1/.githooks/nuc.blobs"
  read -r op arg <<< "$2"
  path="${arg%% *}"
  case "$op" in
    rm) rm "${dir:?}/$arg" ;;
    append) text="${arg#"$path"}" && echo "${text# }" >> "$dir/$path" ;;
    copy) cp "$dir/$path" "$dir/${arg#"$path" }" ;;
    unpin) awk -v hook="$arg" '!($1 ~ /^[0-9a-f]+$/ && $2 == hook)' "$list" > "$list.tmp" && mv "$list.tmp" "$list" ;;
    unrelease) awk '$1 != "release"' "$list" > "$list.tmp" && mv "$list.tmp" "$list" ;;
    pin) echo "$(git -C "$dir" hash-object "$dir/.githooks/$path") ${arg#"$path" }" >> "$list" ;;
    write) placeholders "$dir" "${arg#"$path" }" && printf '%s\n' "${TEXT//\\n/$'\n'}" > "$dir/$path" ;;
    crlf)
      git -C "${dir:?}" config core.autocrlf true
      awk '{ printf "%s\r\n", $0 }' "$dir/$arg" > "$dir/crlf.tmp" && cat "$dir/crlf.tmp" > "$dir/$arg" && rm "$dir/crlf.tmp"
      CRLF=1 ;;
    *) echo "fixture table: unknown step '$op'" >&2; exit 2 ;;
  esac
}

# table_cases <prefix> — run each case of the table against $CHECK. The library of the self-tests
# turns core.autocrlf off for every git; a case with a crlf step runs the check without that
# setting, so the fixture's own holds, as Git for Windows sets it.
table_cases() {
  local n=0 line want needle name tree s d out rc
  while IFS= read -r line; do
    table_row "$line" "^(pass|fail) \\| " || continue
    n=$((n + 1))
    IFS=$'\x1f' read -r want needle name tree <<< "${line// | /$'\x1f'}"
    [[ "$tree" != - ]] || tree=""
    d="$(repo "$1-$n")" CRLF=0
    needle="${needle//<rule>/$(rule_of "$d")}"
    while IFS= read -r s; do [[ -z "$s" ]] || step "$d" "$s"; done <<< "${tree//; /$'\n'}"
    if ((CRLF)); then
      out="$(GIT_CONFIG_COUNT=0 bash "$CHECK" --root "$d" 2>&1)"; rc=$?
    else
      out="$(bash "$CHECK" --root "$d" 2>&1)"; rc=$?
    fi
    table_case "$name" "$want" "$needle" "$rc" "$out"
  done < "$TABLE"
  ((n > 0)) || { echo "FAIL: no case read from $TABLE" >&2; failed=$((failed + 1)); }
}
table_cases table

# --- the key decides, not the wording ------------------------------------------------------

# Every message the table expects, reworded in a copy of the check, its keys and its data kept: the
# table still passes.
copy="$work/reworded/scripts"
mkdir -p "$copy"
cp -R "$ROOT/scripts/lib" "$copy/"
sed -E '/\[hooks\//s/ (a|is|no|not|the|of|it) / reworded /g' "$CHECK" > "$copy/check-hooks.sh"
keyed="$(grep -c '\[hooks/' "$CHECK")"
check "a copy of the check rewords each message with a key" \
  test "$keyed" -gt 0 -a "$keyed" -eq "$(grep -c ' reworded .*\[hooks/' "$copy/check-hooks.sh")"
CHECK="$copy/check-hooks.sh"
table_cases reworded

# --- summary -------------------------------------------------------------------------------

summary "Hooks pin check self-test"
