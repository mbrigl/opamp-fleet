#!/usr/bin/env bash
#
# A test an accepted record names carries that record's marker: this project's own check, beside
# scripts/check-named-tests.sh (NUC-decisions-cite-tests).
#
# That check reads each name an accepted ADR's '## Enforcement' section gives in backticks, lower
# case words joined by at least three underscores, and fails where no file defines it. It does not
# ask whether the test carries the record's 'Verifies:' marker: seven tests that
# DEV-communication-libraries-count-senders named did not, and only a review found them (5b559150b).
# Until that check takes the rule up, this script decides it:
#
#   traceability/named-test-markers
#      Every Rust function defined under a name an accepted ADR's Enforcement gives, which is a
#      test, carries a 'Verifies:' marker that cites that ADR. The names are read as
#      check-named-tests.sh reads them. A name defined more than once is held at each definition
#      that is a test. A function that is no test is not held; check-named-tests.sh decides that a
#      named test is defined at all. Proposed, superseded and rejected ADRs are not read.
#
# What the check reads, line by line, in each .rs file git does not ignore:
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
# Pure bash + coreutils/grep/sed/awk, plus git to enumerate the repository's files, as
# scripts/check-named-tests.sh needs (the floor of NUC-checks-run-by-nuc §6).
#
# Usage:
#     scripts/check-named-test-markers.sh [--root <dir>]
# The root defaults to this repository; scripts/test-check-named-test-markers.sh passes fixture
# repositories. Exit code 0 when the check passes, 1 otherwise, and 2 on an argument it does not
# read or a root that is no directory.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=../.agents/lib/bash.sh
source "$(dirname "${BASH_SOURCE[0]}")/../.agents/lib/bash.sh"
# shellcheck source-path=SCRIPTDIR source=lib/adr.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/adr.sh"
# shellcheck source-path=SCRIPTDIR source=../.agents/lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/../.agents/lib/root.sh"
usage="scripts/check-named-test-markers.sh [--root <dir>]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 0 "${ARGS[@]}"
ADR_DIR="docs/adr"

# The names each accepted ADR's Enforcement gives, one '<name> <ADR id> <ADR file>' a line.
named="$(
  while IFS= read -r f; do
    [[ "$(adr_field_line "$f" Status)" == *🟢* ]] || continue
    id="$(adr_id "$f")"
    sed -n '/^## Enforcement/,$p' "$f" \
      | grep -oE "\`[a-z][a-z0-9]*(_[a-z0-9]+){3,}\`" | tr -d '`' | LC_ALL=C sort -u \
      | while IFS= read -r name; do printf '%s %s %s\n' "$name" "$id" "$ADR_DIR/${f##*/}"; done
  done < <(adr_files "$ROOT/$ADR_DIR")
)"

if [[ -z "$named" ]]; then
  echo "Named test markers check passed (no accepted ADR names a test)."
  exit 0
fi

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

mapfile -d '' -t files < <(git -C "$ROOT" ls-files --cached --others --exclude-standard -z -- '*.rs')
result=""
if ((${#files[@]})); then
  result="$(cd "$ROOT" && awk -v q="'" "$program" <(printf '%s\n' "$named") "${files[@]}")"
fi

mapfile -t findings < <(grep '^finding ' <<< "$result" | sed 's/^finding //')
held="$(grep -c '^held$' <<< "$result")"

if ((${#findings[@]})); then
  echo "Named test markers check FAILED (${#findings[@]} of $held named tests):" >&2
  printf '  - %s\n' "${findings[@]}" >&2
  exit 1
fi
echo "Named test markers check passed ($held named tests carry their record's marker)."
exit 0
