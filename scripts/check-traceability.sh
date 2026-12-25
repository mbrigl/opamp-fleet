#!/usr/bin/env bash
#
# Traceability check for this repository (NUC-decisions-cite-tests): every accepted decision and
# every success criterion is verified by a test that cites it.
#
# What is checked:
#   1. Identifiers: every list item under '## Goals / Success Criteria' and '## Quality Goals' in
#      docs/SPECIFICATION.md starts with a bold identifier — **G-n** under Goals, **Q-n** under
#      Quality Goals — and no identifier appears twice.
#   2. Coverage: every 🟢 accepted ADR is cited by at least one marker. An ADR whose
#      '## Enforcement' section carries a paragraph starting '**Not mechanically decidable:**'
#      followed by a reason is exempt.
#   3. Citations: every marker names an identifier that exists, and no ADR that is ⚪ superseded
#      or 🔴 rejected. A marker stands on one line: one that ends in a comma or 'and', with a
#      line of identifiers only after it, with or without a comment mark, fails as split, since
#      that line cites nothing.
#   4. Sensor self-tests: every scripts/sensor-<name>.sh or scripts/host/<host>/sensor-<name>.sh has
#      its self-test test-sensor-<name>.sh in the same directory, and that self-test carries a
#      marker citing the ADR that decides the checks (NUC-checks-are-bash §4), whichever else it
#      cites.
#   5. Named tests: every name an accepted ADR's '## Enforcement' section gives in backticks that
#      reads as a test's, lower case words joined by at least three underscores, is defined at the
#      start of a line of a file that is not Markdown, as a function ('fn <name>') or a field
#      ('<name>:'); a comment defines nothing. A shorter name is not read. Where the text names
#      the test's file as "`<name>` in `<path>`", or a run of names joined by ',' and 'and'
#      before ' in `<path>`' or ' (`<path>`)', line breaks allowed, the name is defined in that
#      file: a tracked file whose path is the path or ends in '/<path>'. So is a name a list item
#      gives after a path, or a run of paths joined by ',' and 'and', that a colon follows, up to
#      another path of the item: it is defined in one of them. A path is a backticked word with
#      an extension, or one ending in '/' for what lies below it, read by its link where it is
#      one; a file named elsewhere in the sentence or the item is not read. Each finding names the
#      ADR's file and the line that names the test.
#
# A criterion that no marker cites is pending work: the check lists it in its closing line and
# does not fail — nothing in the specification marks the state, so meeting a goal touches the
# tests, not the constitution.
#
# A marker is the word 'Verifies', a colon, and one or more identifiers separated by spaces,
# commas, or 'and': an ADR's, such as NUC-base-is-fixed, G-1, or Q-2. A
# word of another form fails. Markers count in any file git does not ignore that is not Markdown,
# which is excluded so that the specification and the ADRs can describe markers without being
# counted as one.
# Whether the citing test asserts anything is review, not this check.
#
# 🟡 proposed ADRs are out of scope: their tests land while they are proposed, and the acceptance
# lands with them (NUC-decisions-cite-tests §3).
#
# Pure bash + coreutils/grep/sed, plus git to enumerate the repository's files. The file list
# comes from git — tracked plus new, not-yet-added files, minus everything .gitignore excludes.
#
# Usage:
#     scripts/check-traceability.sh [--root <dir>]
# Exit code 0 when the check passes, 1 otherwise, and 2 on an argument it does not read
# or a root that is no directory.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/bash.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/bash.sh"

# shellcheck source-path=SCRIPTDIR source=lib/adr.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/adr.sh"
# shellcheck source-path=SCRIPTDIR source=lib/check.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/check.sh"

# shellcheck source-path=SCRIPTDIR source=lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/root.sh"
# shellcheck source-path=SCRIPTDIR source=lib/host.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/host.sh"
usage="scripts/check-traceability.sh [--root <dir>]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 0 "${ARGS[@]}"
SPEC="docs/SPECIFICATION.md"
ADR_DIR="docs/adr"
ID_RE="$ADR_ID_RE"
# The ADR that decides the checks, which each self-test of a sensor cites: a NUC- identifier no
# normalization moves (NUC-decisions-are-proposed-then-accepted §8).
CHECKS_ADR="NUC-checks-are-bash"
# The identifiers of a marker, separated by spaces, commas, or 'and'.
IDS_RE="($ID_RE)(([[:space:],]+|[[:space:]]+and[[:space:]]+)($ID_RE))*"
# What may close a comment after a marker or its continuation: C, HTML, OCaml, Haskell, Lua, Python.
TRAIL_RE='[[:space:]]*(\*/|-->|\*\)|-\}|\]\]|"""|'"'''"')?[[:space:]]*$'
# The rest of a line after the colon of its last marker, ending in a comma or 'and' (item 3).
SPLIT_RE="^[[:space:]]*$IDS_RE([[:space:]]*,|[[:space:]]+and)$TRAIL_RE"
# A line of identifiers only, behind a comment mark or none: what continues a split marker.
LEAD_RE='(#+|//+!?|--+(\[\[)?|;+|/?\*+|%+|!+|'"'"'+|\(\*|<!--|\{-)'
CONTINUED_RE="^[[:space:]]*(${LEAD_RE}[[:space:]]*)?${IDS_RE}[[:space:],]*$TRAIL_RE"


