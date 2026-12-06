# Two instances can each sign a first move of one Host

**Kind:** defect.

**Observed.** On 2026-12-06, ticket 04 of `certificates-ml-dsa` checks whether a Host has moved
before it signs a first move to ML-DSA-65 at once
([SEC-agent-plane-ml-dsa-chains §14](../adr/SEC-agent-plane-ml-dsa-chains.md)). The check asks
this instance's register and, on a shared store, the store. The check and the write of the move
are not one step. Two instances on one PostgreSQL store that receive a move of the same Host at
the same moment can each read "not moved" and each sign. The second move would then not be
refused, and its refusal is the signal that someone else holds the Host's key. The adversary
cannot choose when the real host moves, so the window is hard to hit on purpose. The human chose
on 2026-12-06 to record it rather than close it now.

**Where.** `crates/fleet-server/src/fleet/approval.rs` (the move rule) and
`crates/fleet-server/src/revocation.rs` (`Revocations::host_holds`). A fix would check again
inside the write: `record_with` under the state lock, and `decide_renewal` in
`crates/fleet-server/src/postgres/ledger.rs`.
