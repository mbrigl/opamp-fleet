#!/usr/bin/env bash
#
# No ADR links a backlog entry: this project's own check, the rule it had added to the template's
# scripts/check-docs.sh until release v0.15.0 took the template's checks into nuc. A check of this
# repository is a [[check]] table of nuc.toml, here a bash script with its self-test
# (NUC-checks-run-by-nuc §2).
#
#   docs/adr-backlog-links
#      A relative Markdown link from an ADR in force into docs/backlog/, or to the directory
#      itself, fails. A backlog entry is deleted once it is acted on, and the link then breaks on
#      a record that may change only on the human's instruction, as the link of
#      SEC-post-quantum-hybrid did (fa497a382). An ADR cites an entry by a permalink, at the
#      commit that holds it, or names its path in a code span.
#
# What the check reads:
#   - Every ADR file in docs/adr/ whose status is neither ⚪ superseded nor 🔴 rejected: a
#     proposed ADR and an accepted one alike. A superseded or rejected ADR is frozen with the
#     past it was written against, and no other document is read.
#   - Every '[text](target)' expression outside fenced code and outside code spans: a link in
#     either is an illustration. Fenced code is read as scripts/lib/adr.sh reads it, a fence in a
#     blockquote after the quote's marks.
#   - The target without its title, angle brackets, query, and anchor. A target with a scheme
#     ('<scheme>://'), a 'mailto:' one, and an anchor alone pass. The rest is resolved by its
#     path alone, from docs/adr/, a leading '/' from the repository's root as GitHub resolves it:
#     a link to an entry that no longer exists, or into a docs/backlog/ that is gone, still
#     fails, since it is the link that breaks.
#
# Pure bash + coreutils/find/awk. Usage:
#     scripts/check-adr-backlog-links.sh [--root <dir>]
# The root defaults to this repository; scripts/test-check-adr-backlog-links.sh passes fixtures.
# Exit code 0 when the check passes, 1 otherwise, and 2 on an argument it does not read or a
# root that is no directory.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=../.agents/lib/bash.sh
source "$(dirname "${BASH_SOURCE[0]}")/../.agents/lib/bash.sh"
# shellcheck source-path=SCRIPTDIR source=lib/check.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/check.sh"
# shellcheck source-path=SCRIPTDIR source=lib/adr.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/adr.sh"
# shellcheck source-path=SCRIPTDIR source=../.agents/lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/../.agents/lib/root.sh"
usage="scripts/check-adr-backlog-links.sh [--root <dir>]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 0 "${ARGS[@]}"
ADR_DIR="docs/adr"

# links <file> — every '[text](target)' expression of the Markdown file outside fenced code and
# code spans, as '<line>:<expression>', one a line.
links() {
  # shellcheck disable=SC2016 # the dollar signs are awk's
  awk "$ADR_FENCE_AWK"'
    {
      text = $0; marked = sub(/^[[:space:]]*>[[:space:]>]*/, "", text)
      if (quoted && !marked) fence_c = ""
      if (fence_c == "") quoted = marked
      else if (!quoted) text = $0
      if (fenced(text)) next
      rest = $0
      gsub(/`[^`]*`/, "", rest)
      while (match(rest, /\[[^]]*\]\([^)]+\)/)) {
        print FNR ":" substr(rest, RSTART, RLENGTH)
        rest = substr(rest, RSTART + RLENGTH)
      }
    }
  ' "$1"
}

# target_of <expression> — sets TARGET to the path the link names: trimmed, without its title,
# its angle brackets, its query, and its anchor.
LINK_EXPR_RE='^\[[^]]*\]\(([^)]+)\)$'
LINK_TITLE_RE="^([^[:space:]]+)[[:space:]]+(\"[^\"]*\"|'[^']*')\$"
TARGET=""
target_of() {
  local t="$1"
  [[ "$t" =~ $LINK_EXPR_RE ]] && t="${BASH_REMATCH[1]}"
  t="${t#"${t%%[![:space:]]*}"}"
  t="${t%"${t##*[![:space:]]}"}"
  [[ "$t" =~ $LINK_TITLE_RE ]] && t="${BASH_REMATCH[1]}"
  [[ "$t" == '<'*'>' ]] && t="${t:1:${#t}-2}"
  t="${t%%#*}"
  TARGET="${t%%\?*}"
}

# resolve <target> — sets RESOLVED to the path the target leads to, from the repository's root,
# by its words alone, or to nothing for one that leaves the repository.
RESOLVED=""
resolve() {
  local -a parts=() words
  local word
  [[ "$1" == /* ]] || parts=(docs adr)
  IFS=/ read -r -a words <<< "$1"
  for word in "${words[@]}"; do
    case "$word" in
      '' | .) ;;
      ..)
        ((${#parts[@]})) || { RESOLVED=""; return; }
        unset 'parts[${#parts[@]}-1]' ;;
      *) parts+=("$word") ;;
    esac
  done
  local IFS=/
  RESOLVED="${parts[*]}"
}

adrs=0
while IFS= read -r f; do
  status="$(adr_field_line "$f" Status)"
  [[ "$status" == *⚪* || "$status" == *🔴* ]] && continue
  adrs=$((adrs + 1))
  rel="$ADR_DIR/${f##*/}"
  while IFS= read -r hit; do
    linkexpr="${hit#*:}"
    target_of "$linkexpr"
    case "$TARGET" in '' | *://* | mailto:*) continue ;; esac
    resolve "$TARGET"
    [[ "$RESOLVED" == docs/backlog || "$RESOLVED" == docs/backlog/* ]] \
      && add_error "$rel:${hit%%:*}: link '$linkexpr' leads into docs/backlog/, whose entries are deleted once acted on — cite the entry by a permalink at a commit, or name its path in a code span [docs/adr-backlog-links:relative]"
  done < <(links "$f")
done < <([[ -d "$ROOT/$ADR_DIR" ]] && adr_files "$ROOT/$ADR_DIR")

if ((${#errors[@]})); then
  echo "ADR backlog links check FAILED:" >&2
  printf '  - %s\n' "${errors[@]}" >&2
  exit 1
fi

echo "ADR backlog links check passed ($adrs ADRs in force, none links into docs/backlog/)."
exit 0
