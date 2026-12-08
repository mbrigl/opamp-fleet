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
| Proxy | only the one [`[proxy]`](#proxy-through-an-http-proxy) names, by `CONNECT`; never one from the environment |
| Proof | the client certificate in the handshake; no credential is sent |
| First certificate | [enrolment](#enrolment-the-first-certificate) with a bootstrap certificate or an [enrolment token](#with-an-enrolment-token), approved by an operator |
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
host. It sends no `Authorization` header, but for the one request of an
[enrolment by token](#with-an-enrolment-token), which goes to the enrolment listener alone.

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
| `cert_file`, `key_file` | required, together, unless [`[enrolment]`](#with-an-enrolment-token) names a token | the identity an operator provides: a certificate the client CA issued, or a bootstrap certificate to enrol with |

**A certificate the Server issued wins.** The Client stores it in the state directory as
`client-cert.pem` and `client-key.pem` and prefers it to `[tls]`. Delete that pair to fall back to
`[tls]`.

## `[proxy]`: through an HTTP proxy

A host whose only way out is an HTTP proxy names it in `[proxy]`. Every connection the Client opens
off the host then goes through it as a `CONNECT` tunnel: OpAMP on both transports, enrolment,
the probe of an offered endpoint, package downloads, the floors, its own telemetry, and a
Gateway's upstream and fetches. TLS 1.3 and the client certificate run end to end inside the
tunnel, so the proxy sees only which host and port the Client connects to.

```toml
[proxy]
url = "http://proxy.corp.example:3128"
no_proxy = ["gw.corp.example", "10.0.0.0/8"]   # a Gateway and a receiver on the local network
```

| Key | Default | Meaning |
|---|---|---|
| `url` | required in the section | `http://<host>:<port>`. The port is explicit. `https://`, `socks5://`, user information, a path, a query or a fragment fails the start, naming `[proxy] url`. |
| `no_proxy` | `[]` | the hosts the Client connects to directly. Needs `url`. |
| `username`, `password_file` | unset | Basic to a proxy on the loopback, together. The password is the file's first line. |

- **Without the section the Client connects directly.** It never takes a proxy from
  `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY` or `NO_PROXY`, in either case, nor from the platform's
  settings, nor from the Server. An offered `proxy` is refused and reported by name.
- **The loopback never goes through the proxy.** A host that is an IP literal in `127.0.0.0/8`
  or `::1` is reached directly. Plaintext `ws://` and `http://` stay on the loopback, so nothing
  plaintext reaches the proxy. A host name, `localhost` included, goes through the proxy unless
  the list names it.
- **Only a `200` opens the tunnel.** Any other answer fails the attempt, which waits the next
  backoff step. A `407` says the proxy demands credentials, or refused the ones it was sent.
- **A proxy that intercepts TLS fails the handshake.** It cannot present a chain the Client trusts.
  No setting makes the Client trust it; exempt the Server from the interception instead.
- A change to `[proxy]` takes effect at the next start.

### The no-proxy list

Each entry is one of four forms. The Client matches the host as the URL writes it, and resolves no
name to decide.

| Entry | Matches | Does not match |
|---|---|---|
| `gw.corp.example`, a host name | `gw.corp.example`, in any case | `a.gw.corp.example` |
| `.corp.example`, a suffix with its dot | `gw.corp.example`, `a.b.corp.example` | `corp.example` |
| `192.0.2.7` or `fd00::1`, an address without brackets | a host written as that address | a name that resolves to it |
| `10.0.0.0/8` or `fd00::/8`, a network | a host written as an address inside it | a name that resolves inside it |

An entry that is empty, carries a port, brackets, `*` or a trailing dot, holds a character outside
ASCII, has a prefix length out of range, or sets bits past its prefix fails the start, naming the
entry. Write a name outside ASCII in its `xn--` form.

A Client behind a Gateway on the same network goes through the proxy to reach it, unless the list
names the Gateway. Name it as the Client's `endpoint` writes it: `gw.corp.example` above, or its
network when the endpoint is an address.

### A proxy that demands authentication

The Client sends Basic, and only to a proxy on the loopback, `127.0.0.0/8` or `::1`: a credential
over `http://` to any other host would cross the network in plaintext.

```toml
[proxy]
url = "http://127.0.0.1:3128"
username = "fleet"
password_file = "/etc/opamp-fleet/proxy-password"   # readable by the Client's account alone
```

- `username` with a proxy on any other host fails the start, naming `[proxy] username` and the
  loopback rule.
- `username` without `password_file`, or the reverse, fails the start, naming the missing key. A
  `password` in the file fails it, naming `password_file`.
- The running Client reads the password once at start into memory locked against swap. It never
  logs the password or the header, and the configuration it reports holds neither.
- The start fails, naming `[proxy] password_file`, when the file is missing, a link, more than
  4 KiB, not UTF-8, or has an empty first line. `service install` and the other steps that run as
  root or an Administrator never read it.

**A remote proxy that demands authentication**, Basic, NTLM or Kerberos, is reached through a relay
on the host's loopback, such as [Cntlm](https://cntlm.sourceforge.net/) or
[Px](https://github.com/genotrance/px). The relay authenticates upstream with the host's
credentials, and the Client talks to it without any, or with Basic:

```toml
[proxy]
url = "http://127.0.0.1:3128"   # Cntlm or Px, which forwards to proxy.corp.example
```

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

### With an enrolment token

A host can enrol with an enrolment token instead of a bootstrap certificate: one line,
`ofe1.<id>.<secret>`, in a file. An operator issues it in the Server's Enrolments tab
([Enrolment tokens](server.md#enrolment-tokens)). It is permission to ask, never admission: the
operator still approves the host's request by its key fingerprint.

```toml
endpoint = "wss://fleet.example.com:4320/v1/opamp"

[tls]
ca_file = "server-ca.pem"

[enrolment]
token_file = "/var/lib/opamp-fleet/state/enrolment-token"
endpoint = "wss://fleet.example.com:4322/v1/opamp"
```

| Key | Default | Meaning |
|---|---|---|
| `token_file` | required in the section | the file whose first line is the token |
| `endpoint` | required in the section | the Server's enrolment listener, its `[enrolment] token_listen`. `wss://` or `https://`; plaintext only to `127.0.0.1` or `::1`, as for the top-level `endpoint`. |

1. While the Client holds no certificate the Server issued, it reads the token at start, once.
2. It sends its request to `[enrolment] endpoint` with the token as `Authorization: Bearer`. It
   presents no certificate there. The token goes to no other address, and only on this request.
3. The operator approves the request, which the queue lists under the token's id and subject.
4. The certificate arrives on that connection. The Client proves it by connecting to its
   `endpoint`, the Agent plane, and stores it.
5. Once connected with it, the Client deletes the token file. It logs a warning naming a file it
   cannot delete, and runs on.

**The Client refuses to start**:

- on a token file over 256 bytes, naming the file;
- on Linux and macOS, on a token file owned by another account than the Client's, or open to group
  or others (`chmod 600` it), naming the file;
- on Windows, on a token file whose DACL lets anyone but the Client's account, SYSTEM and the
  Administrators read or change it, naming the file and whom it is open to. The copy
  `service install` writes into the state directory passes;
- on `token_file` beside `[tls] cert_file` and `key_file`, naming the keys: enrol one way;
- on a plaintext enrolment endpoint off the loopback, naming `[enrolment] endpoint`.

The token never stands in a log line, the audit record or the configuration the Client reports.
Over `https://` the request goes alone at every poll, as with a bootstrap certificate. A host behind
a Gateway cannot enrol by token: a Gateway admits no peer without a certificate.

[`service install --enrolment-token-file`](client-install.md#enrolling-with-a-token) writes the
section and copies the token into the state directory.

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
