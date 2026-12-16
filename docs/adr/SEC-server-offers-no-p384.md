# SEC-server-offers-no-p384: A TLS server of this project offers X25519MLKEM768, X25519 and P-256, and a client offers P-384 besides

- **Status:** 🟡 proposed
- **Date:** 2026-12-16
- **Deciders:** Markus Brigl
- **Applies to:** the clause this decision hands to SEC-post-quantum-hybrid: the key exchange groups of `hivevm_tls::provider()` and `hivevm_tls::server_builder()` in `crates/hivevm-tls/src/lib.rs`, every rustls server configuration of production code under `crates/`, the group tests in `crates/hivevm-tls/src/x25519_mlkem768.rs`, and the `rustls` version in `Cargo.lock` and `fuzz/Cargo.lock`
- **Supersedes:** [SEC-post-quantum-hybrid](SEC-post-quantum-hybrid.md)

## Context

[SEC-post-quantum-hybrid §11](SEC-post-quantum-hybrid.md) says that a server takes the first group
in the client's order that it supports, "as rustls does", and that a server that takes X25519 needs
no HelloRetryRequest. rustls 0.23.49 ended the first. Its server ranks the groups both sides list:
the hybrids, then P-384, then X25519 and P-256. The client's order decides only within a rank, and
no setting changes the rank.

Our provider lists P-384. With 0.23.49, a client that offers P-384 and no hybrid therefore gets
P-384 from our server, where it got X25519 before. Two tests of clause 11 fail with that release.

**What the rank costs.** A handshake in memory with rustls 0.23.49 on `ring`, with a P-256
certificate, no client certificate and no hybrid, gave this on 2026-12-16:

| The client offers | The server offers | Group | HelloRetryRequest | Server time, median |
|---|---|---|---|---|
| X25519, P-256, P-384 | X25519, P-256, P-384 | P-384 | yes | 0.96 ms |
| X25519, P-256, P-384 | X25519, P-256 | X25519 | no | 0.16 ms |
| P-384 | X25519, P-256 | none, refused | | |

- **Who pays.** A build of this project without `post-quantum`, and a foreign client without the
  hybrid that offers P-384. Go 1.23 is one, with its default groups. The release builds negotiate
  the hybrid among themselves, and so does Go from 1.24 with its defaults.
- **How often.** A rustls client remembers the group a server took, so only its first handshake
  costs the retry. Go 1.23 remembers none and never starts with a share of P-384, so each full
  handshake costs one.
- **A peer could choose the cost before.** With 0.23.48, a client that lists P-384 first makes the
  server compute it. The cost matters most where many peers connect at once, as the Agents of a
  lost instance do (**G-20**).

**Our client is not affected.** From 0.23.49 a rustls client sends shares for the first
post-quantum and the first classical group of its list. In our order these are the hybrid and
X25519, as clause 11 asks.

**The human's choices (2026-12-16).** The server shall not offer P-384. The human knows of no
client of the Agent plane or the Operator plane that may offer P-384 alone, and plans none.

This ADR changes one clause. Once a human accepts it, the record step restates
SEC-post-quantum-hybrid with the clauses below in place of its clause 11, keeping its identifier
and its clause numbers, and deletes this ADR. The vehicles of the normalization of 2026-12-12 were
folded in the same way.

## Decision

We will offer P-384 only as a client, so that a TLS server of this project takes X25519 or P-256
from a peer without the hybrid.

1. **The server's groups.** Every rustls server configuration of production code must be built by
   `hivevm_tls::server_builder()`. It must list X25519MLKEM768 with `post-quantum`, then X25519 and
   P-256, and no other group.
2. **The client's groups.** `hivevm_tls::provider()`, from which every client is built, must list
   X25519MLKEM768 with `post-quantum`, then X25519, P-256 and P-384. A client must send the hybrid
   share and the plain X25519 one, by rustls' hybrid component.
