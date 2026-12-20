#!/usr/bin/env bash
#
# Boundary check between the core and the host (NUC-host-is-an-adapter §5).
#
# Reads the core scripts: each scripts/*.sh, each file of scripts/lib/, each file of .githooks/,
# and each script *.sh under .agents/skills/. It reads no self-test test-*.sh and no fixture
# under scripts/fixtures/, which build adapters on purpose, and nothing under scripts/host/, which
# is the adapter. A line whose first non-blank character is '#' is a comment and is not read, nor
# is a trailing comment, a blank and a '#' to the end of the line. A code line fails:
#
#   cli      it calls gh, the host's CLI: 'gh' as a command, at the start of the line or after
#            ';', '&', '|', '(', '$(', or a backtick, each with any blanks after it and then any
#            of the words 'if', 'then', 'else', 'elif', 'do', 'while', 'until', '!', '{', 'exec',
#            'command', 'env', 'time', 'xargs' and of the assignments '<name>=<value>', each with
#            a blank after it; or it names gh as the default of a variable, '${<name>:-gh}' or
#            '${<name>:=gh}' with or without the colon; or it assigns gh, quoted or not, to a
#            variable, '<name>=gh'. A word that holds the letters, such as 'ghost' or 'gh-pages',
#            is no call. Two gaps are known, as the check reads no quotes: a string is read as
#            code, so a pattern in it that matches gh, as grep -E '(^|;)gh ' does, passes only
#            while gh in it stands where no call would; and a ' #' inside a string cuts the line
#            there as if a comment began, so a call after it is not seen;
#   adapter  it names the adapter's directory, '.github' and a slash. The runner names a workflow
#            that publishes in a comment, which is not read.
#
# No line is exempt: a line that must call the host or read its files belongs in the host's
# subdirectory of scripts/host/ (NUC-host-is-an-adapter §2). The cases stand in
# scripts/fixtures/check-boundary.txt.
#
# Pure bash + coreutils. Usage:
#     scripts/check-boundary.sh [--root <dir>]
# The root defaults to this repository; scripts/test-check-boundary.sh passes fixtures.
# Exit code 0 when the check passes, 1 otherwise, and 2 on an argument it does not read.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/bash.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/bash.sh"

# shellcheck source-path=SCRIPTDIR source=lib/check.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/check.sh"

# shellcheck source-path=SCRIPTDIR source=lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/root.sh"
usage="scripts/check-boundary.sh [--root <dir>]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 0 "${ARGS[@]}"

# The adapter's directory, held apart from its slash so that this file does not name it.
adapter=".github"
# A call: a separator, then any words and assignments that may stand before a command, then gh.
words='if|then|else|elif|do|while|until|!|\{|exec|command|env|time|xargs'
prefix="($words|[A-Za-z_][A-Za-z0-9_]*=[^[:space:]]*)[[:space:]]+"
cli_re="(^|[;&|(\`])[[:space:]]*($prefix)*gh([[:space:]);|&\`]|\$)"
default_re='\$\{[A-Za-z_][A-Za-z0-9_]*:?[-=]gh\}'
# An assignment of the CLI to a variable, quoted or not.
assign_re="(^|[^A-Za-z0-9_])[A-Za-z_][A-Za-z0-9_]*=[\"']?gh[\"']?([[:space:]);|&\`]|\$)"

# The core scripts, one path relative to the root per line.
core_files() {
  local f
  for f in "$ROOT"/scripts/*.sh "$ROOT"/scripts/lib/* "$ROOT"/.githooks/*; do
    [[ -f "$f" && "${f##*/}" != test-*.sh ]] && echo "${f#"$ROOT"/}"
  done
  [[ -d "$ROOT/.agents/skills" ]] \
    && find "$ROOT/.agents/skills" -type f -name '*.sh' ! -name 'test-*.sh' | sed "s|^$ROOT/||"
}

files=0
while IFS= read -r rel; do
  files=$((files + 1))
  # Only a line that holds gh or the directory can break a rule.
  while IFS= read -r hit; do
    n="${hit%%:*}" line="${hit#*:}"
    [[ "$line" =~ ^[[:space:]]*# ]] && continue
    code="${line%%[[:space:]]#*}"
    reasons=()
    [[ "$code" =~ $cli_re || "$code" =~ $default_re || "$code" =~ $assign_re ]] && reasons+=(cli)
    [[ "$code" == *"$adapter/"* ]] && reasons+=(adapter)
    for reason in "${reasons[@]}"; do
      case "$reason" in
        cli) add_error "$rel:$n: calls gh, the host's CLI — a core script needs no host; the call belongs in the host's subdirectory of scripts/host/ (NUC-host-is-an-adapter §5) [boundary/core:cli]" ;;
        adapter) add_error "$rel:$n: names the adapter's directory $adapter/ — a core script reads no file of the host; the reading belongs in the host's subdirectory of scripts/host/ (NUC-host-is-an-adapter §5) [boundary/core:adapter]" ;;
      esac
    done
  done < <(grep -nF -e gh -e "$adapter/" "$ROOT/$rel")
done < <(core_files | LC_ALL=C sort)

if ((${#errors[@]})); then
  echo "Boundary check FAILED:" >&2
  printf '  - %s\n' "${errors[@]}" >&2
  exit 1
fi

echo "Boundary check passed: no line of the $files core scripts calls the host or names its directory. [boundary/check:passed]"
exit 0
