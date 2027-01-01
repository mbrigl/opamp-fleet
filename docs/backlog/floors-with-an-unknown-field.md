# A record says what a Client does with floors it cannot read, and the code does something else

**Kind:** defect in an accepted ADR, for the next record that supersedes or restates it.

**Observed.** The *Alternatives* of [SEC-post-quantum-hybrid](../adr/SEC-post-quantum-hybrid.md)
say that a Client which meets an unknown field in the served floors refuses every package offer.
It did not, before step 1 of the split moved the served floors to `fleet_protocol::floors`:

- `FloorFile::update` in `crates/fleet-agent/src/packages/floors.rs` logged a warning and decided
  the offers by the floors it held, as
  [PKG-versions-high-water-mark-floor §17](../adr/PKG-versions-high-water-mark-floor.md) asks for a
  failed fetch. Only a kept file that could not be read refused every offer.
- Since step 1, `fleet_protocol::floors` ignores an unknown field of the served floors, so a
  Client of that release or later reads the floors it knows.

So a raised floor silently failed to reach a Client from before step 1. The decision of the
record stands, since this is a reason for it too; its *Alternatives* name a behaviour no Client
had.
