# shellcheck shell=bash
# The scripts of a host's adapter that the check runner finds by convention
# (NUC-host-is-an-adapter §3). Sourced by scripts/check-all.sh, which runs them, by
# scripts/check-docs.sh, whose rule docs/check-lists counts them, by scripts/check-shell.sh and
# scripts/check-traceability.sh, which hold its scripts as the core's, and by a host's check, as the
# rule github/check-lists of the GitHub adapter counts them. None of the core names a host.

# host_on_instruction <file> — whether the header of a script, the comment lines it starts
# with, holds a line '# On instruction: <why>': a script that runs only on a human's instruction
# (NUC-checks-are-bash §7).
host_on_instruction() {
  local line
  while IFS= read -r line; do
    [[ "$line" == '#'* ]] || return 1
    [[ "$line" == '# On instruction:'* ]] && return 0
  done < "$1"
  return 1
}

# host_scripts <root> — the scripts of every subdirectory of scripts/host/ under the root that
# the check runner runs, one path relative to the root per line, in the order of the C locale:
# each self-test test-*.sh, each check check-*.sh, and each sensor sensor-*.sh whose header does
# not say it runs on instruction.
host_scripts() {
  local f name LC_ALL=C
  for f in "$1"/scripts/host/*/*.sh; do
    [[ -f "$f" ]] || continue
    name="${f##*/}"
    case "$name" in
      test-*.sh | check-*.sh) ;;
      sensor-*.sh) host_on_instruction "$f" && continue ;;
      *) continue ;;
    esac
    echo "${f#"$1"/}"
  done
}

# held_script <path> — whether a path relative to the root is a script the template's rules hold
# alike: scripts/<name>.sh or scripts/host/<host>/<name>.sh, and nothing in a directory below
# either, such as scripts/lib/ or a fixture (NUC-checks-are-bash §4, §8, §9).
held_script() {
  [[ "$1" == scripts/*.sh && "${1#scripts/}" != */* ]] && return 0
  [[ "$1" == scripts/host/*/*.sh && "${1#scripts/host/*/}" != */* ]]
}
