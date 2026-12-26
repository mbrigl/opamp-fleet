#!/usr/bin/env bash
#
# Self-test of scripts/dev-pki.sh --repoint.
# Verifies: NUC-checks-run-by-nuc
#
# Each case writes a development set by hand under a temporary directory, as scripts/dev-pki.sh
# leaves it: server/ and offline/ with a stand-in for each key, the two fragments, server.toml and
# supervisor.toml, every path in them under the absolute place the set was made in. No case runs
# cargo: a stand-in on PATH records a call, and every case asserts there was none. The cases: a
# set that moved is repointed in all four files and keeps its keys; a set whose two configurations
# were repointed by hand but whose fragments were not; half a set; a place with an '&'; the
# refusal of the create path; a set that names its own place; no set; an argument the script does
# not read.
#
# Inputs: scripts/dev-pki.sh scripts/lib/
#
# Usage:
#     scripts/test-dev-pki.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
SCRIPT="$ROOT/scripts/dev-pki.sh"

mkdir -p "$work/bin"
printf '#!/bin/sh\ntouch "%s/cargo-ran"\nexit 1\n' "$work" > "$work/bin/cargo"
chmod +x "$work/bin/cargo"
export PATH="$work/bin:$PATH"

# fragments <dir> <prefix> — the two fragments of a set, naming its files under <prefix>.
fragments() {
  cat > "$1/server/server.toml.fragment" <<EOF
[tls]
cert_file = "$2/server/server.pem"
key_file = "$2/server/server-key.pem"
client_ca_file = "$2/server/client-ca.pem"

[client_ca]
cert_file = "$2/server/client-ca.pem"
key_file = "$2/server/client-ca-key.pem"
EOF
  cat > "$1/offline/supervisor.toml.fragment" <<EOF
[tls]
ca_file = "$2/offline/server-ca.pem"
cert_file = "$2/offline/bootstrap.pem"
key_file = "$2/offline/bootstrap-key.pem"

[packages]
verification_key = "5f28ee68"
EOF
}

# configurations <dir> — server.toml and supervisor.toml, from the fragments as they stand.
configurations() {
  { echo 'listen = "0.0.0.0:4320"'; echo; cat "$1/server/server.toml.fragment"; } > "$1/server.toml"
  { echo 'endpoint = "wss://127.0.0.1:4320/v1/opamp"'; echo
    cat "$1/offline/supervisor.toml.fragment"; } > "$1/supervisor.toml"
}

# set_at <dir> <prefix> — a set in <dir> whose four files name it under <prefix>.
set_at() {
  mkdir -p "$1/server" "$1/offline"
  echo key > "$1/server/server-key.pem"
  echo key > "$1/offline/server-ca-key.pem"
  fragments "$1" "$2"
  configurations "$1"
}

