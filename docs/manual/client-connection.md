# Connecting and enrolment

[← The Client](client.md) · [User Manual](README.md)

How the Client reaches the Server, proves who it is, gets its first certificate, and takes the
settings the Server offers. Why it proves itself by a certificate is under
[Why a client certificate](client-identity.md).

## At a glance

| | |
|---|---|
| Transports | `wss://`: changes arrive within a second. `https://`: polled every `poll_interval_secs`, default 30 s. |
| TLS | 1.3 on every connection off the host |
| Plaintext | `ws://` and `http://` only to the IP literals `127.0.0.1` and `::1` |
| Proof | the client certificate in the handshake; no credential is sent |
| First certificate | [enrolment](#enrolment-the-first-certificate) with a bootstrap certificate, approved by an operator |
| Renewal | automatic, two thirds into the certificate's validity |
| Expiry warning | at start and hourly, once less than a sixth of the validity is left |
| Reconnect | capped exponential backoff; a wait the Server names is cut to five minutes |
| Offered settings | proved by connecting before the switch; stored in `connection-settings.pb` |

![A Client talking to the Server directly: the handshake with the host certificate, a report and its reply, push and heartbeat over WebSocket, polling over plain HTTP, a package download, and a revocation closing the session](../images/communication-direct.png)

## Transport and TLS

- **Choose a transport.** `wss://` holds one connection and receives changes at once. `https://`
  suits a host that cannot hold a long-lived connection. Both carry the same messages, and the
  Server accepts both at once.
- **TLS 1.3 only.** A peer that speaks only TLS 1.2 is unreachable.
- **Post-quantum key exchange first.** A Client built with the `post-quantum` feature, as every
  release artifact is, offers the hybrid X25519MLKEM768 first, ML-KEM-768 beside X25519, on every
  connection it opens. A Server that has it takes it, and the connection stays confidential against
  a later quantum computer. A Server without it takes X25519 instead, without an extra round trip;
  one that speaks only P-256 or P-384 costs one, as before. Nothing is configured. A firewall or
  proxy that cannot read a ClientHello split over several packets breaks such a connection; a
  Client built without the feature avoids it.
- **Plaintext on the loopback alone.** A host name is never the loopback, `localhost` included,
  and neither is a private address. Any other plaintext endpoint fails the start, naming it.

## Admission

The Client presents its certificate on both transports, to its Server's own origin and to no other
host. It sends no `Authorization` header.

| Answer | Means | The Client |
|---|---|---|
| `401` after the handshake | the certificate is refused: revoked, or a bootstrap certificate where an issued one is needed | logs `admission failed` and retries with backoff; a fix on either side needs no restart |
| `429` | the Server throttles this address after repeated failed admissions | backs off; fix the certificate and it ends by itself |
| `503` while enrolling | the enrolment window is closed | retries with backoff; it does not count toward the throttle |

**Reconnecting.** A dropped connection is retried with capped exponential backoff. The Client
honours the Server's `UNAVAILABLE` hints and `Retry-After`. It waits at most five minutes, whatever
the Server or a Gateway names, and never less than the next backoff step.

## `[tls]`: trust and identity

```toml
[tls]
ca_file = "ca.pem"             # trust: replaces the built-in roots
cert_file = "client.pem"       # identity: what this Client presents
key_file = "client-key.pem"
```

| Key | Default | Meaning |
|---|---|---|
| `ca_file` | the built-in web PKI roots on `wss://`, the system's store on `https://` | the CA of a private Server certificate. It replaces the default trust. Trust is this file's, never the Server's. |
| `cert_file`, `key_file` | required, together | the identity an operator provides: a certificate the client CA issued, or a bootstrap certificate to enrol with |

**A certificate the Server issued wins.** The Client stores it in the state directory as
`client-cert.pem` and `client-key.pem` and prefers it to `[tls]`. Delete that pair to fall back to
`[tls]`.

## Enrolment: the first certificate

A fresh host gets a bootstrap certificate and key: two PEM files, or one `bootstrap.p12` under a
password. The Server issues them on an operator's request
([Bootstrap certificates](server.md#bootstrap-certificates-issued-by-the-server)), from the CA its
`[enrolment] bootstrap_ca_file` names.

- The [questionnaire](client-install.md#the-questionnaire---interactive-and-service-config) enrols
  with the pair where it lies, before registering the service.
- A file written by hand names the pair as `cert_file` and `key_file`. The service enrols at start.
  A `bootstrap.p12` cannot be named there.

**Directly, over `wss://`:**

```mermaid
sequenceDiagram
    autonumber
    actor Op as Operator
    participant C as Client (new host)
    participant S as Server
    Op->>S: open the enrolment window
    C->>S: connect with the bootstrap certificate (503 while the window is closed)
    C->>S: first report
    S-->>C: first answer: the Server signs certificates
    C->>C: make a key, write the pending files, log key_fingerprint
    C->>S: report with the certificate request and bootstrap proof
    Op->>S: approve the request whose id is the fingerprint
    S-->>C: connection settings offer with the certificate
    C->>S: connect with the issued certificate
    C->>C: store client-cert.pem, client-key.pem
```

| Step | What happens |
|---|---|
| 1 | An operator opens the window ([Enrolment](server.md#enrolment-a-new-host-approved-by-an-operator)). |
| 2 | The Client connects with the bootstrap certificate. A closed window answers `503`, which the Client retries with its backoff. It does not count toward the Server's admission throttle. |
| 3 | The Client sends its first report. |
| 4 | The Server's first answer says it signs certificates. |
| 5 | The Client makes a key that never leaves the host, keeps it as `client-key.pending.pem`, and logs its SHA-256 as `key_fingerprint`. |
| 6 | It sends the certificate request. A signature with the bootstrap key proves the bootstrap certificate, and the Server files the request under it. |
| 7 | The operator approves the pending request whose `id` is that fingerprint. Until then the Client waits for an offer. |
| 8 | The certificate arrives in a connection settings offer. |
| 9 | The Client proves the certificate by connecting with it. |
| 10 | It stores the pair in its state directory and uses it from then on. |

```text
INFO certificate request generated; an enrolling host waits for an operator's approval key_fingerprint=3f9a…
```

**Over `https://`, and through a Gateway,** the request goes alone, before the Server's first
answer, and again at every poll. A host behind a Gateway enrols this way only. The Gateway relays
its request and nothing else
([Enrolment through a Gateway](client-gateway.md#enrolment-through-a-gateway)):

```mermaid
sequenceDiagram
    autonumber
    participant C as Client (https://)
    participant G as Gateway
    participant S as Server
    actor Op as Operator
    loop every poll until the certificate arrives
        C->>G: plain-HTTP report with only the request and proof
        G->>G: does the proof name the handshake certificate? else 403
        G->>S: relay the request
        S-->>G: a reply without a certificate (Unavailable outside the window)
        G-->>C: the same reply
    end
    Op->>S: approve
    C->>G: next poll
    G->>S: relay
    S-->>G: connection settings offer with the certificate
    G-->>C: the same offer
    C->>G: report as a member under its own instance_uid
```

| Step | What happens |
|---|---|
| 1 | At every poll the Client sends a report that carries only its request and the bootstrap proof. |
| 2 | The Gateway checks that the proof embeds the certificate of the handshake. Otherwise it answers `403` and logs it. |
| 3 | The Gateway relays the request. The Server checks the proof's signature and files the request; its queue names the Gateway's host. |
| 4–5 | Without approval the reply carries no certificate. Outside the window it is `Unavailable`, which the Client waits out. |
| 6 | The operator approves the request. |
| 7–10 | The next poll is relayed, and the offer with the certificate returns the same way. |
| 11 | The host reports through the Gateway as a member, under its own `instance_uid`. |

**Rules of the request:**

- Until the request is answered, the Client keeps `client-key.pending.pem` and
  `client-csr.pending.pem` and sends the same request again.
- **A rejected request stays rejected for its key**, in every later window too. Delete both
  pending files for a fresh request with a new key.
- The private key is written `0600`. On Windows the state directory's ACL protects it.

![A host enrolling directly: the operator opens the window, the host sends the same request with its bootstrap proof until the operator approves it, and the certificate arrives in a connection settings offer](../images/enrolment-direct.png)

## Renewal and expiry

- **Renewal.** Two thirds into its validity, the issued certificate is renewed the same way, with
  no window and no operator. Through a Gateway the request carries a renewal proof, which this
  Client always sends.
- **Expiry warning.** With less than a sixth of its validity left, the Client warns at start and
  once an hour. The warning names the certificate's role, its end and the time left.
- For an issued certificate the warning means renewal has failed since it fell due. Check the
  Server's signer and the request in its queue.
- The same warning covers a certificate from `[tls]` and a Gateway's, which nothing renews.
- `opamp_fleet.certificate.remaining` measures the same
  ([telemetry](client-logging-audit.md#its-own-telemetry)).

## Server-offered connection settings

The Server may offer a heartbeat interval, an endpoint, or a certificate. The Client **connects
with the offer first**, stores it, and only then switches, across transports where needed.

| Offer | The Client |
|---|---|
| a valid one | applies it and stores it in `state_dir/connection-settings.pb` |
| one that fails verification | keeps the current settings and reports the failure |
| a `ws://` or `http://` endpoint, loopback too | refuses it without connecting and reports `FAILED` naming it |
| `tls`, `proxy` or `headers` fields | applies the rest and reports `FAILED`, naming the dropped fields; headers by key, never by value |
| a `certificate` | how an issued certificate arrives |

- **Stored settings win over the file.** `connection-settings.pb` overrides `endpoint` and the
  intervals in `supervisor.toml`. Delete it to return to the file.
- A stored plaintext endpoint that `supervisor.toml` does not name is not applied at start. The
  Client uses the configured one and warns, naming both.
- An `Authorization` header stored in `connection-settings.pb` is dropped when the file loads. One
  log line names the header keys, and the file is rewritten without it.
- Protocol details: [`docs/CONFORMANCE.md`](../CONFORMANCE.md).

## A leftover `[auth]`

The Client has no credential to configure. A `supervisor.toml` may still hold an `[auth]` section.
The Client ignores it, sends nothing from it, masks its values, and says so once at start:

```text
WARN [auth] is ignored: the Server admits this Client by its client certificate alone, and nothing from the section is sent — it can be deleted from the file config=/var/lib/opamp-fleet/supervisor.toml
```

- It is not refused, because a Client the Server updates starts with the file it has.
- Delete the section when convenient.
- A Server that still demands a credential answers `401`. Upgrade the Server first
  ([Admission by certificate alone](server.md#upgrading-to-admission-by-certificate-alone)).
