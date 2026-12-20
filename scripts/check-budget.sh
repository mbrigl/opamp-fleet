#!/usr/bin/env bash
#
# Budget check of the template's rule text (NUC-rule-text-is-budgeted).
#
# Counts the words of each item an agent reads as rules, and compares each count with its line in
# scripts/budget.txt. The items are AGENTS.md, each skill under .agents/skills/ with all its
# Markdown files together, and the Decision and Enforcement of each NUC- ADR, their headings left
# out, read as scripts/lib/adr.sh reads a section. A line is
# '<count> <item>', the item named by its path: 'AGENTS.md', '.agents/skills/<name>/', or
# 'docs/adr/NUC-<slug>.md'. The cases stand in scripts/fixtures/check-budget.txt.
#
# A word is a run of bytes between ASCII white space: blank, tab, newline, vertical tab, form feed,
# and carriage return. The check counts by bytes itself, since 'wc -w' moves with the locale, the
# version of coreutils, and the implementation: each byte of a word becomes a 'w', so that no tool
# reads a character, and each line that holds one is a word.
#
# A count that differs from its line fails either way: a rise waits for the human, and a cut is
# recorded in the change that makes it. The template, where TEMPLATE-SETUP.md exists, also fails
# an item without a line and a line that names no item. A derived project only compares the items
# it has with their lines: its own skills are no item of the template, and its setup removes some
# that are.
#
# Pure bash + coreutils/grep/sed/awk. Usage:
#     scripts/check-budget.sh [--root <dir>]
# The root defaults to this repository; scripts/test-check-budget.sh passes fixtures.
# Exit code 0 when the check passes, 1 otherwise, and 2 on an argument it does not read.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/bash.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/bash.sh"

# shellcheck source-path=SCRIPTDIR source=lib/check.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/check.sh"

# shellcheck source-path=SCRIPTDIR source=lib/adr.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/adr.sh"

# shellcheck source-path=SCRIPTDIR source=lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/root.sh"
usage="scripts/check-budget.sh [--root <dir>]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 0 "${ARGS[@]}"

list="scripts/budget.txt"
template=; [[ -f "$ROOT/TEMPLATE-SETUP.md" ]] && template=1

# words <item> — the count of words of one item, as the header says.
words() {
  local -x LC_ALL=C
  case "$1" in
    */) find "$ROOT/$1" -type f -name '*.md' -print0 | sort -z | xargs -0 -r cat ;;
    docs/adr/*) { adr_section Decision < "$ROOT/$1"; adr_section Enforcement < "$ROOT/$1"; } \
      | sed -e '/^## Decision$/d' -e '/^## Enforcement$/d' ;;
    *) cat "$ROOT/$1" ;;
  esac | tr '\t\v\f\r ' '[\n*]' | tr -c '\n' w | grep -c w
}

# The items this tree has. Only an item compared with its line, or one the template lacks a line
# for, is counted: a derived project's own skill is never read.
declare -A have=()
[[ -f "$ROOT/AGENTS.md" ]] && have[AGENTS.md]=1
for d in "$ROOT"/.agents/skills/*/; do [[ -d "$d" ]] && have[".agents/skills/$(basename "$d")/"]=1; done
for f in "$ROOT"/docs/adr/NUC-*.md; do [[ -f "$f" ]] && have["docs/adr/${f##*/}"]=1; done
compared=0 total=0

if [[ ! -f "$ROOT/$list" ]]; then
  add_error "$list: not found — it holds one line '<count> <item>' per item of the rule text (NUC-rule-text-is-budgeted) [budget/list:absent]"
else
  declare -A seen=()
  n=0
  while IFS= read -r line || [[ -n "$line" ]]; do
    n=$((n + 1))
    [[ "$line" =~ ^[[:space:]]*(#|$) ]] && continue
    if [[ ! "$line" =~ ^([0-9]+)\ ([^ ]+)$ ]]; then
      add_error "$list:$n: '$line' is no line '<count> <item>' [budget/list:malformed]"
      continue
    fi
    want="${BASH_REMATCH[1]}" item="${BASH_REMATCH[2]}"
    seen["$item"]=1
    if [[ ! -v have["$item"] ]]; then
      [[ -n "$template" ]] \
        && add_error "$list:$n: names $item, which is no item of the rule text — remove the line [budget/list:gone]"
      continue
    fi
    got="$(words "$item")"
    compared=$((compared + 1)) total=$((total + got))
    if ((got > want)); then
      add_error "$item: $got words over its line of $want — a rise is the human's to accept: raise the line in $list and name it in the hand-off (NUC-rule-text-is-budgeted) [budget/size:over]"
    elif ((got < want)); then
      add_error "$item: $got words under its line of $want — record the cut: lower the line in $list to $got [budget/size:under]"
    fi
  done < "$ROOT/$list"
  if [[ -n "$template" ]]; then
    for item in "${!have[@]}"; do
      [[ -v seen["$item"] ]] \
        || add_error "$item: no line in $list — add '$(words "$item") $item', and name it in the hand-off [budget/list:missing]"
    done
  fi
fi

if ((${#errors[@]})); then
  echo "Budget check FAILED:" >&2
  printf '  - %s\n' "${errors[@]}" >&2
  exit 1
fi

echo "Budget check passed ($compared items, $total words, each as its line in $list records). [budget/check:passed]"
exit 0
