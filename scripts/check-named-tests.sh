#!/usr/bin/env bash
#
# A test an accepted record names exists and carries the record's marker: this project's own
# check, the fifth part of the template's scripts/check-traceability.sh until release v0.15.0
# took the template's checks into nuc, whose port does not carry it (NUC-decisions-cite-tests). A
# check of this repository is a [[check]] table of nuc.toml, here a bash script with its
# self-test (NUC-checks-run-by-nuc §2). Two rules:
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
#   traceability/named-test-markers
#      Every Rust function defined under such a name, which is a test, carries a 'Verifies:'
#      marker that cites that ADR: seven tests that DEV-communication-libraries-count-senders
#      named did not, and only a review found them (5b559150b). A name defined more than once is
#      held at each definition that is a test. A function that is no test is not held. The
#      reason word is 'unmarked'.
#
# What the second rule reads, line by line, in each .rs file git does not ignore:
#   - The block of a function is the run of lines directly above its 'fn <name>' line that are
#     comments ('//', '///') or attributes ('#[...]', a multi-line one whole). A blank line or any
#     other line ends it. A marker counts only in this block: the place a test's markers stand.
#   - A marker is the word 'Verifies', a colon, and identifiers separated by spaces or commas, as
#     the template's check reads it.
#   - A function is a test when an attribute of its block is '#[test]' or a path ending in '::test',
#     such as '#[tokio::test]', with or without arguments. It is a test too when the file passes
#     its name to a macro the same file defines with 'macro_rules!' whose body holds such an
#     attribute: the macro turns it into tests, as 'both!' does in a Client test.
#
# Proposed, superseded, and rejected ADRs are not read: a proposed one may name a test still to
# come.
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

# shellcheck source-path=SCRIPTDIR source=lib/bash.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/bash.sh"
# shellcheck source-path=SCRIPTDIR source=lib/adr.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/adr.sh"
# shellcheck source-path=SCRIPTDIR source=lib/check.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/check.sh"
# shellcheck source-path=SCRIPTDIR source=lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/root.sh"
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
# Beside them, for the second rule, '<name> <ADR id> <ADR file>' once each.
accepted=0
named_tests=()
marked=()
while IFS= read -r f; do
  [[ "$(adr_field_line "$f" Status)" == *🟢* ]] || continue
  accepted=$((accepted + 1))
  id="$(adr_id "$f")"
  while IFS=$'\t' read -r lineno test path; do
    named_tests+=("$test"$'\t'"$ADR_DIR/${f##*/}:$lineno"$'\t'"$path")
    marked+=("$test $id $ADR_DIR/${f##*/}")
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

# --- traceability/named-test-markers ------------------------------------------------------

