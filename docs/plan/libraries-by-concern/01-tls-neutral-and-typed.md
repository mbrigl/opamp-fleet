# Ticket: `hivevm-tls` reads as a library of its own, and a test keeps it so

## What to build

The tracer bullet. `hivevm-tls` has typed errors and a neutral rustdoc. The structural test gains
the rules of the neutral surface and the error types over a list of the libraries done so far,
which holds `hivevm-tls` alone. Each later ticket adds its crates to that list.

## Acceptance criteria

- [ ] Given `hivevm-tls`, when a public function can fail, then it returns an error enum of the
      crate deriving `thiserror::Error`, and no public signature returns `String` or
      `Box<dyn Error>` as its error.
- [ ] Given the shipped code of `hivevm-tls`, when its doc comments and `README.md` are read, then
      none names an ADR identifier, a link into `docs/`, `opamp-fleet`, `server.toml` or
      `supervisor.toml`; each citation the docs held stands as a `//` comment beside its item.
- [ ] Given the Server, the Client and the operator tool, when a TLS failure reaches the user,
      then the printed message reads as before, and every existing test that pins one passes
      unchanged.
- [ ] Given a library on the structural test's list, when its `src/` or `README.md` gains an ADR
      identifier in a doc comment, a `docs/` link, or a `pub fn` returning `Result<_, String>`,
      then the test fails naming the crate, the file and the line. A case of the test shows that
      it fails.

## Read first

- Touches: `crates/hivevm-tls/`, `crates/fleet-core/tests/dependency_direction.rs`, the callers of
  `hivevm_tls` in `crates/fleet-agent/`, `crates/fleet-server/` and `crates/fleet-tools/`.
- DEV-ten-crates-drivers-apart §25, §27 and §31, and its Enforcement; the spec's
  *Implementation decisions*.
- The golden path for an error enum: `hivevm_opamp::endpoint::BodyError`.
- The seam: `dependency_direction.rs`, beside `the_neutral_crates_name_nothing_of_this_project`.

## Blocked by

- None (can start immediately)

## Mode

with the human: every ticket of this project is.
