#!/usr/bin/env bash
#
# Self-test of scripts/check-devcontainer.sh.
# Verifies: NUC-container-hides-host-daemon NUC-hooks-run-nuc
#
# Each case builds a fixture under a temporary directory — a devcontainer.json with comments, two
# pinned Features, one of them nuc's, and the postStartCommand that enables the git hooks, the lock
# that resolves them, and the editor settings that pin the container-management extension to the
# host — runs the check against it, and asserts the exit code and, for a failing case, the message
# that names the violation. The cases stand in scripts/fixtures/check-devcontainer.txt, which says
# its format, so that a port of the check is held to them: the baseline passes, what binds when
# the project has no Dev Container or no VS Code settings, and the cases that break one clause of
# NUC-container-hides-host-daemon each, a socket mount also in a config longer than a pipe holds,
# a Dev Container without the nuc Feature (NUC-hooks-run-nuc §4), and a lock that pins the nuc
# Feature at no version or one older than the minimum of nuc.toml (NUC-hooks-run-nuc §3), and a
# file of the three that is no JSON.
# One case stays here, files that start with a byte-order mark, which no row of the table shows.
# The table is read twice, the second time against a copy of the check that rewords its messages,
# and the reader of the table is checked on fields of its own.
#
# Inputs: scripts/check-devcontainer.sh scripts/lib/ scripts/fixtures/check-devcontainer.txt
#
# Usage:
#     scripts/test-check-devcontainer.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
CHECK="$ROOT/scripts/check-devcontainer.sh"

# The postStartCommand that enables the git hooks and the merge settings, as the repository's own
# writes it; config writes the value of post_start, none when it is empty.
DRIVER="merge.adr-index.driver '.githooks/merge-adr-index %O %A %B %S %X %Y'"
POST_START='{ "hooks": "git config core.hooksPath .githooks", "merge": "git config merge.ff false && git config pull.ff only", "index": "git config '"$DRIVER"'" }'
post_start="$POST_START"

# config <dir> <feature id> [extra json lines...] — write devcontainer.json with the Feature and
# the one nuc_feature holds, none when it is empty, the postStartCommand post_start holds, and,
# before the features block, any extra top-level lines given.
NUC_FEATURE="ghcr.io/hivevm/features/nuc:0"
nuc_feature="$NUC_FEATURE"
config() {
  local dir="$1" feature="$2"; shift 2
  {
    echo '{'
    echo '  "name": "fixture",'
    echo '  // A comment: the container has no socket mount.'
    echo '  "image": "mcr.microsoft.com/devcontainers/base:debian",'
    [[ -z "$post_start" ]] || echo "  \"postStartCommand\": $post_start,"
    printf '  %s\n' "$@"
    echo '  "features": {'
    echo '    // The Features.'
    if [[ -n "$nuc_feature" ]]; then
      echo "    \"$feature\": {},"
      echo "    \"$nuc_feature\": {}"
    else
      echo "    \"$feature\": {}"
    fi
    echo '  },'
    echo '  "customizations": { "vscode": { "extensions": [] } }'
    echo '}'
  } > "$dir/.devcontainer/devcontainer.json"
}

# lock <dir> <feature ids...> — write devcontainer-lock.json resolving the given Features, each at
# version 1.0.0, or at the version after an '=' in '<id>=<version>', and with no version field
# after an '=' alone.
lock() {
  local dir="$1"; shift
  local id spec version
  {
    echo '{'
    echo '  "features": {'
    for spec in "$@"; do
      id="${spec%%=*}" version=1.0.0
      [[ "$spec" != *=* ]] || version="${spec#*=}"
      echo "    \"$id\": {"
      [[ -z "$version" ]] || echo "      \"version\": \"$version\","
      echo '      "resolved": "example@sha256:0000",'
      echo '      "integrity": "sha256:0000"'
      echo '    },'
    done
    echo '  }'
    echo '}'
  } > "$dir/.devcontainer/devcontainer-lock.json"
}

# settings <dir> <extension kind json> — write .vscode/settings.json with the given block.
settings() {
  local dir="$1" kind="$2"
  {
    echo '{'
    echo '  // Keep the container-management extension on the host side.'
    echo "  \"remote.extensionKind\": $kind"
    echo '}'
  } > "$dir/.vscode/settings.json"
}

