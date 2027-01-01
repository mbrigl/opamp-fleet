#!/usr/bin/env bash
#
# Moved paths check for this repository: a change that moves a Rust file leaves no string that
# still names its old path. The compiler follows a moved module in the code, but not in a string:
# the move of win32 under platform/ left a test's typed path, which named the module, matching no
# test, and only the Windows run in CI found it (#294, b1b0f63af). No ADR holds this; the design
# revision of 2026-12-13 asked for it.
#
# Reads, between a base and a head, each '*.rs' file that git reads as renamed, and searches the
# head for its old path, in the string literals of the Rust code under crates/ and on the lines of
# the shell scripts under scripts/ that are no comment, where a test filter or a path stands
# unquoted as well. A Rust line that is a comment is not read, and of a Rust line only what stands
# between double quotes is. The old path is searched in three forms:
#   - the file's path, as the repository names it, in crates/ and scripts/;
#   - its path within its crate, from 'src/' on, in that crate;
#   - for a file under 'src/' but 'src/bin/', the module path it declared, such as 'a::b' for
#     'src/a/b.rs' or 'src/a/b/mod.rs', in that crate and in scripts/, and after the crate's name,
#     such as 'fleet_agent::a::b', in crates/. A module path counts only where no '::' or name
#     stands right before it, so the new path 'platform::win32::x' does not name the old
#     'win32::x'. A one-segment path counts only where the crate's name precedes it, or where two
#     more segments follow it and the first of them is 'tests' or a module the old file declares,
#     as in a test's path 'win32::tests::f'. So neither the word 'win32' in a message, nor a cast
#     'labels::text' in SQL, nor a test filter 's3::' does, nor another module of the same name,
#     as the Client's 'platform::win32::acl' after the shared crate's 'platform' moved.
# A move whose old path the head still has, written anew, is not searched. A move git does not
# pair, a file deleted and one added that differ by more than half, is not read. It is a
# heuristic: a quote escaped in a Rust string or a quote in a raw string shifts what it reads.
#
# Pure bash + git + awk. Usage:
#     scripts/check-moved-paths.sh [--root <dir>] [base [head]]
# It reads the repository it lives in, as the checks do; --root names another, as its self-test
# does with each fixture.
# Without a base, the merge base of head with origin/main (else main) is used; CI passes the
# pull request's base. A base of zeros, which a push event reports for a new branch, counts as
# none. With nothing to compare it says so. Exit code 0, 1 on a string it lists, and 2 on a base
# or head that does not resolve, an argument it does not read, or a root that is no directory.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=../.agents/lib/bash.sh
source "$(dirname "${BASH_SOURCE[0]}")/../.agents/lib/bash.sh"

# shellcheck source-path=SCRIPTDIR source=lib/git.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/git.sh"

# shellcheck source-path=SCRIPTDIR source=../.agents/lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/../.agents/lib/root.sh"
usage="scripts/check-moved-paths.sh [--root <dir>] [base [head]]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 2 "${ARGS[@]}"
set -- "${ARGS[@]}"

resolve_change "Moved paths check" "${1:-}" "${2:-HEAD}" || exit 0
base="$CHANGE_BASE" head="$(git rev-parse "$CHANGE_HEAD^{commit}")"
short_base="$(git rev-parse --short "$base")" short_head="$(git rev-parse --short "$head")"

olds=() news=()
while IFS= read -r -d '' status && IFS= read -r -d '' old && IFS= read -r -d '' new; do
  [[ "$status" == R* ]] || continue
  git cat-file -e "$head:$old" 2>/dev/null && continue
  olds+=("$old") news+=("$new")
done < <(git -c core.quotePath=false diff -M --name-status -z --diff-filter=R "$base" "$head" \
  -- '*.rs')

