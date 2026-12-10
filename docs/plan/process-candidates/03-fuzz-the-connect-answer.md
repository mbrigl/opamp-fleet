# Ticket: The reader of a proxy's answer to `CONNECT` has a fuzz target

## What to build

The Client parses the head a proxy answers to `CONNECT` from bytes of the network
([CLT-proxy-tunnel-in-fleet-transport §6](../../adr/CLT-proxy-tunnel-in-fleet-transport.md)).
Q-2 asks a fuzz target of every such parser, and this one
has none. Add it, seeded from the tunnel's tests, and fix what it finds.

## Acceptance criteria

- [ ] Given `fuzz/fuzz_targets/`, when the fuzz check lists the targets, then one drives the reader
  of the `CONNECT` answer with arbitrary bytes, the 8 KiB bound included.
- [ ] Given the target's short run in the fuzz check, when it runs, then it finds no panic and no
  read past the bound.
- [ ] `scripts/test-check-fuzz-targets.sh` and `scripts/check-all.sh` pass.

## Read first

- Touches: `crates/fleet-transport/src/client/tunnel.rs`, `fuzz/Cargo.toml`,
  `fuzz/fuzz_targets/`.
- [CLT-proxy-tunnel-in-fleet-transport §6](../../adr/CLT-proxy-tunnel-in-fleet-transport.md),
  Q-2 of `docs/SPECIFICATION.md`.
- Golden path: `fuzz/fuzz_targets/body_decode.rs` and its entry in `fuzz/Cargo.toml`.

## Blocked by

- None (can start immediately)

## Mode

with the human. DEV-maintainer-decides-agents-implement §5 sets the cap on open unattended agent
work at zero, so no ticket may run unattended. Otherwise, the criteria are decided by the fuzz
check. Stop: a crash the fix of which changes what that clause decides hands off with the crashing
input.
