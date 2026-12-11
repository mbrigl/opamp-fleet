# An Agent whose certificate names no host is given a new identity when it reconnects early

**Kind:** defect, against an accepted decision. The human decides whether an ADR changes it.

**Observed.** On 2026-12-11, in a diagnosis run of
`a_config_change_reaches_both_supervised_agents_over_one_connection`, the Client lost its
connection and reconnected 1.3 s later. The Server had not yet seen the old connection end. It
answered the Client's own Agent with a new `instance_uid`, and the Client adopted it. The Agent
under the new identity had no labels and no assignment, so the test's wait timed out. That test
Server serves plaintext and presents no host.

A reading of the code and the record on 2026-12-11 found:

- `Carried::of` takes an Agent still connected on another connection for a duplicate when either
  connection presented no host. The Server then answers the newcomer a new `instance_uid` and
  starts an empty record for it. The old record keeps the labels and the assignment.
- [SRV-instance-opens-chosen-planes §8](../adr/SRV-instance-opens-chosen-planes.md) decides this:
  "A connection that presented no host has no such peer." Its Enforcement and
  `a_duplicate_on_live_connections_of_different_peers_is_rekeyed` in
  `crates/fleet-server/tests/instances.rs` pin it, with one and the same certificate on both
  connections.
- In a supported deployment, a connection presents no host where the Agent's certificate names no
  `urn:opamp-fleet:host:<id>`. That is a certificate an operator provisioned, until its first
  renewal through a Server with `[client_ca]`. Without `[client_ca]` it lasts for as long as the
  operator's PKI issues such certificates.
- The Agent plane admits no connection without a client certificate, so plaintext is a test
  setup only.
- A load balancer that terminates TLS is not supported in front of the Agent plane. The manual
  asks for one that passes TLS through, since the client certificate admits.
- The Server ends no idle WebSocket of its own, and
  [API-silent-websocket-is-ended §5](../adr/API-silent-websocket-is-ended.md) sets no TCP
  keepalive. After a network loss without a FIN, the old connection can therefore stay connected
  on the Server for minutes or longer. The window is not limited to a quick reconnect.

**Options.**

- Take the presented certificate (issuer and serial) for the peer where it names no host. One
  certificate is then one peer, as one host is.
- Let the newest connection take the Agent whatever it presented. This drops the rekeying of
  clones without a host, which leaves only the likely-duplicate log.
- Ping the old connection and decide after its answer or a bound.
- End an idle WebSocket on the Server's side. This narrows the window but does not close it.

**Where.** `crates/fleet-server/src/fleet/held.rs` (`Carried::of`),
`crates/fleet-server/src/fleet/session.rs` (the duplicate detection in `report_round`), and
[SRV-instance-opens-chosen-planes §8](../adr/SRV-instance-opens-chosen-planes.md).
