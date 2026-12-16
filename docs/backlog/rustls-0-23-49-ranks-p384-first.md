# rustls 0.23.49 takes P-384 before X25519 on a server

**Kind:** decision.

**Observed.** On 2026-12-15, CI of #325, which takes rustls from 0.23.48 to 0.23.49, failed in
`a_classical_client_and_a_server_with_the_feature_negotiate_x25519` and
`a_client_with_the_feature_and_a_classical_server_negotiate_x25519_without_a_retry`
(`crates/hivevm-tls/src/x25519_mlkem768.rs`). Both negotiated `secp384r1` instead of X25519.

**Where.** rustls 0.23.49, `src/server/hs.rs` and `NamedGroup::rank` in `src/msgs/enums.rs`: the
server takes the group of the best rank, with the hybrid groups first, then P-384, then X25519 and
P-256. It reads neither the client's order nor that of `kx_groups`, and no setting changes the
rank. A client sends no P-384 share, so a handshake without the hybrid costs a HelloRetryRequest.
[SEC-post-quantum-hybrid §11](../adr/SEC-post-quantum-hybrid.md) says that a server takes the first
group in the client's order, and that a server that takes X25519 needs no HelloRetryRequest. A
hybrid handshake does not change.

**Open.** Stay on 0.23.48, or accept the rank by a successor of that ADR, or ask rustls for a way to
set it.
