# A fleet that enrols by token alone still needs a bootstrap CA

**Kind:** improvement.

**Observed.** On 2026-12-08, ticket 01 of `enrolment-by-token` puts `token_listen` in the
`[enrolment]` section of `server.toml`
([SEC-enrolment-by-token §1](../adr/SEC-enrolment-by-token.md)). That section requires
`bootstrap_ca_file`
([SEC-admission-by-client-certificate §17](../adr/SEC-admission-by-client-certificate.md)). So an
operator who enrols every host by token still has to make a bootstrap CA. The Agent plane then
trusts that CA in its handshake, though no host ever presents a certificate from it. On 2026-12-08
the human chose to keep `bootstrap_ca_file` required for now and to record this.

**Where.** `EnrolmentConfig` and its checks in `crates/fleet-server/src/config.rs`, the bootstrap
CA in `server_tls` in `crates/fleet-server/src/tls.rs` (the handshake's roots and `Issuers`), and
the bootstrap record in `crates/fleet-server/src/main.rs`. Making the key optional changes
SEC-admission-by-client-certificate §17 and needs a record of its own.