# repo <name> — a fixture that passes every check, printed as its path.
repo() {
  local dir="$work/$1"
  mkdir -p "$dir/.devcontainer" "$dir/.vscode"
  config "$dir" "ghcr.io/devcontainers/features/github-cli:1"
  lock "$dir" "ghcr.io/devcontainers/features/github-cli:1" "$NUC_FEATURE"
  settings "$dir" '{ "ms-azuretools.vscode-containers": ["ui"] }'
  echo "$dir"
}

# --- cases read from the fixture table ----------------------------------------------------

TABLE="$ROOT/scripts/fixtures/check-devcontainer.txt"

# table_cases <prefix> — run each case of the table against $CHECK. The Feature, the extra lines,
# and the postStartCommand of a case are kept, so that a step that writes devcontainer.json again
# keeps the changes of the steps before it.
table_cases() {
  local n=0 line want needle name tree s op arg d feature path text pad='<pad ([0-9]+)>'
  local -a extras ids
  while IFS= read -r line; do
    table_row "$line" "^(pass|fail) \\| " || continue
    n=$((n + 1))
    IFS=$'\x1f' read -r want needle name tree <<< "${line// | /$'\x1f'}"
    d="$(repo "$1-$n")"
    feature="ghcr.io/devcontainers/features/github-cli:1" extras=() post_start="$POST_START"
    nuc_feature="$NUC_FEATURE"
    [[ "$tree" != - ]] || tree=""
    while IFS= read -r s; do
      [[ -n "$s" ]] || continue
      while [[ "$s" =~ $pad ]]; do
        s="${s/"${BASH_REMATCH[0]}"/"$(printf '%*s' "${BASH_REMATCH[1]}" '' | tr ' ' z)"}"
      done
      read -r op arg <<< "$s"
      case "$op" in
        rm) rm -r "${d:?}/$arg" ;;
        extra) extras+=("$arg") ;;
        post) post_start="$arg" ;;
        feature) feature="$arg" ;;
        nuc) nuc_feature="$arg" ;;
        lock) read -r -a ids <<< "$arg"; lock "$d" "${ids[@]}" ;;
        settings) settings "$d" "$arg" ;;
        write)
          path="${arg%% *}" text="${s#write "${arg%% *}" }"
          mkdir -p "$(dirname "$d/$path")" && printf '%s' "${text//\\n/$'\n'}" > "$d/$path" ;;
        *) echo "fixture table: unknown step '$op'" >&2; exit 1 ;;
      esac
      case "$op" in extra | post | feature | nuc) config "$d" "$feature" "${extras[@]}" ;; esac
    done <<< "${tree//; /$'\n'}"
    post_start="$POST_START" nuc_feature="$NUC_FEATURE"
    out="$(bash "$CHECK" --root "$d" 2>&1)"
    table_case "$name" "$want" "$needle" "$?" "$out"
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
sed -E '/\[devcontainer\//s/ (a|is|no|not|the) / reworded /g' "$CHECK" > "$copy/check-devcontainer.sh"
keyed="$(grep -c '\[devcontainer/' "$CHECK")"
check "a copy of the check rewords each message with a key" \
  test "$keyed" -gt 0 -a "$keyed" -eq "$(grep -c ' reworded .*\[devcontainer/' "$copy/check-devcontainer.sh")"
CHECK="$copy/check-devcontainer.sh"
table_cases reworded

