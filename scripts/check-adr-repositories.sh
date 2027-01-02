#!/usr/bin/env bash
#
# No ADR in force binds crates of more than one repository unless the list names it: the check of
# DEV-records-split-by-repository §3 and §8. A check of this repository is a [[check]] table of
# nuc.toml, here a bash script with its self-test (NUC-checks-run-by-nuc §2).
#
#   docs/adr-repositories:unlisted
#      An ADR in force whose Applies to names crates of more than one of the five repositories of
#      DEV-libraries-packaged-before-published §2 fails, unless scripts/adr-repositories.txt names
#      it. A NUC- ADR, DEV-libraries-packaged-before-published, and
#      DEV-records-split-by-repository are exempt (DEV-records-split-by-repository §4).
#   docs/adr-repositories:stale
#      A name on the list that is no ADR in force fails: an ADR leaves the list when the successor
#      of opamp-fleet supersedes it (DEV-records-split-by-repository §8).
#   docs/adr-repositories:unheld
#      A directory under crates/ that no repository holds fails, so that a new crate is placed
#      before the check reads it.
#
# What the check reads:
#   - Every ADR file in docs/adr/ whose status is neither ⚪ superseded nor 🔴 rejected: a
#     proposed ADR and an accepted one alike, as scripts/check-adr-backlog-links.sh reads them.
#   - Its Applies to field, the continuation lines included. It names a crate in three forms: a
#     path under crates/<name>/, a file in it included; the bare name with its hyphens; and the
#     bare name with underscores, its Rust name. A name counts only where crates/<name> is a
#     directory, so the deleted crates/fleet-core/ and a bare crates/ name no crate. A name stands
#     as a word: no letter, digit, hyphen, or underscore beside it, so fleet-server is not read in
#     fleet-server-ha.
#   - The list, scripts/adr-repositories.txt: one identifier a line; '#' starts a comment. A list
#     that is missing reads as empty.
#
# Which repository holds a crate is the table REPO below, from
# DEV-libraries-packaged-before-published §2. Until their steps, today's crates/fleet-agent stands
# for opamp-fleet-client, and today's crates/fleet-server and crates/fleet-server-ha for
# opamp-fleet-server-ha. So fleet-server is read as today's crate, not as the reference Server
# that §2 places in opamp-fleet.
#
# Pure bash + coreutils/awk. Usage:
#     scripts/check-adr-repositories.sh [--root <dir>]
# The root defaults to this repository; scripts/test-check-adr-repositories.sh passes fixtures.
# Exit code 0 when the check passes, 1 otherwise, and 2 on an argument it does not read or a
# root that is no directory.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/bash.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/bash.sh"
# shellcheck source-path=SCRIPTDIR source=lib/check.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/check.sh"
# shellcheck source-path=SCRIPTDIR source=lib/adr.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/adr.sh"
# shellcheck source-path=SCRIPTDIR source=lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/root.sh"
usage="scripts/check-adr-repositories.sh [--root <dir>]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 0 "${ARGS[@]}"
ADR_DIR="docs/adr"
LIST="scripts/adr-repositories.txt"

# The repository of each crate, today's names and those §2 gives the crates still to come.
declare -A REPO=(
  [hivevm-transport]=hivevm-commons [hivevm-tls]=hivevm-commons [hivevm-pki]=hivevm-commons
  [hivevm-nofollow]=hivevm-commons [hivevm-archive]=hivevm-commons
  [hivevm-release]=hivevm-commons
  [hivevm-opamp]=hivevm-opamp [hivevm-opamp-connect]=hivevm-opamp
  [fleet-protocol]=opamp-fleet [fleet-tools]=opamp-fleet [fleet-conformance]=opamp-fleet
  [fleet-agent]=opamp-fleet-client [fleet-client-core]=opamp-fleet-client
  [fleet-client-plugin-api]=opamp-fleet-client [fleet-client-builder]=opamp-fleet-client
  [fleet-client]=opamp-fleet-client
  [fleet-server]=opamp-fleet-server-ha [fleet-server-ha-core]=opamp-fleet-server-ha
  [fleet-server-ha]=opamp-fleet-server-ha
)
# The ADRs of the split itself, which stay one record (DEV-records-split-by-repository §4).
EXEMPT=(DEV-libraries-packaged-before-published DEV-records-split-by-repository)

# The crates of the tree: each directory under crates/.
crates=()
if [[ -d "$ROOT/crates" ]]; then
  for d in "$ROOT"/crates/*/; do
    [[ -d "$d" ]] || continue
    name="${d%/}"; name="${name##*/}"
    crates+=("$name")
    [[ -n "${REPO[$name]:-}" ]] \
      || add_error "crates/$name: no repository of DEV-libraries-packaged-before-published §2 holds this crate — place it in the table REPO of scripts/check-adr-repositories.sh [docs/adr-repositories:unheld]"
  done
fi

# The list.
listed=()
if [[ -f "$ROOT/$LIST" ]]; then
  while IFS= read -r line; do
    line="${line%%#*}"
    line="${line//[[:space:]]/}"
    [[ -n "$line" ]] && listed+=("$line")
  done < "$ROOT/$LIST"
fi

# named_repos <text> — sets REPOS to the repositories of the crates the text names, each once.
WORD="[^$ADR_WORD_CHARS]"
REPOS=()
named_repos() {
  local text=" $1 " name repo
  REPOS=()
  for name in "${crates[@]}"; do
    repo="${REPO[$name]:-}"
    [[ -n "$repo" ]] || continue
    if [[ "$text" =~ $WORD${name}$WORD || "$text" =~ $WORD${name//-/_}$WORD ]]; then
      _contains "$repo" "${REPOS[@]}" || REPOS+=("$repo")
    fi
  done
}

in_force=()
adrs=0
while IFS= read -r f; do
  status="$(adr_field_line "$f" Status)"
  [[ "$status" == *⚪* || "$status" == *🔴* ]] && continue
  adrs=$((adrs + 1))
  id="${f##*/}"; id="${id%.md}"
  in_force+=("$id")
  [[ "$id" == NUC-* ]] && continue
  _contains "$id" "${EXEMPT[@]}" && continue
  _contains "$id" "${listed[@]}" && continue
  named_repos "$(adr_field_block "$f" "Applies to" | tr '\n' ' ')"
  ((${#REPOS[@]} > 1)) \
    && add_error "$ADR_DIR/$id.md: its Applies to names crates of ${#REPOS[@]} repositories (${REPOS[*]}), and $LIST does not name it — restate it in the five successors of DEV-records-split-by-repository §3, or name it on the list [docs/adr-repositories:unlisted]"
done < <([[ -d "$ROOT/$ADR_DIR" ]] && adr_files "$ROOT/$ADR_DIR")

for id in "${listed[@]}"; do
  _contains "$id" "${in_force[@]}" \
    || add_error "$LIST: $id is no ADR in force — an ADR leaves the list once the successor of opamp-fleet supersedes it [docs/adr-repositories:stale]"
done

if ((${#errors[@]})); then
  echo "ADR repositories check FAILED:" >&2
  printf '  - %s\n' "${errors[@]}" >&2
  exit 1
fi

echo "ADR repositories check passed ($adrs ADRs in force, ${#listed[@]} still to be restated)."
exit 0
