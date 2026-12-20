#!/usr/bin/env bash
#
# Dev Container check for this repository (NUC-container-hides-host-daemon, NUC-hooks-run-nuc §4).
#
# NUC-container-hides-host-daemon keeps the host daemon out of a Dev Container's reach, locks its
# Features, and mounts each project under a path of its own. A tree without .devcontainer/ has no
# Dev Container, and nothing binds it (§1): the check passes and says so. Otherwise it reads the
# files the decision names and fails on what would break a clause:
#
#   §2 Socket: .devcontainer/devcontainer.json mounts no host Docker socket — no 'docker.sock'
#      and no '/var/run/docker' on any line that is not a full-line comment — and adds no
#      Feature whose id names 'docker-outside-of-docker', the one that mounts it. An engine
#      inside the container, such as the Docker-in-Docker Feature, talks to no host engine and
#      is the project's choice.
#   §3 Features: every Feature is referenced by its major version tag alone ('<ref>:N'), never
#      untagged, ':latest', a full version, or a digest in the hand-edited file; and
#      .devcontainer/devcontainer-lock.json exists and its 'features' block names exactly the
#      Features of devcontainer.json.
#   §4 Host side: in a tree with .vscode/, which uses VS Code, .vscode/settings.json pins the
#      container-management extension to the host ('"ms-azuretools.vscode-containers": ["ui"]'
#      inside the 'remote.extensionKind' object). A tree without .vscode/ is not checked for it.
#   §5 Mount path: 'workspaceFolder' and the target of 'workspaceMount', where the file sets them,
#      are '/workspaces/${localWorkspaceFolderBasename}', the default of Dev Containers.
#   nuc: devcontainer.json adds the Feature ghcr.io/hivevm/features/nuc, which installs the nuc the
#      git hooks hand their work to; without it they run no check and only guard main
#      (NUC-hooks-run-nuc §4, §7). §3 holds its tag and its lock as any Feature's. Where nuc.toml
#      names a minimum X.Y.Z (NUC-hooks-run-nuc §3), the version the lock pins for the Feature,
#      which names the release of nuc it installs, is an X.Y.Z no older than that minimum: a
#      container rebuilt from a lock behind it installs a nuc every hook refuses. nuc.toml is read
#      as scripts/check-hooks.sh reads it (scripts/lib/pin.sh).
#   §6 Git settings: the postStartCommand of devcontainer.json runs 'git config core.hooksPath
#      .githooks', 'git config merge.ff false', 'git config pull.ff only', and 'git config
#      merge.adr-index.driver' with the driver's command as CONTRIBUTING.md writes it. The value is
#      read from its key to the next top-level key, whatever its form: a string, an array, or an
#      object.
#
# Only the default definition is read; a variant under a subdirectory of .devcontainer/ is not.
# devcontainer.json allows comments, so full-line '//' comments are dropped before reading; a
# trailing comment is treated as content. A Feature id is a key directly inside the 'features'
# object, whatever its value — an options object or a version string — found by tracking brace
# depth over the text split at braces and commas, so a block written on one line reads the same
# as one written out. The files are small and hand-written, and no JSON parser is guaranteed on
# PATH.
# A file of the three that is no JSON fails on that alone, and the rules that read it say nothing:
# it holds an object at its root, closes every string and bracket by its own kind, and holds
# nothing after the object but blanks and comments. The commas, colons, and values are not read.
#
# Pure bash + coreutils/grep/awk. Usage:
#     scripts/check-devcontainer.sh [--root <dir>]
# The root defaults to this repository; scripts/test-check-devcontainer.sh passes fixtures.
# Exit code 0 when the check passes, 1 otherwise, and 2 on an argument it does not read
# or a root that is no directory.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/bash.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/bash.sh"

# shellcheck source-path=SCRIPTDIR source=lib/check.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/check.sh"

# shellcheck source-path=SCRIPTDIR source=lib/pin.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/pin.sh"

# shellcheck source-path=SCRIPTDIR source=lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/root.sh"
usage="scripts/check-devcontainer.sh [--root <dir>]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 0 "${ARGS[@]}"
CONFIG=".devcontainer/devcontainer.json"
LOCK=".devcontainer/devcontainer-lock.json"
SETTINGS=".vscode/settings.json"

# uncommented <file> — the file without its full-line '//' comments.
uncommented() { grep -vE '^[[:space:]]*//' "$1"; }