3. **What a server takes.** A peer that offers the hybrid gets it, wherever it stands in the peer's
   list. Any other peer gets X25519 or P-256, whichever it lists first. A peer that offers neither
   the hybrid nor one of these two is refused.
4. **No new group by an update.** An update of rustls must not add a group to either list.
5. **What stays of clause 11.**
   - A server that takes X25519 needs no HelloRetryRequest from a client that sends a share of it.
   - No configuration may choose a group, and no peer may be refused for lacking the hybrid.

**Out of scope:** every other clause of
[SEC-post-quantum-hybrid](SEC-post-quantum-hybrid.md), which binds as it reads; the curves of
certificates and their signatures, so an ECDSA P-384 certificate verifies as before.

## Latitude

None.

## Alternatives considered

- **Accept the rank of rustls.** Every group stays, nobody is refused, and no code changes. A client
  without the hybrid then costs the server six times the time and a retry, and gains nothing this
  project asks for.
- **P-384 only for a client that offers nothing else.** The listener would read the client's groups
  first and choose between two configurations. It refuses nobody and costs no other client
  anything. It adds a choice to every listener for a client nobody knows of.
- **Drop P-384 from the client too.** One list would serve both ends. A client would then no longer
  reach a server that takes P-384 alone, such as an operator's store or mirror, and would gain
  nothing: the server chooses.
- **Stay on rustls 0.23.48.** Nothing changes now. The fixes of later releases then stay out,
  any security fix among them.
- **A fork of rustls with the old order.** It keeps clause 11 to the letter. The project would
  maintain a TLS library.
- **Ask rustls for a setting.** It would allow the old order without a fork. Whether and when it
  comes is open, and this decision does not stand in its way.

## Sources / Prior art

- [Release notes of rustls 0.23.49](https://github.com/rustls/rustls/releases/tag/v%2F0.23.49) and
  [rustls #3507](https://github.com/rustls/rustls/pull/3507): the server's preference, and the
  client's key shares.
- rustls 0.23.49, read in its source: `NamedGroup::rank` in `src/msgs/enums.rs`, the choice in
  `src/server/hs.rs`, `PostQuantumAndClassical` in `src/client/client_conn.rs`, and the hybrid
  component in `src/client/tls13.rs`.
- Go 1.23.4 and 1.24.0, read in their source: `crypto/tls/defaults.go` for the default groups, and
  `crypto/tls/handshake_client.go` for the key shares.
- The measurement in the Context: 4 000 full handshakes a row in one process, a release build,
  rustls 0.23.49 and `ring` 0.17.14 on an Intel Core Ultra 7 265H. It times the server's calls
  alone, without a network. The program is not kept in the repository.

## Consequences

- Positive: the project can take rustls 0.23.49 and later releases.
- Positive: a peer without the hybrid gets X25519 without a retry, as before.
- Positive: no peer can make a server compute P-384 for a key exchange, so the cost of a handshake
  no longer depends on the order the peer lists.
- Negative: a client that offers P-384 alone can no longer connect to the Server or to a Gateway.
  The changelog must name it.
- Negative: the two ends list different groups, which a reader can take for a mistake. The code
  cites this decision at both lists.
- Follow-ups: a larger hybrid group, should a requirement ask for one.

## Enforcement

Tests in `hivevm-tls` carry `Verifies: SEC-post-quantum-hybrid` once the record is restated, and
the identifier of this ADR until then. They build the server with `server_builder()` and fail
unless:

- `server_builder()` and `provider()` list exactly the groups of clauses 1 and 2, with and without
  `post-quantum`;
- a client with the feature and a server without it negotiate X25519 without a HelloRetryRequest,
  and so do a client without it and a server with it (clauses 2, 3 and 5);
- a client that lists the hybrid last still gets it from a server with the feature (clause 3);
- a client that offers P-384 alone is refused (clause 3);
- a client reaches a server that offers P-384 alone (clause 2).

**Not mechanically decidable:** that production code builds no server configuration beside
`server_builder()` (clause 1). The review judges it; on 2026-12-16 only tests do.
