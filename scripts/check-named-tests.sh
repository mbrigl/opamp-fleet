#!/usr/bin/env bash
#
# A test an accepted record names exists: this project's own check, the fifth part of the
# template's scripts/check-traceability.sh until release v0.15.0 took the template's checks into
# nuc, whose port does not carry it (NUC-decisions-cite-tests). A check of this repository is a
# [[check]] table of nuc.toml, here a bash script with its self-test (NUC-checks-run-by-nuc §2).
#
#   traceability/named-tests
#      Every name an accepted ADR's '## Enforcement' section gives in backticks that reads as a
#      test's, lower case words joined by at least three underscores, is defined at the start of
#      a line of a file that is not Markdown, as a function ('fn <name>') or a field
#      ('<name>:'); a comment defines nothing. A shorter name is not read. Where the text names
#      the test's file as "`<name>` in `<path>`", or a run of names joined by ',' and 'and'
#      before ' in `<path>`' or ' (`<path>`)', line breaks allowed, the name is defined in that
#      file: a tracked file whose path is the path or ends in '/<path>'. So is a name a list item
#      gives after a path, or a run of paths joined by ',' and 'and', that a colon follows, up to
#      another path of the item: it is defined in one of them. A path is a backticked word with
#      an extension, or one ending in '/' for what lies below it, read by its link where it is
#      one; a file named elsewhere in the sentence or the item is not read. Each finding names
#      the ADR's file and the line that names the test. Its reason words: 'undefined' where no
#      file defines the name, 'elsewhere' where the file the text names does not.
#
# Proposed, superseded, and rejected ADRs are not read: a proposed one may name a test still to
# come. scripts/check-named-test-markers.sh asks, beside it, that a named test carries the
# record's marker.
#
# Pure bash + coreutils/grep/sed/awk, plus git to enumerate the repository's files: tracked plus
# new, not-yet-added files, minus everything .gitignore excludes.
#
# Usage:
#     scripts/check-named-tests.sh [--root <dir>]
# The root defaults to this repository; scripts/test-check-named-tests.sh passes fixture
# repositories. Exit code 0 when the check passes, 1 otherwise, and 2 on an argument it does not
# read or a root that is no directory.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=../.agents/lib/bash.sh
source "$(dirname "${BASH_SOURCE[0]}")/../.agents/lib/bash.sh"
# shellcheck source-path=SCRIPTDIR source=lib/adr.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/adr.sh"
# shellcheck source-path=SCRIPTDIR source=lib/check.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/check.sh"
# shellcheck source-path=SCRIPTDIR source=../.agents/lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/../.agents/lib/root.sh"
usage="scripts/check-named-tests.sh [--root <dir>]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 0 "${ARGS[@]}"
ADR_DIR="docs/adr"

if ! git -C "$ROOT" rev-parse --git-dir >/dev/null 2>&1; then
  echo "check-named-tests.sh: '$ROOT' is no git repository — its files cannot be enumerated" >&2
  exit 2
fi