# holds and lacks <output> <field>, and refused <field> — what the reader of a table says of a
# field.
# shellcheck disable=SC2317,SC2329 # run by check
holds() { (table_holds "$1" "$2") 2>/dev/null; }
# shellcheck disable=SC2317,SC2329 # run by check
lacks() { ! holds "$@"; }
# shellcheck disable=SC2317,SC2329 # run by check
refused() { (table_holds "" "$1") 2>/dev/null; (($? == 2)); }
said=$'  - a.md:3: free words "some term" [area/rule-x:why]\n  - b.md: other words [area/rule-x:else]'
check "a key at the end of a line holds" holds "$said" "area/rule-x:why"
check "a key and the data of its line hold" holds "$said" 'area/rule-x:why @ a.md:3 @ "some term"'
check "'-' holds on anything" holds "$said" "-"
check "'!' holds where no line has the key" holds "$said" "!area/rule-x:gone"
check "'!' with a subject holds where the line with the key lacks it" holds "$said" "!area/rule-x:else @ a.md"
check "a key no line has does not hold" lacks "$said" "area/rule-x:gone"
check "a key inside a line does not hold" lacks "[area/rule-x:why] and more" "area/rule-x:why"
check "a subject on another line does not hold" lacks "$said" "area/rule-x:else @ a.md"
check "'!' does not hold where a line has the key" lacks "$said" "!area/rule-x:why"
check "subjects in the order of the field hold" holds "A then B [a/b:c]" "a/b:c @ A @ B"
check "subjects in the other order do not hold" lacks "B then A [a/b:c]" "a/b:c @ A @ B"
check "a subject named twice needs the line to name it twice" lacks "A [a/b:c]" "a/b:c @ A @ A"
check "a number inside a longer one does not hold" lacks "x 12 [a/b:c]" "a/b:c @ 2"
check "a name inside a longer hyphenated one does not hold" lacks "aa-rule a-rule-two [a/b:c]" "a/b:c @ a-rule"
check "a subject after a place that is no datum of its own holds" holds "xaaa aa [a/b:c]" "a/b:c @ aa"
check "a subject only in the key does not hold" lacks "  - broken [docs/links:broken]" "docs/links:broken @ docs"
check "'!' with subjects holds on a line with them in the other order" \
  holds "  - b.md, then a.md [docs/x:y]" "!docs/x:y @ a.md @ b.md"
check "'!' with subjects does not hold on a line with them in its order" \
  lacks "  - a.md, then b.md [docs/x:y]" "!docs/x:y @ a.md @ b.md"
check "a wording in the field is refused" refused "does not pin the extension"
check "a wording after a key is refused" refused "area/rule-x:why @ does not pin"
check "a rule without a reason word is refused" refused "area/rule-x"
(table_case "no key" fail - 1 "") 2>/dev/null
check "a failing case that names no key is refused" test "$?" -eq 2

# row and skipped <line>, and stops <line> — what the reader of a table does with a line: run it,
# skip it, or stop the self-test with exit 2.
# shellcheck disable=SC2317,SC2329 # run by check
row() { (table_row "$1" "^(pass|fail) \\| " "^= [a-z]+ \\| ") 2>/dev/null; }
# shellcheck disable=SC2317,SC2329 # run by check
skipped() { row "$1"; (($? == 1)); }
# shellcheck disable=SC2317,SC2329 # run by check
stops() { row "$1"; (($? == 2)); }
check "a row is run" row "pass | - | a case | rm .vscode"
check "a blank line is skipped" skipped ""
check "a comment is skipped" skipped "  # a note"
check "a line of the other pattern is skipped" skipped "= term | text"
check "a row of an older first field stops the self-test" stops "1 | pass | - | a case | rm .vscode"
check "a stray line stops the self-test" stops "passes | a case"
# A project's own row in the format of an older release stops the reader of this table, instead
# of being skipped without a word.
printf 'pass | - | a case | -\n3 | pass | - | an old row | -\n' > "$work/stale.txt"
out="$(TABLE="$work/stale.txt" table_cases stale 2>&1)"
check "the table's reader stops on a row of an older format and names it" \
  test "$?" -eq 2 -a -n "$(grep -F '3 | pass | - | an old row' <<< "$out")"

# --- a case no row can show ----------------------------------------------------------------

# A byte-order mark is no character a row of the table shows: each file the check reads, saved
# with one as an editor may save it, still reads as JSON.
d="$(repo bom)"
for f in .devcontainer/devcontainer.json .devcontainer/devcontainer-lock.json .vscode/settings.json; do
  printf '\xEF\xBB\xBF%s' "$(cat "$d/$f")" > "$d/$f"
done
check "files that start with a byte-order mark pass" bash "$CHECK" --root "$d"

# --- summary -------------------------------------------------------------------------------

summary "Dev Container self-test"