# ---------------------------------------------------------------------------------------------
# 1. Criteria: identifiers read off the specification.

criteria=()   # every G-n / Q-n identifier, in order of appearance
section=""    # 'G' or 'Q' while inside one of the two sections, empty otherwise

if [[ ! -f "$ROOT/$SPEC" ]]; then
  add_error "$SPEC: not found — the criteria cannot be read [traceability/criteria:absent]"
else
  while IFS= read -r line || [[ -n "$line" ]]; do
    if [[ "$line" =~ ^##[[:space:]] ]]; then
      case "$line" in
        "## Goals / Success Criteria"*) section="G" ;;
        "## Quality Goals"*) section="Q" ;;
        *) section="" ;;
      esac
      continue
    fi
    [[ -n "$section" ]] || continue
    [[ "$line" =~ ^[[:space:]]*([-*+]|[0-9]+\.)[[:space:]]+(.*)$ ]] || continue

    body="${BASH_REMATCH[2]}"
    if [[ "$body" =~ ^\*\*([GQ])-([0-9]+)\*\* ]]; then
      kind="${BASH_REMATCH[1]}"
      id="$kind-${BASH_REMATCH[2]}"
      [[ "$kind" == "$section" ]] \
        || add_error "$SPEC: '$id' is listed under the wrong section — G-n belongs under Goals / Success Criteria, Q-n under Quality Goals [traceability/criteria:section]"
      _contains "$id" "${criteria[@]}" \
        && add_error "$SPEC: identifier '$id' appears twice — identifiers are never reused [traceability/criteria:twice]"
      criteria+=("$id")
    else
      add_error "$SPEC: list item without a bold ${section}-n identifier: '${body:0:60}' [traceability/criteria:unnamed]"
    fi
  done < "$ROOT/$SPEC"
fi

# named_in_enforcement <ADR file> — each name its '## Enforcement' section gives that reads as a
# test's, as '<line><TAB><name><TAB><path or nothing>', the path the file it names for the test
# (see 5. in the header). The section is read as one text, so a name and its path may stand on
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

# ---------------------------------------------------------------------------------------------
# 2. ADRs: which exist, which are accepted, which are inactive, which declare an exemption.

known_adrs=()
accepted=()
inactive=()
exempt=()
named_tests=()   # "<test> <ADR file>" for each test name an accepted ADR's Enforcement gives

while IFS= read -r f; do
  name="$(basename "$f")"
  id="$(adr_id "$f")"
  known_adrs+=("$id")
  status_line="$(adr_field_line "$f" Status)"
  case "$status_line" in
    *🟢*)
      accepted+=("$id")
      enforcement="$(adr_section Enforcement < "$f")"
      while IFS=$'\t' read -r lineno test path; do
        named_tests+=("$test"$'\t'"$ADR_DIR/$name:$lineno"$'\t'"$path")
      done < <(named_in_enforcement "$f")
      if grep -qE '^\*\*Not mechanically decidable:\*\*' <<< "$enforcement"; then
        if grep -qE '^\*\*Not mechanically decidable:\*\*[[:space:]]*[^[:space:]]' <<< "$enforcement"; then
          exempt+=("$id")
        else
          add_error "$ADR_DIR/$name: 'Not mechanically decidable' declared without a reason — the paragraph has to say why no test can decide it [traceability/coverage:unreasoned]"
        fi
      fi
      ;;
    *🔴* | *⚪*) inactive+=("$id") ;;
  esac
done < <(adr_files "$ROOT/$ADR_DIR")

# ---------------------------------------------------------------------------------------------
# 3. Markers: every citation in every non-Markdown text file.

cited=()   # identifiers cited, one entry per citation
declare -A cited_in=()   # file -> the identifiers its markers cite, each followed by a space