# names_only <dir> <prefix> — every path of the four files is under <prefix>, and one is.
# shellcheck disable=SC2317,SC2329 # run by check
names_only() {
  local f paths
  for f in server.toml supervisor.toml server/server.toml.fragment offline/supervisor.toml.fragment; do
    grep -qF "\"$2/server/" "$1/$f" || grep -qF "\"$2/offline/" "$1/$f" || return 1
    paths="$(grep -E '"/[^"]*/(server|offline)/' "$1/$f")"
    ! grep -qvF "\"$2/" <<< "$paths" || return 1
  done
}

# keeps <dir> — the keys and the values that are no path are as the set was made.
# shellcheck disable=SC2317,SC2329 # run by check
keeps() {
  [[ "$(cat "$1/server/server-key.pem" "$1/offline/server-ca-key.pem")" == $'key\nkey' ]] \
    && grep -qxF 'verification_key = "5f28ee68"' "$1/supervisor.toml" \
    && grep -qxF 'endpoint = "wss://127.0.0.1:4320/v1/opamp"' "$1/supervisor.toml" \
    && grep -qxF 'listen = "0.0.0.0:4320"' "$1/server.toml"
}

# names_no_configuration <output> — the output lists neither server.toml nor supervisor.toml.
# shellcheck disable=SC2317,SC2329 # run by check
names_no_configuration() { ! grep -qE '^ *(server|supervisor)\.toml$' <<< "$1"; }

# shellcheck disable=SC2317,SC2329 # run by check
no_cargo() { [[ ! -e "$work/cargo-ran" ]]; }

# --- cases: a set that moved ---------------------------------------------------------------

# Made in /workspace, now in a directory whose path has a space.
d="$work/workspaces/the fleet/.dev-pki"
set_at "$d" /workspace/.dev-pki
out="$(bash "$SCRIPT" --repoint "$d" 2>&1)"; rc=$?
check "a moved set: the script succeeds" test "$rc" -eq 0
check "a moved set: all four files name the set's place" names_only "$d" "$d"
check "a moved set: the keys and the other values stay" keeps "$d"
check "a moved set: the old and the new place are named" \
  output_holds "$out" "/workspace/.dev-pki → $d"
out="$(bash "$SCRIPT" --repoint "$d" 2>&1)"; rc=$?
check "a moved set, again: nothing to repoint" test "$rc" -eq 0
check "a moved set, again: it says so" output_holds "$out" "nothing to repoint"

# The default directory is .dev-pki in the root, relative paths read from where it started.
r="$work/root"
mkdir -p "$r"
set_at "$r/.dev-pki" /elsewhere/.dev-pki
out="$(bash "$SCRIPT" --root "$r" --repoint 2>&1)"; rc=$?
check "the default set: the script succeeds" test "$rc" -eq 0
check "the default set: all four files name its place" names_only "$r/.dev-pki" "$r/.dev-pki"
set_at "$work/rel/set" /elsewhere/set
out="$(cd "$work/rel" && bash "$SCRIPT" --repoint set 2>&1)"; rc=$?
check "a relative directory: the script succeeds" test "$rc" -eq 0
check "a relative directory: read from where the script started" \
  names_only "$work/rel/set" "$work/rel/set"

# --- cases: repointed by hand, but for the fragments ---------------------------------------

d="$work/mixed/.dev-pki"
set_at "$d" "$d"
fragments "$d" /workspace/.dev-pki
out="$(bash "$SCRIPT" --repoint "$d" 2>&1)"; rc=$?
check "a mixed set: the script succeeds" test "$rc" -eq 0
check "a mixed set: all four files name the set's place" names_only "$d" "$d"
check "a mixed set: the keys and the other values stay" keeps "$d"
check "a mixed set: the fragments are named" \
  output_holds "$out" "server/server.toml.fragment"
check "a mixed set: the configurations are not named" \
  names_no_configuration "$out"

# --- cases: half a set ---------------------------------------------------------------------

# Only offline/ is left, with its fragment and supervisor.toml: what exists is repointed.
d="$work/half/.dev-pki"
mkdir -p "$d/offline"
cat > "$d/offline/supervisor.toml.fragment" <<EOF
[tls]
ca_file = "/workspace/.dev-pki/offline/server-ca.pem"
EOF
cp "$d/offline/supervisor.toml.fragment" "$d/supervisor.toml"
out="$(bash "$SCRIPT" --repoint "$d" 2>&1)"; rc=$?
check "half a set: the script succeeds" test "$rc" -eq 0
for f in supervisor.toml offline/supervisor.toml.fragment; do
  check "half a set: $f names its place" grep -qxF "ca_file = \"$d/offline/server-ca.pem\"" "$d/$f"
done
check "half a set: no file is made" test ! -e "$d/server.toml" -a ! -e "$d/server"

# A place with an '&': bash 5.2 reads an unquoted '&' in a replacement as the text replaced.
d="$work/a&b/.dev-pki"
set_at "$d" /workspace/.dev-pki
bash "$SCRIPT" --repoint "$d" > /dev/null 2>&1; rc=$?
check "a place with an '&': the script succeeds" test "$rc" -eq 0
check "a place with an '&': all four files name it" names_only "$d" "$d"

# --- cases: the create path ----------------------------------------------------------------

# Without --repoint, a directory that holds a set is refused, moved or not, before cargo.
d="$work/create/.dev-pki"
set_at "$d" /workspace/.dev-pki
out="$(bash "$SCRIPT" "$d" 2>&1)"; rc=$?
check "an existing set without --repoint: the script fails" test "$rc" -eq 1
check "an existing set without --repoint: it says so" output_holds "$out" "already holds a set"
check "an existing set without --repoint: no file changes" \
  grep -qF '"/workspace/.dev-pki/server/' "$d/server.toml"

# --- cases: nothing to repoint -------------------------------------------------------------

d="$work/home/.dev-pki"
set_at "$d" "$d"
before="$(cat "$d"/*.toml "$d"/*/*.fragment)"
out="$(bash "$SCRIPT" --repoint "$d" 2>&1)"; rc=$?
check "a set in place: the script succeeds" test "$rc" -eq 0
check "a set in place: it says there is nothing to repoint" output_holds "$out" "nothing to repoint"
check "a set in place: no file changes" test "$before" = "$(cat "$d"/*.toml "$d"/*/*.fragment)"

# --- cases: no set -------------------------------------------------------------------------

d="$work/empty"
mkdir -p "$d"
out="$(bash "$SCRIPT" --repoint "$d" 2>&1)"; rc=$?
check "no set: the script fails" test "$rc" -eq 1
check "no set: it says how to make one" output_holds "$out" "scripts/dev-pki.sh"
check "no set: nothing is made" test -z "$(ls -A "$d")"
out="$(bash "$SCRIPT" --repoint "$work/absent" 2>&1)"; rc=$?
check "no directory: the script fails" test "$rc" -eq 1
check "no directory: nothing is made" test ! -e "$work/absent"

# --- cases: an argument it does not read ---------------------------------------------------

out="$(bash "$SCRIPT" --repoint --bogus 2>&1)"; rc=$?
check "an unknown argument: exit 2" test "$rc" -eq 2
check "an unknown argument: the usage names --repoint" output_holds "$out" "[--repoint]"
out="$(bash "$SCRIPT" --repoint "$work/a" "$work/b" 2>&1)"; rc=$?
check "two directories: exit 2" test "$rc" -eq 2

check "no case ran cargo" no_cargo

summary "Development PKI self-test"
