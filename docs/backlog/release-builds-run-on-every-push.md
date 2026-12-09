# The release builds of the Client and the Server run on every push

**Kind:** idea. Small gain in wall time; not a quick change.

**Observed.** In the pre-push run of 2026-12-09 that started from a clean target directory,
"Release build of the Client" took 121 s and "Release build of the Server" 80 s, on a branch whose
code change was two lockfiles. They run beside `scripts/check-rust.sh`, so they lengthen the run
less than their sum, but they take its cores.
[DEV-local-checks-scope-affected-crates](../adr/DEV-local-checks-scope-affected-crates.md) leaves
"the other checks of `scripts/check-all.sh` that run Cargo" out of its scope, the release builds
first among them.

**Idea.** Scope `scripts/check-release-build.sh` as the Rust check is scoped: run the build of a
product when a crate it builds is affected, or a whole-workspace input of that ADR's clause 3
changed. CI keeps building both on every pull request.

**Also covered elsewhere.** The lints of `opamp`, `fleet-pki`, `fleet-tls` and `fleet-transport`
per feature set, 21 builds, shrink with two other entries:
`post-quantum-in-one-place.md` drops the ten with `post-quantum`, and
`opamp-core-apart-from-its-drivers.md` drops the features of `opamp`. About five remain; no entry
of its own.

**Not verified.** How much the two builds lengthen a run that starts from a warm target directory.
