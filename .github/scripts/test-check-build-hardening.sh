#!/usr/bin/env bash
#
# Self-test of .github/scripts/check-build-hardening.sh.
# Verifies: DEV-client-server-own-repositories NUC-checks-run-by-nuc
#
# Each case builds a fixture under a temporary directory — a release workflow, a second workflow,
# rust-toolchain.toml, Cargo.toml and the crate roots the check names — runs the check against
# it, and asserts the exit code and, for a failing case, the message that names the violation.
# The baseline passes; every other case loosens one thing the check holds, or writes it in a form
# the check has to read like the plain one.
#
# Usage:
#     .github/scripts/test-check-build-hardening.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=../../.agents/lib/bash.sh
source "$(dirname "${BASH_SOURCE[0]}")/../../.agents/lib/bash.sh"

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
CHECK="$ROOT/.github/scripts/check-build-hardening.sh"

# sed_in <file> <sed script> — edit a fixture file in place, the same way on GNU and BSD sed.
sed_in() {
  sed "$2" "$1" > "$1.tmp" && mv "$1.tmp" "$1"
}

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

failed=0
passed=0

# release <dir> [line...] — write release.yml: an advisories job, then a version job that tags,
# then a build job whose steps are the given lines (a passing set when none are given).
release() {
  local dir="$1"; shift
  local steps=("$@")
  if ((${#steps[@]} == 0)); then
    steps=(
      "- uses: actions/checkout@v7"
      "  with:"
      "    fetch-depth: 0"
      "    persist-credentials: false"
      "- run: cargo install --locked cargo-deb@3.8.0 cargo-generate-rpm@0.21.0"
    )
  fi
  {
    echo "name: Release"
    echo "on: [workflow_dispatch]"
    echo "jobs:"
    echo "  advisories:"
    echo "    runs-on: ubuntu-latest"
    echo "    steps:"
    echo "      - uses: actions/checkout@v7"
    echo "        with:"
    echo "          persist-credentials: false"
    echo "      - uses: taiki-e/install-action@v2"
    echo "        with:"
    echo "          tool: cargo-deny@0.20.2"
    echo "      - run: cargo deny check advisories"
    echo "  version:"
    echo "    needs: advisories"
    echo "    runs-on: ubuntu-latest"
    echo "    steps:"
    echo "      - name: Tag this commit"
    echo "        run: |"
    echo "          git tag \"\$tag\""
    echo "          git push origin \"\$tag\""
    echo "  build:"
    echo "    runs-on: ubuntu-latest"
    echo "    steps:"
    printf '      %s\n' "${steps[@]}"
  } > "$dir/.github/workflows/release.yml"
}

# workflow <dir> <line...> — write checks.yml with one job whose steps are the given lines.
workflow() {
  local dir="$1"; shift
  {
    echo "name: Checks"
    echo "on: [pull_request]"
    echo "jobs:"
    echo "  docs:"
    echo "    runs-on: ubuntu-latest"
    echo "    steps:"
    printf '      %s\n' "$@"
    echo "      - run: nuc check"
  } > "$dir/.github/workflows/checks.yml"
}

# devcontainer <dir> <line> — write .devcontainer/devcontainer.json with the given line as the one
# entry of its postCreateCommand.
devcontainer() {
  mkdir -p "$1/.devcontainer"
  {
    echo "{"
    echo "  // The container installs cargo-deny@0.19.0 for the supply-chain check."
    echo "  \"postCreateCommand\": {"
    echo "    $2"
    echo "  }"
    echo "}"
  } > "$1/.devcontainer/devcontainer.json"
}

# repo <name> — a fixture that passes the check, printed as its path.
repo() {
  local dir="$work/$1" crate_root
  mkdir -p "$dir/.github/workflows"
  release "$dir"
  workflow "$dir" "- uses: actions/checkout@v7" "  with:" "    persist-credentials: false"
  printf '[toolchain]\nchannel = "1.99.0"\ncomponents = ["rustfmt", "clippy"]\n' > "$dir/rust-toolchain.toml"
  printf '[workspace]\nresolver = "2"\n\n[profile.release]\noverflow-checks = true\n' > "$dir/Cargo.toml"
  devcontainer "$dir" '"deny": "cargo install --locked cargo-deny@0.20.2"'
  for crate_root in crates/hivevm-archive/src/lib.rs crates/hivevm-opamp/src/lib.rs \
                    crates/hivevm-opamp-connect/src/lib.rs \
                    crates/hivevm-pki/src/lib.rs crates/hivevm-release/src/lib.rs \
                    crates/hivevm-tls/src/lib.rs \
                    crates/hivevm-transport/src/lib.rs crates/fleet-core/src/lib.rs \
                    crates/fleet-protocol/src/lib.rs \
                    crates/fleet-server/src/lib.rs crates/fleet-server-ha/src/lib.rs \
                    crates/fleet-tools/src/main.rs; do
    mkdir -p "$dir/$(dirname "$crate_root")"
    printf '//! A crate.\n\n#![forbid(unsafe_code)]\n\npub mod a;\n' > "$dir/$crate_root"
  done
  for crate_root in crates/hivevm-nofollow/src/lib.rs crates/fleet-agent/src/lib.rs \
                    crates/fleet-agent/src/main.rs crates/fleet-agent/src/bin/stub_agent.rs \
                    crates/fleet-agent/src/bin/stub_crasher.rs crates/fleet-server/src/main.rs \
                    crates/fleet-server-ha/src/main.rs; do
    mkdir -p "$dir/$(dirname "$crate_root")"
    printf '//! A crate whose unsafe is documented.\n\npub mod a;\n' > "$dir/$crate_root"
  done
  echo "$dir"
}

# expect <pass|fail> <name> <dir> [needle] — run the check; when a needle is given, its output
# must contain it.
expect() {
  local want="$1" name="$2" dir="$3" needle="${4:-}"
  local out rc
  out="$(bash "$CHECK" --root "$dir" 2>&1)"; rc=$?
  if [[ "$want" == "pass" && $rc -eq 0 && ( -z "$needle" || "$out" == *"$needle"* ) ]] \
     || [[ "$want" == "fail" && $rc -ne 0 && ( -z "$needle" || "$out" == *"$needle"* ) ]]; then
    passed=$((passed + 1))
    return
  fi
  failed=$((failed + 1))
  echo "FAIL: $name (expected $want${needle:+ with needle \"$needle\"}, exit $rc)" >&2
  while IFS= read -r l; do printf '    %s\n' "$l"; done <<< "$out" >&2
}

d="$(repo baseline)"
expect pass "everything held" "$d" "3 checkouts without a kept token"

# --- 1. checkout ------------------------------------------------------------------------------

d="$(repo checkout-keeps-token)"
workflow "$d" "- uses: actions/checkout@v7"
expect fail "a checkout without persist-credentials" "$d" "checks.yml:7: the checkout keeps the token"

d="$(repo checkout-true)"
workflow "$d" "- uses: actions/checkout@v7" "  with:" "    persist-credentials: true"
expect fail "persist-credentials: true" "$d" "the checkout keeps the token"

d="$(repo checkout-commented)"
workflow "$d" "- uses: actions/checkout@v7" "  with:" "    # persist-credentials: false"
expect fail "persist-credentials only in a comment" "$d" "the checkout keeps the token"

d="$(repo checkout-keyed-form)"
workflow "$d" "- name: Check out" "  uses: actions/checkout@v7" "  with:" "    persist-credentials: false"
expect pass "a checkout written after a name key" "$d" "3 checkouts"

d="$(repo checkout-next-step)"
workflow "$d" "- uses: actions/checkout@v7" "- uses: other/action@v1" "  with:" "    persist-credentials: false"
expect fail "persist-credentials on the next step does not count" "$d" "the checkout keeps the token"

d="$(repo checkout-quoted)"
workflow "$d" "- uses: actions/checkout@v7" "  with:" "    persist-credentials: 'false'"
expect pass "the value in quotes" "$d" "3 checkouts"

# --- 2. release cache -------------------------------------------------------------------------

d="$(repo release-rust-cache)"
release "$d" "- uses: Swatinem/rust-cache@v2"
expect fail "rust-cache in the release" "$d" "a release restores a cache"

d="$(repo release-actions-cache)"
release "$d" "- name: Cache" "  uses: actions/cache/restore@v4"
expect fail "actions/cache in the release" "$d" "a release restores a cache"

d="$(repo cache-elsewhere)"
workflow "$d" "- uses: actions/checkout@v7" "  with:" "    persist-credentials: false" "- uses: Swatinem/rust-cache@v2"
expect pass "a cache outside the release is not this check's" "$d"

# --- 3. release tools -------------------------------------------------------------------------

d="$(repo install-unpinned)"
release "$d" "- run: cargo install cargo-deb cargo-generate-rpm --locked"
expect fail "cargo install without versions" "$d" "takes cargo-deb at whatever version"

d="$(repo install-half-pinned)"
release "$d" "- run: cargo install --locked cargo-deb@3.8.0 cargo-generate-rpm"
expect fail "one crate pinned, one not" "$d" "takes cargo-generate-rpm at whatever version"

d="$(repo install-version-flag)"
release "$d" "- run: cargo install cargo-deb --version 3.8.0 --locked"
expect pass "--version" "$d"

d="$(repo install-action-unpinned)"
release "$d" "- uses: taiki-e/install-action@v2" "  with:" "    tool: cargo-deny"
expect fail "an install action without a version" "$d" "the install action takes cargo-deny"

# --- 4. release gate --------------------------------------------------------------------------

d="$(repo no-gate)"
sed_in "$d/.github/workflows/release.yml" '/cargo deny check advisories/d'
expect fail "no advisory check" "$d" "runs no 'cargo deny check advisories'"

d="$(repo gate-after-tag)"
sed_in "$d/.github/workflows/release.yml" '/cargo deny check advisories/d'
printf '      - run: cargo deny check advisories\n' >> "$d/.github/workflows/release.yml"
expect fail "the advisory check in a job the tag push does not need" "$d" "pushes the tag without needing"

d="$(repo needs-dropped)"
sed_in "$d/.github/workflows/release.yml" '/needs: advisories/d'
expect fail "the tagging job no longer needs the advisory job" "$d" "job 'version' pushes the tag without needing"

d="$(repo needs-other)"
sed_in "$d/.github/workflows/release.yml" 's/needs: advisories/needs: build/'
expect fail "the tagging job needs another job" "$d" "pushes the tag without needing"

d="$(repo needs-inline-list)"
sed_in "$d/.github/workflows/release.yml" 's/needs: advisories/needs: [lint, advisories]/'
expect pass "needs as an inline list" "$d"

d="$(repo needs-block-list)"
sed_in "$d/.github/workflows/release.yml" 's/needs: advisories/needs:\n      - lint\n      - advisories/'
expect pass "needs as a block list" "$d"

d="$(repo gate-in-same-job)"
sed_in "$d/.github/workflows/release.yml" '/needs: advisories/d; s/^      - name: Tag this commit$/      - run: cargo deny check advisories\n      - name: Tag this commit/'
expect pass "the advisory check earlier in the tagging job itself" "$d"

d="$(repo gate-after-push-same-job)"
sed_in "$d/.github/workflows/release.yml" '/needs: advisories/d; s/^          git push origin .*$/&\n      - run: cargo deny check advisories/'
expect fail "the advisory check after the push in the same job" "$d" "pushes the tag without needing"

d="$(repo no-release)"
rm "$d/.github/workflows/release.yml"
expect fail "no release workflow" "$d" "release.yml: not found"

# --- 5. compiler ------------------------------------------------------------------------------

d="$(repo channel-stable)"
sed_in "$d/rust-toolchain.toml" 's/"1.99.0"/"stable"/'
expect fail "a channel name" "$d" "rust-toolchain.toml: 'channel' is not an exact"

d="$(repo channel-minor)"
sed_in "$d/rust-toolchain.toml" 's/"1.99.0"/"1.99"/'
expect fail "a minor version only" "$d" "rust-toolchain.toml: 'channel' is not an exact"

d="$(repo no-toolchain)"
rm "$d/rust-toolchain.toml"
expect fail "no rust-toolchain.toml" "$d" "rust-toolchain.toml: not found"

# --- 6. release profile -----------------------------------------------------------------------

d="$(repo no-overflow)"
printf '[workspace]\nresolver = "2"\n' > "$d/Cargo.toml"
expect fail "no release profile" "$d" "no 'overflow-checks = true'"

d="$(repo overflow-elsewhere)"
printf '[profile.dev]\noverflow-checks = true\n\n[profile.release]\nlto = false\n' > "$d/Cargo.toml"
expect fail "overflow checks under another profile" "$d" "no 'overflow-checks = true'"

d="$(repo overflow-false)"
printf '[profile.release]\noverflow-checks = false\n' > "$d/Cargo.toml"
expect fail "overflow checks off" "$d" "no 'overflow-checks = true'"

# --- 7. unsafe code ---------------------------------------------------------------------------

d="$(repo unsafe-allowed)"
printf '//! A crate.\n\npub mod a;\n' > "$d/crates/fleet-core/src/lib.rs"
expect fail "a crate root without the attribute" "$d" "crates/fleet-core/src/lib.rs: does not carry"

d="$(repo unsafe-allowed-transport)"
printf '//! A crate.

pub mod loopback;
' > "$d/crates/hivevm-transport/src/lib.rs"
expect fail "hivevm-transport's root without the attribute" "$d" \
  "crates/hivevm-transport/src/lib.rs: does not carry"

d="$(repo unsafe-commented)"
printf '//! A crate.\n\n// #![forbid(unsafe_code)]\n' > "$d/crates/hivevm-opamp/src/lib.rs"
expect fail "the attribute in a comment" "$d" "crates/hivevm-opamp/src/lib.rs: does not carry"

d="$(repo crate-root-gone)"
rm "$d/crates/fleet-tools/src/main.rs"
expect fail "a named crate root missing" "$d" "crates/fleet-tools/src/main.rs: not found"

d="$(repo allowed-root-gone)"
rm "$d/crates/fleet-server-ha/src/main.rs"
expect fail "a crate root allowed unsafe missing" "$d" "crates/fleet-server-ha/src/main.rs: not found"

d="$(repo crate-unread)"
mkdir -p "$d/crates/fleet-new/src"
printf '//! A crate.\n\npub mod a;\n' > "$d/crates/fleet-new/src/lib.rs"
expect fail "a crate the check neither reads nor exempts" "$d" \
  "crates/fleet-new/src/lib.rs: a crate root the check does not read"

d="$(repo bin-unread)"
printf '//! A binary.\n\nfn main() {}\n' > "$d/crates/fleet-agent/src/bin/stub_new.rs"
expect fail "a binary the check neither reads nor exempts" "$d" \
  "crates/fleet-agent/src/bin/stub_new.rs: a crate root the check does not read"

d="$(repo bin-dir-unread)"
mkdir -p "$d/crates/fleet-agent/src/bin/stub_dir"
printf '//! A binary.\n\nfn main() {}\n' > "$d/crates/fleet-agent/src/bin/stub_dir/main.rs"
expect fail "a binary in a directory the check neither reads nor exempts" "$d" \
  "crates/fleet-agent/src/bin/stub_dir/main.rs: a crate root the check does not read"

# --- 8. one cargo-deny ------------------------------------------------------------------------

d="$(repo deny-container-differs)"
devcontainer "$d" '"deny": "cargo install --locked cargo-deny@0.19.0"'
expect fail "the Dev Container installs another cargo-deny" "$d" "devcontainer.json:4:0.19.0"

d="$(repo deny-workflows-differ)"
workflow "$d" "- uses: actions/checkout@v7" "  with:" "    persist-credentials: false" \
  "- uses: taiki-e/install-action@v2" "  with:" "    tool: cargo-deny@0.20.3"
expect fail "two workflows install two cargo-deny" "$d" "checks.yml:12:0.20.3"

d="$(repo deny-workflow-unpinned)"
workflow "$d" "- uses: actions/checkout@v7" "  with:" "    persist-credentials: false" \
  "- uses: taiki-e/install-action@v2" "  with:" "    tool: cargo-deny"
expect fail "a workflow installs cargo-deny at no version" "$d" "checks.yml:12: installs cargo-deny at no version"

d="$(repo deny-container-absent)"
devcontainer "$d" '"xwin": "cargo install --locked cargo-xwin@0.24.2"'
expect fail "the Dev Container installs no cargo-deny" "$d" "installs no 'cargo-deny@<version>'"

d="$(repo deny-container-unpinned)"
devcontainer "$d" '"deny": "cargo install --locked cargo-deny"'
expect fail "the Dev Container installs cargo-deny at no version" "$d" "installs no 'cargo-deny@<version>'"

d="$(repo deny-no-container)"
rm -r "$d/.devcontainer"
expect pass "no Dev Container, the workflows alone" "$d" "1 cargo-deny pins at one version"

d="$(repo deny-in-a-tool-list)"
sed_in "$d/.github/workflows/release.yml" 's/tool: cargo-deny@0.20.2/tool: cargo-nextest@0.9.1,cargo-deny@0.20.2/'
devcontainer "$d" '"deny": "cargo install --locked cargo-deny@0.20.3"'
expect fail "a pin inside a tool list" "$d" "release.yml:12:0.20.2"

# --- 9. plain values --------------------------------------------------------------------------

checkout=("- uses: actions/checkout@v7" "  with:" "    persist-credentials: false")

d="$(repo plain-colon)"
workflow "$d" "${checkout[@]}" "- name: Check" '  run: nuc gate --only "github: check-action-refs.sh"'
expect fail "an unquoted value with a colon and a space" "$d" "checks.yml:11: an unquoted value"

d="$(repo plain-colon-item)"
workflow "$d" "${checkout[@]}" "- run: echo done:"
expect fail "an unquoted value of a list item that ends in a colon" "$d" "checks.yml:10: an unquoted value"

d="$(repo plain-colon-after-block)"
workflow "$d" "${checkout[@]}" "- run: |" "    echo a: b" "- name: one: two"
expect fail "an unquoted value after a block scalar" "$d" "checks.yml:12: an unquoted value"

d="$(repo plain-colon-allowed)"
workflow "$d" "${checkout[@]}" '- name: "one: two"' "  env:" "    LABEL: 'github: x'" \
  "    URL: https://example.invalid # a comment: not read" "  run: |" "    key: value: more" "" "    echo done:"
expect pass "a quoted value, a URL, a comment, and a block scalar" "$d" "check passed"

# --- summary ----------------------------------------------------------------------------------

if ((failed)); then
  echo "Build hardening self-test FAILED ($failed of $((passed + failed)) cases)." >&2
  exit 1
fi
echo "Build hardening self-test passed ($passed cases)."
exit 0
