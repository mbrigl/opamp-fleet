# rustls 0.23.49 takes P-384 before X25519 on a server

**Kind:** decision.

**Observed.** On 2026-12-15, CI of #325, which takes rustls from 0.23.48 to 0.23.49, failed in
`a_classical_client_and_a_server_with_the_feature_negotiate_x25519` and
`a_client_with_the_feature_and_a_classical_server_negotiate_x25519_without_a_retry`
(`crates/hivevm-tls/src/x25519_mlkem768.rs`). Both negotiated `secp384r1` instead of X25519.

**Where.** rustls 0.23.49, `src/server/hs.rs` and `NamedGroup::rank` in `src/msgs/enums.rs`: of the
groups both sides list, the server takes the one of the best rank, with the hybrid groups first,
then P-384, then X25519 and P-256. The client's order decides only within a rank. The order of
`kx_groups` is not read, and no setting changes the rank.

- A rustls client sends no P-384 share in its first handshake with a server. Where it offers P-384
  and the two share no hybrid, that handshake costs a HelloRetryRequest. The client then remembers
  the group, so a later one costs none.
- A hybrid handshake does not change. A client that offers no P-384 still gets X25519 or P-256.

[SEC-post-quantum-hybrid §11](../adr/SEC-post-quantum-hybrid.md) says that a server takes the first
group in the client's order, and that a server that takes X25519 needs no HelloRetryRequest.

**Open.** Stay on 0.23.48, or accept the rank by a successor of that ADR, or ask rustls for a way to
set it.
