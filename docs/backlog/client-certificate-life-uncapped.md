# A client certificate's life has no upper bound

**Kind:** defect.

**Observed.** [Q-7](../SPECIFICATION.md#quality-goals) asks that every client certificate the
Server issues end at most 90 days after it is issued. The Server does not bound it:

- `crates/fleet-server/src/config.rs` refuses `[client_ca] validity_days = 0` and nothing above it,
  so `validity_days = 3650` starts and issues certificates that live ten years.
- `crates/fleet-server/src/ca.rs` signs for `validity_days` as configured, for the classical and
  the ML-DSA-65 client certificate alike.
- The bootstrap certificate is capped already: `MAX_VALIDITY_DAYS = 90` in
  `crates/fleet-server/src/bootstrap.rs`.

The bound came with Q-7, after
[SEC-admission-by-client-certificate](../adr/SEC-admission-by-client-certificate.md) chose the
30-day default without one.

[SEC-agent-plane-ml-dsa-chains](../adr/SEC-agent-plane-ml-dsa-chains.md) applies `validity_days`
to the ML-DSA-65 client certificate as well, and sets no upper bound either.

**Idea.** An ADR decides how the Server holds the bound, for example a refusal at startup naming
`[client_ca] validity_days`, with a test that cites Q-7. A refusal would stop a `server.toml` that
already names a longer life, so the upgrade notes would need an entry.

**Also observed.**
[SEC-admission-by-client-certificate §8](../adr/SEC-admission-by-client-certificate.md)
says that with 30 days "a host offline for a fortnight still renews on its own". The Client renews
at two thirds of the life (`RENEW_AFTER` in `crates/fleet-agent/src/csr.rs`), so a host that leaves
just before that has ten days.