# readable <file> — true if the file is one object of JSON with comments: an object at its root,
# every string and bracket closed by its own kind, and nothing after it but blanks and comments.
# Strings are skipped with their escapes, and '//' and '/* */' comments outside them; the commas,
# colons, and values between the brackets are not read.
# A byte-order mark that starts the file is skipped, as a parser of JSON may skip it.
readable() {
  LC_ALL=C awk '
    NR == 1 && substr($0, 1, 3) == "\357\273\277" { $0 = substr($0, 4) }
    { text = text $0 "\n" }
    END {
      n = length(text)
      for (i = 1; i <= n; i++) {
        c = substr(text, i, 1)
        if (in_string) {
          if (c == "\\") i++
          else if (c == "\"") in_string = 0
          continue
        }
        if (c == "/" && substr(text, i + 1, 1) == "/") {
          while (i <= n && substr(text, i, 1) != "\n") i++
          continue
        }
        if (c == "/" && substr(text, i + 1, 1) == "*") {
          end = index(substr(text, i + 2), "*/")
          if (!end) exit 1
          i += end + 2
          continue
        }
        if (c ~ /[[:space:]]/) continue
        if (closed || (!depth && c != "{")) exit 1
        if (c == "\"") in_string = 1
        else if (c == "{" || c == "[") open[++depth] = c
        else if (c == "}" || c == "]") {
          if (open[depth--] != (c == "}" ? "{" : "[")) exit 1
          if (!depth) closed = 1
        }
      }
      exit !closed
    }' "$1"
}

# feature_ids <file> — the keys directly inside the "features" object, one per line.
feature_ids() {
  uncommented "$1" | awk '
    {
      gsub(/\{/, "{\n"); gsub(/\}/, "\n}"); gsub(/,/, ",\n")
      n = split($0, fragments, "\n")
      for (i = 1; i <= n; i++) {
        line = fragments[i]
        if (line ~ /"features"[[:space:]]*:[[:space:]]*\{/) { base = depth; in_features = 1 }
        else if (in_features && depth == base + 1 && line ~ /^[[:space:]]*"[^"]+"[[:space:]]*:/) {
          key = line
          sub(/^[[:space:]]*"/, "", key); sub(/".*$/, "", key)
          print key
        }
        m = split(line, chars, "")
        for (j = 1; j <= m; j++) {
          if (chars[j] == "{") depth++
          else if (chars[j] == "}") { depth--; if (in_features && depth == base) in_features = 0 }
        }
      }
    }'
}

# top_level_value <file> <key> — the text after the top-level key up to the next top-level key or
# the end, whatever its value holds. A top-level key is a string at depth 1 that opens the file's
# object or follows a comma there; strings are skipped with their escapes, so a brace inside one,
# such as '${containerWorkspaceFolder}', counts for nothing.
top_level_value() {
  uncommented "$1" | awk -v want="$2" '
    { text = text $0 "\n" }
    END {
      n = length(text)
      for (i = 1; i <= n; i++) {
        c = substr(text, i, 1)
        if (in_string) {
          if (c == "\\") { s = s c substr(text, i + 1, 1); i++ }
          else if (c == "\"") {
            in_string = 0
            if (is_key) { capture = (s == want); is_key = 0; continue }
          } else s = s c
          if (capture && !is_key) printf "%s", (c == "\\" ? substr(text, i - 1, 2) : c)
          continue
        }
        if (c == "\"") { in_string = 1; s = ""; is_key = (depth == 1 && expect_key); expect_key = 0 }
        else if (c == "{" || c == "[") { depth++; if (depth == 1) expect_key = 1 }
        else if (c == "}" || c == "]") depth--
        else if (c == "," && depth == 1) expect_key = 1
        if (capture && !is_key) printf "%s", c
      }
    }'
}

# locked_entry <lock> <feature id> — the text inside the braces of the Feature's entry in the lock,
# its lines joined; nothing where the lock has no entry for it. The entry is the quoted id that a
# colon and an opening brace follow, so the id named as a value, as in a 'dependsOn' list, is
# skipped. An entry of the lock holds no object of its own, so its first closing brace ends it.
locked_entry() {
  uncommented "$1" | tr '\n' ' ' | awk -v key="\"$2\"" '{
    rest = $0
    while ((i = index(rest, key))) {
      rest = substr(rest, i + length(key))
      if (rest ~ /^[[:space:]]*:[[:space:]]*\{/) {
        from = index(rest, "{"); to = index(rest, "}")
        if (to > from) print substr(rest, from + 1, to - from - 1)
        exit
      }
    }
  }'
}