while IFS= read -r -d '' rel; do
  f="$ROOT/$rel"
  [[ -f "$f" ]] || continue
  case "$rel" in *.md) continue ;; esac
  grep -IqF 'Verifies:' "$f" || continue

  while IFS= read -r hit; do
    lineno="${hit%%:*}"
    if [[ "${hit##*Verifies:}" =~ $SPLIT_RE ]]; then
      next="$(sed -n "$((lineno + 1))p" "$f")"
      next="${next%$'\r'}"
      if [[ "$next" =~ $CONTINUED_RE ]]; then
        add_error "$rel:$lineno: a marker split over two lines, whose next line's identifiers it does not cite — write the marker on one line (NUC-decisions-cite-tests §2) [traceability/citations:split]"
      fi
    fi
    mapfile -t ids < <(grep -oE "Verifies:[[:space:]]*$IDS_RE" <<< "${hit#*:}" \
                       | sed -E 's/^Verifies:[[:space:]]*//' | grep -oE "$ID_RE")
    for id in "${ids[@]}"; do
      cited+=("$id")
      cited_in[$rel]+="$id "
      if [[ "$id" =~ ^[GQ]-[0-9]+$ ]]; then
        _contains "$id" "${criteria[@]}" \
          || add_error "$rel:$lineno: cites '$id', which is not a criterion of $SPEC [traceability/citations:criterion]"
      elif [[ ! "$id" =~ ^$ADR_NEW_RE$ ]]; then
        add_error "$rel:$lineno: cites '$id', which is no identifier: <CAT>-<slug> of two to five words, G-n, or Q-n [traceability/citations:malformed]"
      elif ! _contains "$id" "${known_adrs[@]}"; then
        add_error "$rel:$lineno: cites '$id', which does not exist in $ADR_DIR/ [traceability/citations:missing]"
      elif _contains "$id" "${inactive[@]}"; then
        add_error "$rel:$lineno: cites '$id', which is superseded or rejected — a test cannot verify a decision no longer in force [traceability/citations:inactive]"
      fi
    done
  done < <(grep -nE "Verifies:[[:space:]]*($ID_RE)" "$f")
done < <(git -C "$ROOT" ls-files --cached --others --exclude-standard -z)

# ---------------------------------------------------------------------------------------------
# 4. Sensor self-tests: each sensor has one, and it cites the ADR that decides the checks.

while IFS= read -r -d '' rel; do
  name="${rel##*/}"
  held_script "$rel" || continue
  [[ "$name" == sensor-*.sh && -f "$ROOT/$rel" ]] || continue
  if [[ ! -f "$ROOT/$ADR_DIR/$CHECKS_ADR.md" ]]; then
    add_error "$CHECKS_ADR, which the self-test of each sensor cites, is not in $ADR_DIR/ [traceability/sensor-tests:adr]"; break
  fi
  self_test="${rel%/*}/test-$name"
  if [[ ! -f "$ROOT/$self_test" ]]; then
    add_error "$rel has no self-test $self_test — each sensor has one that cites $CHECKS_ADR [traceability/sensor-tests:absent]"
  elif [[ " ${cited_in[$self_test]:-}" != *" $CHECKS_ADR "* ]]; then
    add_error "$self_test does not cite $CHECKS_ADR — the self-test of a sensor cites the ADR that decides the checks [traceability/sensor-tests:uncited]"
  fi
done < <(git -C "$ROOT" ls-files --cached --others --exclude-standard -z -- scripts)

# ---------------------------------------------------------------------------------------------
# 5. Named tests: each defined in a file that is not Markdown.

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

# ---------------------------------------------------------------------------------------------
# 6. Coverage: every accepted ADR is cited; criteria without a citation are listed.

for id in "${accepted[@]}"; do
  _contains "$id" "${exempt[@]}" && continue
  _contains "$id" "${cited[@]}" \
    || add_error "$id is accepted but no test cites it — add a 'Verifies' marker or declare it not mechanically decidable in its Enforcement section [traceability/coverage:uncited]"
done

uncovered=()
for id in "${criteria[@]}"; do
  _contains "$id" "${cited[@]}" || uncovered+=("$id")
done

# ---------------------------------------------------------------------------------------------

if ((${#errors[@]})); then
  echo "Traceability check FAILED:" >&2
  printf '  - %s\n' "${errors[@]}" >&2
  exit 1
fi

summary="${#accepted[@]} accepted ADRs, ${#criteria[@]} criteria, ${#cited[@]} citations"
if ((${#uncovered[@]})); then
  summary+="; ${#uncovered[@]} criteria without a test: ${uncovered[*]}"
fi
echo "Traceability check passed ($summary)."
exit 0
