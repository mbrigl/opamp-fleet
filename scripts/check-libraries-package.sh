#!/usr/bin/env bash
#
# The libraries package as a registry receives them: part 3a of
# DEV-libraries-packaged-before-published §17, the probe before the maintainer's first
# `cargo publish`, and the metadata of its clause 1. The packaging runs with --package, which the
# job libraries-package of .github/workflows/ci.yml passes. nuc gate runs the check without it,
# the metadata alone, since cargo reads the registry's index for the packaging.
#
#   libraries/metadata
#      A library is a crate under crates/ whose manifest sets 'publish = true'. Its [package]
#      table carries a description, a licence ('license' or 'license-file'), and a repository,
#      each set there or taken from the workspace ('<key>.workspace = true'), and a 'readme' where
#      a README.md stands beside the manifest. Reason words: 'missing' for a key that lacks, and
#      'none' where the workspace holds no library.
#
#   libraries/package, with --package
#      'cargo package --locked' packages every library in one run, so a library that names another
#      is packaged against that library's package of the same run, and builds each from its
#      package, outside the checkout. A failure of that run is a finding, with cargo's output
#      above it. Reason word: 'failed'. Nothing is packaged while the metadata has a finding.
#
# Bash + coreutils/grep/sed, plus cargo.
#
# Usage:
#     scripts/check-libraries-package.sh [--root <dir>] [--package]
# The root defaults to this repository; scripts/test-check-libraries-package.sh passes fixture
# workspaces. Exit code 0 when the check passes, 1 otherwise, and 2 on an argument it does not
# read or a root that is no directory.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/bash.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/bash.sh"
# shellcheck source-path=SCRIPTDIR source=lib/check.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/check.sh"
# shellcheck source-path=SCRIPTDIR source=lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/root.sh"
usage="scripts/check-libraries-package.sh [--root <dir>] [--package]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
set -- "${ARGS[@]}"
package=0
if [[ "${1:-}" == --package ]]; then package=1; shift; fi
rest_args "${BASH_SOURCE[0]}" "$usage" 0 "$@"

# package_table <manifest> — the lines of its [package] table, comments dropped first, so a
# header with a comment after it opens the table too.
package_table() {
  sed 's/[[:space:]]*#.*$//' "$1" | sed -n '/^\[package\][[:space:]]*$/,/^\[/{/^\[/!p}'
}

# has_key <table> <key>... — whether the table sets one of the keys, or takes it from the
# workspace.
has_key() {
  local table="$1" key
  shift
  for key in "$@"; do
    grep -qE "^${key//./\\.}(\\.workspace)?[[:space:]]*=" <<< "$table" && return 0
  done
  return 1
}

libraries=()
for manifest in crates/*/Cargo.toml; do
  [[ -f "$manifest" ]] || continue
  table="$(package_table "$manifest")"
  grep -qE '^publish[[:space:]]*=[[:space:]]*true$' <<< "$table" || continue
  name="$(sed -nE 's/^name[[:space:]]*=[[:space:]]*"([^"]+)"$/\1/p' <<< "$table" | head -n1)"
  [[ -n "$name" ]] || { add_error "$manifest: a library without a name [libraries/metadata:missing]"; continue; }
  libraries+=("$name")
  has_key "$table" description || add_error "$manifest: '$name' has no description [libraries/metadata:missing]"
  has_key "$table" license license-file || add_error "$manifest: '$name' has no licence [libraries/metadata:missing]"
  has_key "$table" repository || add_error "$manifest: '$name' has no repository [libraries/metadata:missing]"
  if [[ -f "$(dirname "$manifest")/README.md" ]] && ! has_key "$table" readme; then
    add_error "$manifest: '$name' has a README.md, and its manifest sets no 'readme' [libraries/metadata:missing]"
  fi
done

((${#libraries[@]})) || add_error "crates/: no manifest sets 'publish = true', so no library packages [libraries/metadata:none]"

if ((${#errors[@]} == 0 && package)); then
  args=()
  for name in "${libraries[@]}"; do args+=(-p "$name"); done
  echo "Packaging ${#libraries[@]} libraries: ${libraries[*]}"
  if ! cargo package --locked "${args[@]}"; then
    add_error "cargo package of ${libraries[*]} failed, as its output above says [libraries/package:failed]"
  fi
fi

if ((${#errors[@]})); then
  echo "Libraries package check FAILED:" >&2
  printf '  - %s\n' "${errors[@]}" >&2
  exit 1
fi
if ((package)); then
  echo "Libraries package check passed (${#libraries[@]} libraries packaged and built from their packages)."
else
  echo "Libraries package check passed (${#libraries[@]} libraries carry their metadata; the packaging runs in CI, with --package)."
fi
exit 0