features=() locked=()
if [[ ! -d "$ROOT/.devcontainer" ]]; then
  echo "Dev Container check passed: no .devcontainer/, so nothing binds (NUC-container-hides-host-daemon §1). [devcontainer/check:unbound]"
  exit 0
fi
if [[ ! -f "$ROOT/$CONFIG" ]]; then
  add_error "$CONFIG: not found — a .devcontainer/ without its definition (NUC-container-hides-host-daemon §1) [devcontainer/definition:absent]"
elif ! readable "$ROOT/$CONFIG"; then
  add_error "$CONFIG: is no JSON — an object at its root, every string and bracket closed by its own kind; repair it, so that the clauses of the decision can be read from it (NUC-container-hides-host-daemon §1) [devcontainer/definition:unreadable]"
else
  # §2 Socket.
  if grep -qE 'docker\.sock|/var/run/docker' <<< "$(uncommented "$ROOT/$CONFIG")"; then
    add_error "$CONFIG: mounts the host Docker socket — the Dev Container never reaches the host engine (NUC-container-hides-host-daemon §2); manage host containers from the host-side extension instead [devcontainer/socket:mount]"
  fi

  mapfile -t features < <(feature_ids "$ROOT/$CONFIG")
  for id in "${features[@]}"; do
    if [[ "$id" == *docker-outside-of-docker* ]]; then
      add_error "$CONFIG: Feature '$id' would mount the host Docker socket — it is not added (NUC-container-hides-host-daemon §2) [devcontainer/socket:feature]"
    fi
    # §3 Pinning.
    [[ "$id" =~ :[0-9]+$ ]] \
      || add_error "$CONFIG: Feature '$id' is not pinned by its major version tag alone ('<ref>:N') — an untagged, mutable, or fully versioned reference is not what the lock resolves (NUC-container-hides-host-daemon §3) [devcontainer/lock:tag]"
  done

  # §3 Lock.
  if [[ ! -f "$ROOT/$LOCK" ]]; then
    add_error "$LOCK: not found — the lock is committed so that the same commit yields the same Features (NUC-container-hides-host-daemon §3) [devcontainer/lock:absent]"
  elif ! readable "$ROOT/$LOCK"; then
    add_error "$LOCK: is no JSON — an object at its root, every string and bracket closed by its own kind; regenerate the lock (rebuild the container) (NUC-container-hides-host-daemon §3) [devcontainer/lock:unreadable]"
  else
    mapfile -t locked < <(feature_ids "$ROOT/$LOCK")
    for id in "${features[@]}"; do
      _contains "$id" "${locked[@]}" \
        || add_error "$LOCK: has no entry for Feature '$id' — regenerate the lock (rebuild the container) so the Feature builds from a resolved digest (NUC-container-hides-host-daemon §3) [devcontainer/lock:missing]"
    done
    for id in "${locked[@]}"; do
      _contains "$id" "${features[@]}" \
        || add_error "$LOCK: lists Feature '$id', which $CONFIG no longer adds — the lock was not regenerated (NUC-container-hides-host-daemon §3) [devcontainer/lock:stale]"
    done
  fi

  # NUC-hooks-run-nuc §4: the nuc Feature, on any tag; §3 above holds the tag.
  nuc_id=""
  for id in "${features[@]}"; do
    [[ "$id" == ghcr.io/hivevm/features/nuc || "$id" == ghcr.io/hivevm/features/nuc:* ]] && nuc_id="$id"
  done
  [[ -n "$nuc_id" ]] \
    || add_error "$CONFIG: adds no Feature 'ghcr.io/hivevm/features/nuc' — the git hooks hand their work to nuc, and without it they run no check and only guard main (NUC-hooks-run-nuc §4, §7) [devcontainer/nuc:absent]"

  # NUC-hooks-run-nuc §3, §4: the version the lock pins for the nuc Feature names the release of
  # nuc it installs, and is no older than the minimum of nuc.toml. Without a nuc.toml or a minimum
  # X.Y.Z, scripts/check-hooks.sh fails and this rule says nothing; a lock without the entry fails
  # §3 above.
  minimum="$(nuc_minimum "$ROOT")"
  if [[ -n "$nuc_id" && "$minimum" =~ $NUC_VERSION_RE ]] && _contains "$nuc_id" "${locked[@]}"; then
    version="$(sed -nE 's/.*"version"[[:space:]]*:[[:space:]]*"([^"]*)".*/\1/p' \
      <<< "$(locked_entry "$ROOT/$LOCK" "$nuc_id")")"
    if [[ ! "$version" =~ $NUC_VERSION_RE ]]; then
      add_error "$LOCK: its entry for '$nuc_id' names no version X.Y.Z — the version names the release of nuc the Feature installs, which the minimum of nuc.toml bounds; regenerate the lock (NUC-hooks-run-nuc §3, §4) [devcontainer/nuc:unversioned]"
    elif version_older "$version" "$minimum"; then
      add_error "$LOCK: pins the nuc Feature at $version, older than the minimum $minimum of nuc.toml — a container rebuilt from it installs a nuc every hook refuses; move the lock with the minimum (NUC-hooks-run-nuc §3, §4) [devcontainer/nuc:outdated]"
    fi
  fi

  # §6 Git settings: the text from the postStartCommand key to the next top-level key, its
  # whitespace collapsed.
  post="$(top_level_value "$ROOT/$CONFIG" postStartCommand | tr '\t\n' '  ' | tr -s ' ')"
  for setting in "core.hooksPath .githooks" "merge.ff false" "pull.ff only" \
    "merge.adr-index.driver '.githooks/merge-adr-index %O %A %B %S %X %Y'"; do
    [[ "$post" == *"git config $setting"* ]] \
      || add_error "$CONFIG: postStartCommand does not run 'git config $setting' — the git hooks and the merge settings they rely on are enabled on every start (NUC-container-hides-host-daemon §6) [devcontainer/git-settings:absent]"
  done

  # §5 Mount path: a key the file leaves out takes the default, which is the path itself.
  # shellcheck disable=SC2016  # the variable is devcontainer.json's, not the shell's
  own='/workspaces/${localWorkspaceFolderBasename}'
  folder="$(top_level_value "$ROOT/$CONFIG" workspaceFolder)"
  [[ -z "$folder" || "$folder" == *"\"$own\""* ]] \
    || add_error "$CONFIG: workspaceFolder is not '$own' — a path every project shares gives every project one agent memory (NUC-container-hides-host-daemon §5) [devcontainer/mount-path:folder]"
  # The target is one of the mount's comma-separated options, under any of its names.
  mount="$(top_level_value "$ROOT/$CONFIG" workspaceMount | tr -d '" \t\n')"
  mount_own=0
  [[ -z "$mount" ]] && mount_own=1
  IFS=',' read -ra options <<< "$mount"
  for option in "${options[@]}"; do
    case "${option#:}" in target="$own" | dst="$own" | destination="$own") mount_own=1 ;; esac
  done
  ((mount_own)) \
    || add_error "$CONFIG: workspaceMount does not target '$own' — a path every project shares gives every project one agent memory (NUC-container-hides-host-daemon §5) [devcontainer/mount-path:mount]"
fi

# §4 Host side, only in a tree that uses VS Code: the pair has to sit inside the
# 'remote.extensionKind' object, so the text is flattened and matched from that key up to the
# first closing brace.
if [[ -d "$ROOT/.vscode" && ! -f "$ROOT/$SETTINGS" ]]; then
  add_error "$SETTINGS: not found — it pins the container-management extension to the host side (NUC-container-hides-host-daemon §4) [devcontainer/settings:absent]"
elif [[ -d "$ROOT/.vscode" ]] && ! readable "$ROOT/$SETTINGS"; then
  add_error "$SETTINGS: is no JSON — an object at its root, every string and bracket closed by its own kind; repair it, so that the pin of the container-management extension can be read (NUC-container-hides-host-daemon §4) [devcontainer/settings:unreadable]"
elif [[ -d "$ROOT/.vscode" ]] && ! grep -qE '"remote\.extensionKind":\{[^}]*"ms-azuretools\.vscode-containers":\["ui"\]' \
       <<< "$(uncommented "$ROOT/$SETTINGS" | tr -d ' \t\n')"; then
  add_error "$SETTINGS: does not pin 'ms-azuretools.vscode-containers' to [\"ui\"] under 'remote.extensionKind' — without it the extension runs in the container and asks for the socket (NUC-container-hides-host-daemon §4) [devcontainer/settings:unpinned]"
fi

if ((${#errors[@]})); then
  echo "Dev Container check FAILED:" >&2
  printf '  - %s\n' "${errors[@]}" >&2
  exit 1
fi

echo "Dev Container check passed (${#features[@]} Features pinned and locked, no host socket, git hooks enabled, a path of its own). [devcontainer/check:passed]"
exit 0
