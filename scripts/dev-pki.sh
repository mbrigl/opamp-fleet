#!/usr/bin/env bash
#
# Creates the certificates a development Server and Client need, since both refuse to run without
# them (SEC-tls13-bounded-input-capped-waits, SEC-admission-bootstrap-ca-optional), with the operator tool's `opamp-fleetctl pki init`
# (OPS-operator-program-fleetctl) — no openssl. Every certificate of the set says it is a development one:
# `OpAMP Fleet Dev … CA`, `O=Development` (OPS-operator-program-fleetctl §20).
# Everything lands in one directory, gitignored, and is for a development machine only: the keys
# are unencrypted and the CAs are throwaway.
#
#   server/        what the Server host needs: its certificate, the client CA and the bootstrap CA
#                  with their keys, and server.toml.fragment naming them
#   offline/       what stays with the operator: the server CA with its key, the package signing
#                  key (package-signing-key.pk8, its public half in package-signing-key.pub), and
#                  supervisor.toml.fragment naming where the Client keeps the bootstrap pair
#                  extracted from the bootstrap.p12 the Server issues, and the package
#                  verification key
#   server.toml / supervisor.toml
#                  a Server and a Client configuration that use the set, every other key at its
#                  default but one: server.toml serves the Agent plane on every interface, so
#                  Clients on other machines reach it; it carries the offer of the fleet's own
#                  telemetry to the observability stack in observability/ commented out
#
# The development Client enrols like any other host, with a bootstrap certificate the Server issues
# (SEC-bootstrap-certificates-and-enrolment): start the Server, run `scripts/seed_test_configs.sh --enrol`, which issues it,
# extracts its pair from the bootstrap.p12 into offline/ and approves the request, and start the
# Client while it waits.
# Trust the server CA, offline/server-ca.pem, in curl and in the browser.
#
# The configurations name the set by absolute path, so a set moved with its checkout, as from
# /workspace to /workspaces/<name>, names files that are gone. --repoint keeps the set's keys, which
# the enrolled Clients trust, and rewrites the place its four files name: server.toml,
# supervisor.toml and the two fragments. It reads the old place off the files, from each quoted
# path ending in /server/<file> or /offline/<file>, and names each file it changed. A set that names
# its own place is left alone. The VS Code task "dev pki" runs it before each launch on a set that
# exists, and makes one that does not.
#
# Usage:
#     scripts/dev-pki.sh [--root <dir>] [--repoint] [directory]
#                                       (default directory: .dev-pki in the repository root)
# Refuses to overwrite a directory that already holds a set. With --repoint, exit code 1 where the
# directory holds no set. Exit code 2 on an argument it does not read or a root that is no
# directory.

set -euo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/root.sh"
usage="scripts/dev-pki.sh [--root <dir>] [--repoint] [directory]"
# A directory it is given is read from where it was started, so it returns there after enter_root.
started="$PWD"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
repoint=0
rest=()
for arg in ${ARGS[@]+"${ARGS[@]}"}; do
  if [[ "$arg" == --repoint ]]; then repoint=1; else rest+=("$arg"); fi
done
rest_args "${BASH_SOURCE[0]}" "$usage" 1 ${rest[@]+"${rest[@]}"}
cd "$started"
OUT="${rest[0]:-$ROOT/.dev-pki}"

# known <place> <places...> — whether the place is one of the others.
known() {
  local place="$1" other
  shift
  for other in "$@"; do [[ "$place" == "$other" ]] && return 0; done
  return 1
}

# repoint_set — rewrite, in the four files of the set in $OUT, each place other than the set's own
# that a quoted path ending in /server/<file> or /offline/<file> names. Only the place before
# /server/ or /offline/ inside the quotes is replaced, so a place that is the start of another is
# left whole. A '&' in the new place stays a '&', not the text it replaces.
repoint_set() {
  shopt -u patsub_replacement 2>/dev/null || true
  local here file text line old dir from to changed=() olds=() re='"([^"]*)/(server|offline)/[^"/]+"'
  local files=(server.toml supervisor.toml server/server.toml.fragment offline/supervisor.toml.fragment)
  if [[ ! -d "$OUT/server" && ! -d "$OUT/offline" ]]; then
    echo "$OUT holds no set; scripts/dev-pki.sh $OUT makes one" >&2
    exit 1
  fi
  here="$(cd "$OUT" && pwd)"
  for file in "${files[@]}"; do
    [[ -f "$OUT/$file" ]] || continue
    while IFS= read -r line; do
      while [[ "$line" =~ $re ]]; do
        old="${BASH_REMATCH[1]}"
        line="${line#*"${BASH_REMATCH[0]}"}"
        known "$old" "$here" ${olds[@]+"${olds[@]}"} || olds+=("$old")
      done
    done < "$OUT/$file"
  done
  if ((${#olds[@]} == 0)); then
    echo "$here: nothing to repoint"
    return
  fi
  for file in "${files[@]}"; do
    [[ -f "$OUT/$file" ]] || continue
    IFS= read -r -d '' text < "$OUT/$file" || true
    line="$text"
    for old in "${olds[@]}"; do
      for dir in server offline; do
        from="\"$old/$dir/" to="\"$here/$dir/"
        text=${text//"$from"/$to}
      done
    done
    [[ "$text" == "$line" ]] && continue
    printf '%s' "$text" > "$OUT/$file"
    changed+=("$file")
  done
  for old in "${olds[@]}"; do echo "Repointed the set: $old → $here"; done
  printf '  %s\n' "${changed[@]}"
}

if ((repoint)); then
  repoint_set
  exit 0
fi

if [[ -e "$OUT/server" || -e "$OUT/offline" ]]; then
  echo "$OUT already holds a set; remove the directory to start over" >&2
  exit 1
fi
mkdir -p "$OUT"
chmod 700 "$OUT"
OUT="$(cd "$OUT" && pwd)"  # the configurations name the set by absolute path

(cd "$ROOT" && cargo run -q -p fleet-tools -- pki init \
  --server-dir "$OUT/server" --offline-dir "$OUT/offline" \
  --product "OpAMP Fleet Dev" --organization "Development" --name localhost)

{
  echo '# The Agent plane on every interface, for Clients on other machines (see config/server.toml).'
  echo 'listen = "0.0.0.0:4320"'
  echo
  cat "$OUT/server/server.toml.fragment"
  echo
  echo '# The fleet'"'"'s own telemetry, to the stack in observability/ (see config/server.toml).'
  echo '# [telemetry_offer]'
  echo '# metrics_endpoint = "http://127.0.0.1:4318/v1/metrics"'
  echo '# traces_endpoint = "http://127.0.0.1:4318/v1/traces"'
  echo '# logs_endpoint = "http://127.0.0.1:4318/v1/logs"'
} >"$OUT/server.toml"
{
  echo 'endpoint = "wss://127.0.0.1:4320/v1/opamp"'
  echo
  cat "$OUT/offline/supervisor.toml.fragment"
} >"$OUT/supervisor.toml"

cat <<EOF

Created in $OUT, with a server.toml and a supervisor.toml that use the set:

  cargo run -p fleet-server -- --config $OUT/server.toml
  scripts/seed_test_configs.sh --enrol     # issues the bootstrap certificate, approves the enrolment
  cargo run -p fleet-agent -- --config $OUT/supervisor.toml   # while --enrol waits
EOF
