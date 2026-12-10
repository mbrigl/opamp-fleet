# SEC-client-certificate-life-bounded: The Server refuses a client certificate life above 90 days at startup

- **Status:** 🟢 accepted
- **Date:** 2026-12-07
- **Deciders:** Markus Brigl
- **Applies to:** `[client_ca] validity_days` of `server.toml`, its check in `crates/fleet-server/src/config.rs`, the life `crates/fleet-server/src/ca.rs` gives a classical or an ML-DSA-65 client certificate, `config/server.toml`, and every document that names the life of a client certificate or the upgrade step that lowers it

## Context

**Q-7** of the [specification](../SPECIFICATION.md) asks that every client certificate the Server
issues end at most 90 days after it is issued. **Q-1**'s refusals set the pattern: a setting
that breaks a quality goal stops the start, naming the setting.

[SEC-admission-by-client-certificate §8](SEC-admission-by-client-certificate.md) has the Server
sign CSRs as a local CA while `[client_ca]` is configured. It sets `validity_days` to 30 by
default and refuses `0`. It bounds nothing above. A `server.toml` with `validity_days = 3650`
starts today, and the Server issues host certificates that live ten years.
[SEC-agent-plane-ml-dsa-chains §6](SEC-agent-plane-ml-dsa-chains.md) lets the ML-DSA client CA
take the same `validity_days`, so the gap is the same for an ML-DSA-65 client certificate.

Four facts shape the decision:

- **The bound adds to the record and contradicts none of it.** The default of 30 stays, and so
  does the refusal of `0`. Only the values above 90 change from accepted to refused.
- **A bootstrap certificate is bounded already.** `MAX_VALIDITY_DAYS = 90` in
  `crates/fleet-server/src/bootstrap.rs` caps the life an operator may ask for
  ([OPS-operator-program-fleetctl §14](OPS-operator-program-fleetctl.md)). That cap answers a
  request on the Operator plane with `400`. The bound here is on a file read at startup. The two
  numbers agree, but each follows its own reason.
- **One sentence of the record is wrong.**
  [SEC-admission-by-client-certificate §8](SEC-admission-by-client-certificate.md)
  says that with 30 days "a host offline for a fortnight still renews on its own". The Client
  renews at two thirds of the life (`RENEW_AFTER` in `crates/fleet-agent/src/connection/csr.rs`,
  [SEC-admission-by-client-certificate §10](SEC-admission-by-client-certificate.md)). A host
  that leaves just before that point has a third of 30 days, ten days, before its certificate
  ends.
  The accepted record stays as it is. The correction goes to the next normalization.
- **The refusal breaks a configuration that starts today.** An operator who chose a longer life
  must lower it before the upgrade, or the Server does not start.

## Decision

We will refuse, at the Server's startup, a `[client_ca] validity_days` above 90, for the classical
and the ML-DSA-65 client certificate alike.

1. **`validity_days` runs from 1 to 90.**
   - The Server must refuse a value above 90 at startup.
   - The refusal must name `[client_ca] validity_days` and the bound of 90.
   - The default of 30 and the refusal of `0` stay as
     [SEC-admission-by-client-certificate §8](SEC-admission-by-client-certificate.md) decides
     them.
2. **The bound holds for both client CAs.** The ML-DSA client CA takes the same `validity_days`
   ([SEC-agent-plane-ml-dsa-chains §6](SEC-agent-plane-ml-dsa-chains.md)), so the one refusal
   bounds the classical and the ML-DSA-65 client certificate.
3. **The Server refuses and never adjusts.** The Server must not shorten a value it is given. It
   must issue for exactly the `validity_days` it accepted.
4. **The bound is one constant in the Server's configuration.** The constant must cite Q-7. It
   must not be shared with the bootstrap certificate's cap, whose reason is its own.
5. **The upgrade says it before it breaks.** The upgrade notes of the manual and the changelog
   must name the refusal and the fix: lower `validity_days` to 90 or less before upgrading.

**Out of scope:**

- the life of a bootstrap certificate, which
  [OPS-operator-program-fleetctl §14](OPS-operator-program-fleetctl.md) bounds;
- the default of 30 days and the point of renewal;
- certificates an operator provisions by hand in `supervisor.toml`, which the Server does not
  issue;
- the correction of
  [SEC-admission-by-client-certificate §8](SEC-admission-by-client-certificate.md),
  left to the next normalization.

## Latitude

None.

## Alternatives considered

- **Clamp a longer value to 90, with a warning.** The Server would start, and Q-7 would hold. An
  operator's explicit value would be overridden, and a warning in a startup log is easily missed.
  The certificate would then end earlier than the configuration says, and nobody reading the file
  would know.
- **Warn only.** The Server would start and issue as configured. Q-7 says a certificate *shall*
  end within 90 days, and a warning lets one live longer.
- **Supersede SEC-admission-by-client-certificate with a record that carries the bound.** That
  record decides admission, the Operator plane's guard, the revocation list and where the CA keys
  live. Nothing in it is wrong except one sentence of
  [SEC-admission-by-client-certificate §8](SEC-admission-by-client-certificate.md).
  Restating all of it to add one bound is heavy, and a normalization restates the record anyway.
- **Share `MAX_VALIDITY_DAYS` of the bootstrap certificate.** One number would serve both. The
  bootstrap cap follows from a request on the Operator plane, this one from Q-7. A change of one
  would silently move the other.

## Sources / Prior art

None external. The number is Q-7's. The facts are read in the code: the check of `[client_ca]` in
`crates/fleet-server/src/config.rs`, the life given in `crates/fleet-server/src/ca.rs`, the cap in
`crates/fleet-server/src/bootstrap.rs`, and `RENEW_AFTER` in
`crates/fleet-agent/src/connection/csr.rs`.

## Consequences

- Positive: no setting makes host certificates long-lived. A key copied off a host opens nothing
  after at most 90 days, and a revoked certificate would have ended within the same bound anyway.
- Positive: Q-7 holds by a refusal a test decides, in the pattern of Q-1's refusals.
- Negative / trade-offs: a `server.toml` that names more than 90 stops starting after the upgrade.
  The operator lowers the value before upgrading. Certificates already issued keep their life
  until they are renewed, and each renewal then issues for the new value.
- Negative / trade-offs: even at 90 days, a host that leaves just before its renewal has 30 days
  before its certificate ends. A host away longer must enrol again.
- Rollback: an older Server accepts any value, so a downgrade starts with the lowered
  configuration as well as with the old one.
- Follow-ups: the next normalization corrects the sentence of
  [SEC-admission-by-client-certificate §8](SEC-admission-by-client-certificate.md) on
  a host offline for a fortnight; with 30 days such a host has ten days.

## Enforcement

Tests that cite this record with `Verifies: SEC-client-certificate-life-bounded, Q-7`:

- in `crates/fleet-server/src/config.rs`, that a `server.toml` with `[client_ca] validity_days = 91`
  fails the load, naming `[client_ca] validity_days` and 90, and that one with 90 loads (clause 1);
- in `crates/fleet-server/src/config.rs`, in a build with `post-quantum`, that the same holds for a
  `[client_ca]` that names its ML-DSA pair (clauses 1, 2);
- in `crates/fleet-server/src/ca.rs`, that a client CA built from a `[client_ca]` with
  `validity_days = 90` issues a classical client certificate that ends 90 days after it is issued
  (clauses 1, 3);
- in `crates/fleet-server/src/ca.rs`, in a build with `post-quantum`, that the same holds for an
  ML-DSA-65 client certificate (clauses 2, 3).
