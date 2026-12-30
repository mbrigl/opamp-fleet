# Two records say what a Client does with floors it cannot read, and the code does something else

**Kind:** defect in two accepted ADRs, for the next record that supersedes or restates them.

**Observed.** The *Context* of
[DEV-client-server-own-repositories](../adr/DEV-client-server-own-repositories.md) and the
*Alternatives* of [SEC-post-quantum-hybrid](../adr/SEC-post-quantum-hybrid.md) say that a Client
which meets an unknown field in the served floors refuses every package offer. It does not.

- `FloorFile::update` in `crates/fleet-agent/src/packages/floors.rs` logs a warning and decides the
  offers by the floors it holds, as
  [PKG-versions-high-water-mark-floor §17](../adr/PKG-versions-high-water-mark-floor.md) asks for a
  failed fetch.
- Only a kept file that cannot be read refuses every offer.

So a raised floor silently fails to reach such a Client. The decisions of both records stand, since
this is a reason for them too.