# The awk program reads the names first, then each Rust file. Per file it keeps each definition
# of a named function with its block, and the names the file passes to a macro that makes tests;
# at the file's end it prints one finding per named test without the record's marker, and one
# 'held' line per named test it held, which the count below reads.
# shellcheck disable=SC2016 # the program is awk's
program='
function trim(s) { gsub(/^[ \t]+|[ \t\r]+$/, "", s); return s }
function count(s, c,   n) { n = gsub(c, "", s); return n }
function is_test_attr(t) { return t ~ /^#\[([A-Za-z_][A-Za-z0-9_]*::)*test[ \t]*(\(|\])/ }
# The identifiers the markers of a block cite, each between spaces.
function cited(block,   n, i, j, l, rest, k, m, tok, ids) {
  ids = " "
  n = split(block, l, "\n")
  for (i = 1; i <= n; i++) {
    rest = l[i]
    while ((k = index(rest, "Verifies:")) > 0) {
      rest = substr(rest, k + 9)
      m = split(rest, tok, /[ \t,]+/)
      for (j = 1; j <= m; j++) {
        if (tok[j] == "") continue
        if (tok[j] !~ /^[A-Z]+-[A-Za-z0-9_-]+[.;:]?$/) break
        sub(/[.;:]$/, "", tok[j]); ids = ids tok[j] " "
      }
    }
  }
  return ids
}
function flush(   i, name, ids, k, a, isdef) {
  for (i = 1; i <= ndefs; i++) {
    name = defname[i]
    if (!defattrtest[i] && !(name in passed)) continue
    ids = cited(defblock[i])
    split(want[name], a, " ")
    for (k in a) {
      if (a[k] == "") continue
      print "held"
      if (index(ids, " " a[k] " ") == 0)
        print "finding " adrfile[name, a[k]] ": its Enforcement names " q "" name "" q ", a test at " \
          deffile[i] ":" defline[i] " that carries no " q "Verifies: " a[k] "" q " marker — add it to the test [traceability/named-test-markers:unmarked]"
    }
  }
  ndefs = 0; delete passed; delete testmacro; block = ""; depth = 0; inmacro = ""; inv = ""
}
NR == FNR { want[$1] = want[$1] " " $2; adrfile[$1, $2] = $3; next }
FNR == 1 { flush() }
{
  raw = $0; t = trim(raw)
  # The body of a macro_rules! definition, up to its closing brace at the start of a line.
  if (inmacro != "") {
    if (is_test_attr(t)) testmacro[inmacro] = 1
    if (raw ~ /^}/) inmacro = ""
  } else if (match(t, /^macro_rules![ \t]*[A-Za-z_][A-Za-z0-9_]*/)) {
    inmacro = substr(t, RSTART, RLENGTH); sub(/^macro_rules![ \t]*/, "", inmacro)
  }
  # An invocation of a macro that makes tests, joined to its closing ");" or ")".
  if (inv != "" || (match(t, /^[A-Za-z_][A-Za-z0-9_]*![ \t]*\(/) && (substr(t, 1, index(t, "!") - 1) in testmacro))) {
    inv = inv " " t
    if (t ~ /\)[ \t]*;?$/) {
      s = inv; gsub(/#\[[^]]*\]/, " ", s); sub(/^[ \t]*[A-Za-z_][A-Za-z0-9_]*![ \t]*\(/, "", s)
      gsub(/[^A-Za-z0-9_]+/, " ", s); s = trim(s); n = split(s, w, " ")
      if (n) passed[w[n]] = 1
      inv = ""
    }
  }
  # The block above the next item.
  # The depth of an attribute counts its brackets outside string literals, so a bracket in a
  # message does not hold every later line in the attribute.
  u = t; gsub(/"([^"\\]|\\.)*"/, "\"\"", u)
  if (depth > 0) {
    block = block "\n" t; depth += count(u, "\\[") - count(u, "\\]"); next
  }
  if (t ~ /^\/\//) { block = block "\n" t; next }
  if (t ~ /^#\[/) {
    block = block "\n" t; depth = count(u, "\\[") - count(u, "\\]"); next
  }
  if (match(t, /^(pub(\([a-z]+\))?[ \t]+)?((async|const|unsafe)[ \t]+)*fn[ \t]+[a-z_][a-z0-9_]*/)) {
    name = substr(t, RSTART, RLENGTH); sub(/.*fn[ \t]+/, "", name)
    if (name in want) {
      ndefs++; defname[ndefs] = name; deffile[ndefs] = FILENAME; defline[ndefs] = FNR
      defblock[ndefs] = block; defattrtest[ndefs] = 0
      nb = split(block, bl, "\n")
      for (b = 1; b <= nb; b++) if (is_test_attr(bl[b])) defattrtest[ndefs] = 1
    }
  }
  block = ""
}
END { flush() }
'

held=0
if ((${#marked[@]})); then
  mapfile -d '' -t files < <(git -C "$ROOT" ls-files --cached --others --exclude-standard -z -- '*.rs')
  result=""
  if ((${#files[@]})); then
    result="$(cd "$ROOT" && awk -v q="'" "$program" <(printf '%s\n' "${marked[@]}" | LC_ALL=C sort -u) "${files[@]}")"
  fi
  while IFS= read -r finding; do
    add_error "$finding"
  done < <(grep '^finding ' <<< "$result" | sed 's/^finding //')
  held="$(grep -c '^held$' <<< "$result")"
fi

if ((${#errors[@]})); then
  echo "Named tests check FAILED:" >&2
  printf '  - %s\n' "${errors[@]}" >&2
  exit 1
fi

echo "Named tests check passed ($accepted accepted ADRs, ${#named_tests[@]} names of tests read, each defined; $held named tests carry their record's marker)."
exit 0
