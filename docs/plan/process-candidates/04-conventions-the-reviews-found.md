# Ticket: The conventions the reviews found are stated, and the ALPN of reqwest's TLS is tested

## What to build

Four rules reviews found by hand go into `docs/CONVENTIONS.md`, each with the evidence the backlog
line names, and one test holds a fifth:

- A port method that a security decision reads has no default answer.
- A migration whose column a store reads at open extends the "older release" instances of the
  instances test, and an additive migration's `oldest_server` names the release before.
- A test that asserts a secret is absent searches for a value nothing else carries by chance,
  never a prefix.
- A rustls configuration handed to reqwest offers only the ALPN protocols that reqwest's
  features speak: a test fails when it offers `h2` to a reqwest built without `http2`.

## Acceptance criteria

- [ ] Given `docs/CONVENTIONS.md`, when read, then it states each of the three conventions in the
  form of its other entries, with its reason.
- [ ] Given the configuration `fleet-tls` builds for reqwest, when a test reads its ALPN
  protocols, then it finds none that the workspace's reqwest features do not speak.
- [ ] Given that configuration changed to offer `h2` while reqwest lacks `http2`, when the test
  runs, then it fails naming the protocol.
- [ ] `scripts/check-docs.sh` and the crate's tests pass.

## Read first

- Touches: `docs/CONVENTIONS.md`, `crates/fleet-tls/src/client.rs`, the reqwest features in
  `Cargo.toml`.
- The spec's lines on the port method, the instances, the migration, the secret's absence and
  the ALPN.
- `NUC-base-is-fixed`: `docs/CONVENTIONS.md` is the project's own and may change.

## Blocked by

- None (can start immediately)

## Mode

with the human. DEV-maintainer-decides-agents-implement §5 sets the cap on open unattended agent
work at zero, so no ticket may run unattended. Otherwise, the criteria are decided by the doc check
and one test. Stop: a convention whose wording would change what an accepted ADR decides hands off
instead.
