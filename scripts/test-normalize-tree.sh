#!/usr/bin/env bash
#
# Self-test of the map script of the normalize skill, .agents/skills/normalize/remap.sh, on the
# real tree.
# Verifies: NUC-decisions-are-proposed-then-accepted
#
# Every ADR of a copy of this repository is moved to a new identifier, its file renamed, and the
# criteria of the specification in a cycle; every other self-test still passes in the copy. So no
# fixture carries a literal identifier whose move by a re-cut would break it. The template setup
# self-test reads the record itself, which the map script leaves alone, so it is not run.
# scripts/test-normalize-remap.sh holds the cases of the script on fixtures.
#
# Inputs: .agents/skills/normalize/ scripts/lib/pin.sh docs/adr/ docs/SPECIFICATION.md
# Repeats the others: the costliest self-test runs each of the rest again. It runs by its inputs on
# every pull request, one that changes a script included (NUC-checks-are-bash §6), and always on
# main and weekly. A self-test that takes up a literal identifier fails it there.
#
# Usage:
#     scripts/test-normalize-tree.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"

copy="$work/tree"
mkdir -p "$copy"
(cd "$ROOT" && git ls-files --cached --others --exclude-standard | while IFS= read -r f; do
  [[ -e "$f" || -L "$f" ]] && printf '%s\0' "$f"
done | tar cf - --null -T -) | tar xf - -C "$copy"
git -C "$copy" init -q && git -C "$copy" add -A
# moved <identifier> — a new identifier for it: its slug with 'moved' as a further word, or in
# place of its last word where it already has five.
moved() {
  local slug="${1#*-}"
  [[ "$slug" =~ ^([^-]+-){4}[^-]+$ ]] && slug="${slug%-*}"
  printf '%s-%s-moved' "${1%%-*}" "$slug"
}
: > "$work/map-tree"
for f in "$copy"/docs/adr/[A-Z]*-*.md; do
  n="$(basename "$f" .md)"
  printf '%s %s\n' "$n" "$(moved "$n")" >> "$work/map-tree"
  mv "$f" "$copy/docs/adr/$(moved "$n").md"
done
mapfile -t goals < <(grep -oE '^[-0-9. ]*\*\*G-[0-9]+\*\*' "$copy/docs/SPECIFICATION.md" | grep -oE 'G-[0-9]+')
mapfile -t quals < <(grep -oE '^[-0-9. ]*\*\*Q-[0-9]+\*\*' "$copy/docs/SPECIFICATION.md" | grep -oE 'Q-[0-9]+')
# cycle <ids...> — one map line per criterion, each to the next and the last to the first.
cycle() {
  local i
  for ((i = 0; i < $#; i++)); do
    printf '%s %s\n' "${@:i+1:1}" "${@:(i + 1) % $# + 1:1}"
  done
}
{ cycle "${goals[@]}"; cycle "${quals[@]}"; } >> "$work/map-tree"
(cd "$copy" && bash .agents/skills/normalize/remap.sh "$work/map-tree") > "$work/out" 2>&1; rc=$?
check "a move of the real tree's ADRs and a cycle of its criteria exit 0" test "$rc" -eq 0
((rc == 0)) || sed 's/^/    /' "$work/out" >&2
pids=()
names=()
for t in "$copy"/scripts/test-*.sh; do
  case "$t" in */test-template-setup.sh | */test-normalize-tree.sh) continue ;; esac
  name="$(basename "$t")"
  names+=("$name")
  bash "$t" > "$work/$name.log" 2>&1 &
  pids+=("$!")
done
for i in "${!pids[@]}"; do
  wait "${pids[$i]}"; rc=$?
  check "${names[$i]} passes after a cycle of the real tree" test "$rc" -eq 0
  ((rc == 0)) || sed 's/^/    /' "$work/${names[$i]}.log" >&2
done

summary "Normalize tree self-test"
