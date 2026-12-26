# shellcheck shell=bash
# The scope of a local run of the Cargo checks (DEV-local-gate-scopes-affected-crates): the paths a
# branch changed, the whole-workspace inputs among them, the workspace's members and their graph
# as Cargo resolves it, and the crates the changed paths change. Sourced by scripts/check-rust.sh
# and scripts/check-release-build.sh, after scripts/lib/git.sh; needs bash 4. The caller decides
# which crates a change affects from the graph: those that depend on a changed crate, or those a
# program links.

# scope_own_inputs <script> — prints the script, as a path from the root, and each library under
# scripts/lib/ or .agents/lib/ it sources, read from the shellcheck directive above each 'source'.
# A change to one of them makes a run whole.
scope_own_inputs() {
  echo "scripts/$(basename "$1")"
  sed -n -e 's|^[[:space:]]*# shellcheck .*source=\(lib/[A-Za-z0-9_.-]*\).*|scripts/\1|p' \
    -e 's|^[[:space:]]*# shellcheck .*source=\.\./\(\.agents/lib/[A-Za-z0-9_.-]*\).*|\1|p' "$1"
}

# scope_members — sets MEMBERS to the workspace's member directories, as the root Cargo.toml
# lists them on one line, and fails when it lists none that way.
# shellcheck disable=SC2034 # the variables it sets are the caller's
scope_members() {
  mapfile -t MEMBERS < <(sed -n 's/^members *= *\[\(.*\)\]/\1/p' Cargo.toml | tr -d '" ' | tr ',' '\n')
  (( ${#MEMBERS[@]} )) || { echo "Cargo.toml names no workspace members on one line" >&2; return 1; }
}

# scope_paths <own input>... — sets CHANGED to the paths changed in the working tree against the
# merge base with origin/main, else main, untracked files included, and WHOLE to why the run is
# whole: on main, without a merge base, or for a changed whole-workspace input — the root
# Cargo.toml, Cargo.lock, rust-toolchain.toml, a file under .cargo/, or one of the own inputs.
# WHOLE stays empty for a scoped run.
# shellcheck disable=SC2034 # the variables it sets are the caller's
scope_paths() {
  local branch base path input
  WHOLE="" CHANGED=()
  branch="$(git symbolic-ref --short -q HEAD 2>/dev/null || true)"
  base="$(main_merge_base HEAD || true)"
  if [[ "$branch" == main ]]; then
    WHOLE="the checkout is on main"
    return 0
  fi
  if [[ -z "$base" ]]; then
    WHOLE="no merge base with origin/main or main"
    return 0
  fi
  # NUL-separated: on lines, git quotes a special character.
  mapfile -d '' -t CHANGED < <(git diff -z --name-only --no-renames "$base" --
    git ls-files -z --others --exclude-standard)
  for path in ${CHANGED[@]+"${CHANGED[@]}"}; do
    case "$path" in
      Cargo.toml | Cargo.lock | rust-toolchain.toml | .cargo/*) WHOLE="$path changed" ;;
    esac
    for input in "$@"; do
      if [[ "$path" == "$input" ]]; then WHOLE="$path changed"; fi
    done
    if [[ -n "$WHOLE" ]]; then return 0; fi
  done
}

# scope_graph <edge kinds> — sets NAME_OF[<member dir>] to each member's package name and
# DEPS_OF[<package>] to the members it depends on directly by the edge kinds given, as 'cargo tree
# -e' takes them, from Cargo's resolve with every feature on, so no edge behind a feature is
# missed. 'cargo tree' prints each member at depth 0, then its direct dependencies at depth 1, each
# member in full.
# shellcheck disable=SC2034 # the variables it sets are the caller's
scope_graph() {
  local member graph root="" phys line dir
  declare -gA NAME_OF=() DEPS_OF=()
  for member in "${MEMBERS[@]}"; do NAME_OF[$member]=""; done
  graph="$(cargo tree --workspace --locked -e "$1" --target all --all-features \
    --depth 1 --no-dedupe --prefix depth --format '{p}')" || return 1
  phys="$(pwd -P)"
  while read -r line; do
    [[ "$line" =~ ^([01])([A-Za-z0-9_-]+)\ v[^\ ]+\ \(([^\)]+)\) ]] || continue
    dir="${BASH_REMATCH[3]#"$ROOT"/}" dir="${dir#"$phys"/}"
    [[ -v "NAME_OF[$dir]" ]] || continue
    NAME_OF[$dir]="${BASH_REMATCH[2]}"
    if [[ "${BASH_REMATCH[1]}" == 0 ]]; then
      root="${BASH_REMATCH[2]}"
    elif [[ -n "$root" && "${BASH_REMATCH[2]}" != "$root" ]]; then
      DEPS_OF[$root]+=" ${BASH_REMATCH[2]} "
    fi
  done <<< "$graph"
}

# scope_release <script> <program> — the scope of a release build: prints why it builds the
# program and returns 0, or why it skips it and returns 1. It builds on a whole run, or when the
# program's crate or a workspace crate it depends on by a normal or build dependency,
# transitively, is changed; a development dependency never enters a release build
# (DEV-local-gate-scopes-affected-crates §8, §9).
scope_release() {
  local program="$2" crate dep member grown hit=""
  local -a own_inputs
  local -A links=()
  mapfile -t own_inputs < <(scope_own_inputs "$1")
  scope_members || return 0
  scope_paths "${own_inputs[@]}"
  if [[ -n "$WHOLE" ]]; then
    echo "check-release-build: builds $program, as $WHOLE."
    return 0
  fi
  scope_graph normal,build || return 0
  scope_changed_crates
  links[$program]=1
  grown=1
  while ((grown)); do
    grown=0
    for crate in "${!links[@]}"; do
      for dep in ${DEPS_OF[$crate]-}; do
        if [[ ! -v "links[$dep]" ]]; then links[$dep]=1; grown=1; fi
      done
    done
  done
  for member in "${MEMBERS[@]}"; do
    crate="${NAME_OF[$member]}"
    if [[ -n "$crate" && -v "links[$crate]" && -v "CHANGED_CRATE[$crate]" ]]; then
      hit="$crate"
      break
    fi
  done
  if [[ -z "$hit" ]]; then
    echo "check-release-build: skips $program, as no crate it links changed; CI builds it."
    return 1
  fi
  echo "check-release-build: builds $program, as $hit changed; CI builds every program."
}

# scope_changed_crates — sets CHANGED_CRATE[<package>] for each member that a path of CHANGED
# changes: a path in the member's directory, or a file one of its sources compiles in through
# include_str! or include_bytes!, resolved against the directory of the source that names it.
# shellcheck disable=SC2034 # the variables it sets are the caller's
scope_changed_crates() {
  local member path file literal included
  declare -gA CHANGED_CRATE=()
  for member in "${MEMBERS[@]}"; do
    for path in ${CHANGED[@]+"${CHANGED[@]}"}; do
      if [[ "$path" == "$member"/* ]]; then CHANGED_CRATE[${NAME_OF[$member]}]=1; fi
    done
    while IFS=: read -r file literal; do
      included="$(realpath -m --relative-to="$ROOT" "$(dirname "$file")/$literal")"
      for path in ${CHANGED[@]+"${CHANGED[@]}"}; do
        if [[ "$path" == "$included" ]]; then CHANGED_CRATE[${NAME_OF[$member]}]=1; fi
      done
    done < <(grep -rEo --include='*.rs' 'include_(str|bytes)!\("[^"]+"\)' "$member" 2>/dev/null \
      | sed -E 's/include_(str|bytes)!\("([^"]+)"\)$/\2/')
  done
}
