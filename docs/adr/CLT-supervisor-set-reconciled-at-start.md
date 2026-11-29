# CLT-supervisor-set-reconciled-at-start: A locally edited Supervisor set is reported at start, and the Server's set wins once it answers

- **Status:** 🟢 accepted
- **Date:** 2026-11-29
- **Deciders:** Markus Brigl
- **Applies to:** the start of the Client Agent's remote configuration in `crates/fleet-agent/src/reconfigure.rs` and `crates/fleet-agent/src/storage.rs`, the Client Agent's reported `last_remote_config_hash` and `RemoteConfigStatus`, and every document that tells an operator what happens to a local edit of the `[[supervisor]]` blocks

## Context

While `[supervisors] server_manages_set` is true, the Server's set of `[[supervisor]]` blocks is
authoritative for a Client
([CLT-server-manages-the-supervisor-set §7](CLT-server-manages-the-supervisor-set.md)). An apply
rewrites the blocks in `supervisor.toml`, and the Client stores the offer in `remote-config.pb`.

An operator may still edit the blocks on the host, on purpose in an emergency or by mistake. At the
next start the Client runs the edited blocks, restores the stored offer and reports its hash as
applied. The Server then takes the same offer as a report, not an apply
([CLT-server-manages-the-supervisor-set §28](CLT-server-manages-the-supervisor-set.md)). Nothing
sends the Server's set again. The host runs a set the Server does not know of, and the fleet view
says it runs the Server's. That record names the drift as a trade-off and leaves reconciling it at
startup out of its scope. G-2 asks that the Server knows the fleet's state.

The human chose: the local edit runs until the Server answers, so an edit made while the Server is
down holds; then the Server's set wins, visibly.

## Decision

We will compare the Supervisor blocks with the stored offer at start, and report no applied set on
a difference.

1. **The comparison runs at start, before the Client connects.**
   - It runs while `server_manages_set` is true and `remote-config.pb` holds a set.
   - It compares the blocks as startup reads them, not the bytes of the file. Comments and
     formatting do not count.
2. **A difference is logged and kept running.**
   - The Client logs a warning that names each Supervisor whose block differs, is added or is
     gone.
   - The Client runs the blocks of the file, as today.
3. **A difference makes the stored hash unreported.**
   - The Client Agent must not report the stored offer's hash as `last_remote_config_hash`.
   - It must not report a `RemoteConfigStatus` for that offer.
   - The Client keeps `remote-config.pb` and its entry files, so a later identical offer still
     finds them.
4. **The Server's next offer is applied as any other.**
   - An offer of the stored hash is then an apply, not a report.
   - The apply compares the offer with the file, as
     [CLT-server-manages-the-supervisor-set §7](CLT-server-manages-the-supervisor-set.md) decides,
     and rewrites the blocks that differ.
5. **No difference changes nothing.** The Client reports the stored hash as before.

**Out of scope:**

- an edit made while the Client runs, which the next start finds;
- a Client with `server_manages_set` false, whose blocks are the operator's
  ([CLT-server-manages-the-supervisor-set §17](CLT-server-manages-the-supervisor-set.md));
- showing the drift in the fleet view beyond the status the Server already receives.

## Latitude

None.

## Alternatives considered

- **Writing the stored offer's blocks back at start.** The Server's set wins at once, offline too.
  An edit made while the Server is down then lasts only until the next restart. The human chose to
  let it hold until the Server answers.
- **Keeping the local edit and reporting the drift only.** The host keeps running a set the Server
  does not know, until a new rollout. G-2 stays unmet for that host.
- **Refusing to start on a difference.** A host that lost its Server and was repaired by hand
  would not run at all.
- **Doing nothing.** The drift stays silent until the next rollout overwrites it.

## Sources / Prior art

- [CLT-server-manages-the-supervisor-set §5](CLT-server-manages-the-supervisor-set.md),
  [CLT-server-manages-the-supervisor-set §7](CLT-server-manages-the-supervisor-set.md),
  [CLT-server-manages-the-supervisor-set §16](CLT-server-manages-the-supervisor-set.md),
  [CLT-server-manages-the-supervisor-set §28](CLT-server-manages-the-supervisor-set.md),
  its consequences and its follow-up.
- OpAMP specification, `last_remote_config_hash` and `RemoteConfigStatus`:
  <https://opentelemetry.io/docs/specs/opamp/>.
- Kubernetes and Argo CD reconcile a live object against the desired state and report drift:
  <https://argo-cd.readthedocs.io/en/stable/user-guide/diffing/>.

## Consequences

- Positive: a local edit of the blocks is logged at start, and the Server's set returns as soon as
  the Server answers. The fleet view stops claiming a set the host does not run.
- Negative / trade-offs: an operator's deliberate edit lasts only until the Server answers. To keep
  it, the operator sets `server_manages_set = false` or lists the Supervisor in
  `remote_config_disabled`.
- Follow-ups: none.

## Enforcement

These tests will carry `Verifies: CLT-supervisor-set-reconciled-at-start`:

- [`crates/fleet-agent/src/reconfigure.rs`](../../crates/fleet-agent/src/reconfigure.rs):
  - `a_locally_edited_block_is_logged_and_the_stored_hash_is_not_reported` (clauses 1 to 3);
  - `a_comment_or_a_reformatted_file_is_no_difference` (clauses 1, 5);
  - `the_servers_offer_of_the_stored_hash_is_applied_after_a_difference` (clause 4).