# named_in_enforcement <ADR file> — each name its '## Enforcement' section gives that reads as a
# test's, as '<line><TAB><name><TAB><path or nothing>', the path the file it names for the test
# (see the header). The section is read as one text, so a name and its path may stand on
# different lines; each backticked word is a token, and the text between two tokens joins them.
named_in_enforcement() {
  awk '
    /^## Enforcement/ { inside = 1; first = NR }
    inside {
      text = text $0 "\n"
      if ($0 ~ /^[ \t]*([-*+]|[0-9]+\.)([ \t]|$)/ || $0 ~ /^[ \t]*$/ || $0 ~ /^#/) items++
      item[NR] = items
    }
    END {
      line = first; n = 0; under = ""; under_item = -1
      while (match(text, /`[^`\n]*`/)) {
        gap = substr(text, 1, RSTART - 1)
        word = substr(text, RSTART + 1, RLENGTH - 2)
        n++; tok[n] = word; before[n] = gap
        breaks = gap; line += gsub(/\n/, "", breaks); at[n] = line
        test[n] = word ~ /^[a-z][a-z0-9]*_[a-z0-9]+_[a-z0-9]+_[a-z0-9]+(_[a-z0-9]+)*$/
        text = substr(text, RSTART + RLENGTH)
        is_path = word ~ /^[^ \t]*[^ \t\/]\.[A-Za-z0-9]+$/ || word ~ /^[^ \t]+\/$/
        if (test[n] && item[line] == under_item) listed[n] = under
        # A path or a run of paths joined by "," and "and", then a colon: the names after it in
        # the same item stand in one of them. A path linked to its file is read by its link.
        if (is_path) {
          linked = word
          if (match(text, /^\]\([^)]*\)/)) {
            linked = substr(text, 3, RLENGTH - 3); sub(/#.*/, "", linked)
            while (sub(/^\.\.?\//, "", linked)) {}
          }
          run = (prev_path && run_item == item[line] \
                 && gap ~ /^(\]\([^)]*\))?(,|,?[ \t\n]+and)[ \t\n]+\[?$/) ? run "|" linked : linked
          run_item = item[line]
          # Another path without a colon leaves the names after it to no path.
          if (match(text, /^(\]\([^)]*\))?:/)) { under = run; under_item = item[line] }
          else if (!(gap ~ /^(\]\([^)]*\))?(,|,?[ \t\n]+and)[ \t\n]+\[?$/ && prev_path)) under_item = -1
        }
        prev_path = is_path
        if (n > 1 && test[n - 1] && is_path && gap ~ /^[ \t\n]+(in[ \t\n]+\[?|\()$/) {
          for (k = n - 1; k >= 1 && test[k]; k--) {
            path[k] = linked
            if (k == 1 || before[k] !~ /^(,|,?[ \t\n]+and)[ \t\n]+$/) break
          }
        }
      }
      for (k = 1; k <= n; k++) {
        if (test[k]) printf "%d\t%s\t%s\n", at[k], tok[k], (path[k] != "" ? path[k] : listed[k])
      }
    }
  ' "$1"
}

# The names the accepted ADRs give, '<name><TAB><ADR file>:<line><TAB><path or nothing>' each.
accepted=0
named_tests=()
while IFS= read -r f; do
  [[ "$(adr_field_line "$f" Status)" == *🟢* ]] || continue
  accepted=$((accepted + 1))
  while IFS=$'\t' read -r lineno test path; do
    named_tests+=("$test"$'\t'"$ADR_DIR/${f##*/}:$lineno"$'\t'"$path")
  done < <(named_in_enforcement "$f")
done < <([[ -d "$ROOT/$ADR_DIR" ]] && adr_files "$ROOT/$ADR_DIR")

if ((${#named_tests[@]})); then
  declare -A defined_in=()   # name -> each file that defines it, one per line
  while IFS= read -r hit; do
    defined_in[${hit#*:}]+="${hit%%:*}"$'\n'
  done < <(git -C "$ROOT" ls-files --cached --others --exclude-standard -z \
    | (cd "$ROOT" && grep -zv '\.md$' | xargs -0 -r grep -IHoE \
         '^[[:space:]]*(pub(\([a-z]+\))?[[:space:]]+)?(((async|const|unsafe)[[:space:]]+)*fn[[:space:]]+)?[a-z][a-z0-9_]*[[:space:]]*[(:<]' \
         2>/dev/null) \
    | sed -E 's/:[[:space:]]*(pub(\([a-z]+\))?[[:space:]]+)?(((async|const|unsafe)[[:space:]]+)*fn[[:space:]]+)?/:/; s/[[:space:]]*[(:<]$//' \
    | sort -u)
  for entry in "${named_tests[@]}"; do
    IFS=$'\t' read -r test where path <<< "$entry"
    if [[ ! -v defined_in["$test"] ]]; then
      add_error "$where: its Enforcement names '$test', which no file defines — name the test there is [traceability/named-tests:undefined]"
      continue
    fi
    [[ -n "$path" ]] || continue
    found=0 elsewhere=""
    IFS='|' read -r -a paths <<< "$path"
    while IFS= read -r file; do
      for one in "${paths[@]}"; do
        if [[ "$one" == */ ]]; then
          [[ "$file" == "$one"* || "$file" == */"$one"* ]] && found=1
        else
          [[ "$file" == "$one" || "$file" == */"$one" ]] && found=1
        fi
      done
      ((found)) && break
      elsewhere+="${elsewhere:+, }$file"
    done <<< "${defined_in["$test"]%$'\n'}"
    ((found)) \
      || add_error "$where: its Enforcement names '$test' in '$path', which does not define it; $elsewhere does — name the file there is [traceability/named-tests:elsewhere]"
  done
fi

if ((${#errors[@]})); then
  echo "Named tests check FAILED:" >&2
  printf '  - %s\n' "${errors[@]}" >&2
  exit 1
fi

echo "Named tests check passed ($accepted accepted ADRs, ${#named_tests[@]} names of tests read, each defined)."
exit 0