if ((${#olds[@]} == 0)); then
  echo "Moved paths check passed ($short_base..$short_head): no Rust file moved."
  exit 0
fi

# escape <text> — the text as an extended regular expression that matches it literally.
escape() { sed 's/[][\.*^$+?(){}|/]/\\&/g' <<< "$1"; }

# search <pattern> <old> <new> <pathspec...> — each line of the head under the pathspecs whose
# string literal, or a script's line, the pattern matches, printed as 'path:line: <old> → <new>'.
# The pattern reaches awk through the environment: an awk such as gawk reads the backslash escapes
# of a -v value, and would match a '.' it escapes as any character.
search() {
  local pattern="$1" old="$2" new="$3"
  shift 3
  git -c core.quotePath=false grep -n -I -E -e "$pattern" "$head" -- "$@" \
    | PATTERN="$pattern" LC_ALL=C awk -v head="$head:" -v old="$old" -v new="$new" '
      BEGIN { pattern = ENVIRON["PATTERN"] }
      {
        line = substr($0, length(head) + 1)
        split(line, at, ":"); path = at[1]; number = at[2]
        text = substr(line, length(path) + length(number) + 3)
        if (path ~ /\.rs$/) {
          if (text ~ /^[ \t]*\/\//) next
          n = split(text, part, "\"")
          for (i = 2; i < n; i += 2) if (part[i] ~ pattern) { hit = 1; break }
          if (!hit) next
          hit = 0
        } else if (text ~ /^[ \t]*#/) next
        printf "%s:%s: names %s, moved to %s\n", path, number, old, new
      }'
}

found="$(mktemp)"
trap 'rm -f "$found"' EXIT
for i in "${!olds[@]}"; do
  old="${olds[$i]}" new="${news[$i]}"
  search "$(escape "$old")" "$old" "$new" 'crates/*.rs' 'scripts/*.sh'
  [[ "$old" == */src/* ]] || continue
  crate="${old%%/src/*}" within="src/${old#*/src/}"
  search "$(escape "$within")" "$old" "$new" "$crate/*.rs"
  [[ "$within" == src/bin/* ]] && continue
  module="${within#src/}" module="${module%.rs}" module="${module%/mod}"
  [[ "$module" == lib || "$module" == main ]] && continue
  module="${module//\//::}"
  name="$(git show "$base:$crate/Cargo.toml" 2>/dev/null \
    | sed -n 's/^name *= *"\(.*\)"/\1/p' | head -n 1)"
  name="${name//-/_}"
  before='(^|[^:A-Za-z0-9_])' after='([^A-Za-z0-9_]|$)'
  if [[ "$module" == *::* ]]; then
    bare="$before(${name:+$name::})?$module$after"
  else
    # 'tests' and each module the old file declares, as 'a|b|tests'.
    inner="$(git show "$base:$old" 2>/dev/null \
      | sed -nE 's/^[[:space:]]*(pub(\([^)]*\))?[[:space:]]+)?mod[[:space:]]+([A-Za-z_][A-Za-z0-9_]*).*/\3/p' \
      | { cat; echo tests; } | sort -u | paste -sd '|')"
    bare="$before$module::($inner)::"
    [[ -n "$name" ]] && bare="$before($name::$module$after|$module::($inner)::)"
  fi
  search "$bare" "$old" "$new" "$crate/*.rs" 'scripts/*.sh'
  [[ -n "$name" ]] && search "$before$name::$module$after" "$old" "$new" 'crates/*.rs'
done > "$found"
mapfile -t hits < <(sort -u "$found")

if ((${#hits[@]} == 0)); then
  echo "Moved paths check passed ($short_base..$short_head): ${#olds[@]} Rust file(s) moved, no string names an old path."
  exit 0
fi
echo "Moved paths check FAILED ($short_base..$short_head): ${#hits[@]} line(s) name the old path of a moved Rust file — the compiler does not follow a string; write the new path, or build it from the code as test_support::test_path! does:" >&2
printf '  - %s\n' "${hits[@]}" >&2
exit 1
