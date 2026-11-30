# Connecting and enrolment

[← The Client](client.md) · [User Manual](README.md)

How the Client reaches the Server, proves who it is, gets its first certificate, and takes the
settings the Server offers.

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

```mermaid
---
config:
  look: handDrawn
---
sequenceDiagram
    autonumber
    actor Op as Operator
    participant C as Client (new host)
    participant S as Server
    Op->>S: open the enrolment window
    C->>C: make a key, log its fingerprint
    loop until the request is answered
        C->>S: certificate request + bootstrap proof
        S-->>C: pending (503 while the window is closed)
    end
    Op->>S: approve the request whose id is the fingerprint
    S-->>C: connection settings offer with the certificate
    C->>S: connect with the issued certificate
    C->>C: store client-cert.pem, client-key.pem
```

| Step | What happens |
|---|---|
| 1 | An operator opens the window ([Enrolment](server.md#enrolment-a-new-host-approved-by-an-operator)). |
| 2 | The Client connects with the bootstrap certificate and makes a key that never leaves the host. |
| 3 | It sends a certificate request once the Server's first answer says it signs certificates. A signature with the bootstrap key proves the bootstrap certificate. |
| 4 | It logs `key_fingerprint=…`, the SHA-256 of the key. |
| 5 | The operator approves the pending request whose `id` is that fingerprint. |
| 6 | The certificate arrives in a connection settings offer. The Client connects with it, stores it, and uses it from then on. |

```text
INFO certificate request generated; an enrolling host waits for an operator's approval key_fingerprint=3f9a…
```

**Through a Gateway** the host polls over `https://`. The Gateway relays its request and nothing
else ([Enrolment through a Gateway](client-gateway.md#enrolment-through-a-gateway)):

```mermaid
---
config:
  look: handDrawn
---
sequenceDiagram
    autonumber
    participant C as Client (https://)
    participant G as Gateway
    participant S as Server
    actor Op as Operator
    loop every poll until approved
        C->>G: plain-HTTP report with the request and proof
        G->>G: proof names the handshake certificate? else 403
        G->>S: relay the request
        S-->>G: pending, or Unavailable outside the window
        G-->>C: the same answer
    end
    Op->>S: approve
    C->>G: next poll
    G->>S: relay
    S-->>G: the issued certificate
    G-->>C: the issued certificate
    C->>G: report as a member under its own instance_uid
```

| Direct | Through a Gateway |
|---|---|
| `wss://` or `https://` | `https://` only, while the host holds no issued certificate |
| over `wss://` the request follows the first answer | over `https://` the request goes alone, at every poll |
| — | the Gateway checks that the proof names the handshake certificate; the Server checks the signature |
| — | the queue shows the Gateway's host as the request's origin |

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
