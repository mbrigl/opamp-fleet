# An Agent that reconnects without a host certificate may be given a new identity

**Kind:** doubt.

**Observed.** On 2026-12-11, in a diagnosis run of
`a_config_change_reaches_both_supervised_agents_over_one_connection`, the Client lost its
connection and reconnected 1.3 s later. The Server had not yet seen the old connection end. It
answered the Client's own Agent with a new `instance_uid`, and the Client adopted it. The Agent
under the new identity had no labels and no assignment, so the test's wait timed out. The test
Server serves plaintext and presents no host. `Carried::of` takes an Agent that is still connected
on another connection as a duplicate when either connection presented no host
([SRV-instance-opens-chosen-planes §8](../adr/SRV-instance-opens-chosen-planes.md)). The same
happens to any Agent that reconnects quickly where no host certificate reaches the Server, such as
behind a load balancer that terminates TLS. The Server's own log of that run was not captured, so
the path is read from the code.

**Where.** `crates/fleet-server/src/fleet/held.rs` (`Carried::of`) and
`crates/fleet-server/src/fleet/session.rs`.
