# Why a client certificate

[← The Client](client.md) · [User Manual](README.md)

This page explains why the fleet admits a Client by a client certificate, why that certificate is
short-lived and renewed, and why no credential or token stands in for it. It decides nothing. The
[specification](../SPECIFICATION.md) states what the fleet must do: Strategy *Security before
convenience*, G-17, Q-1 and Q-7.
How a Client connects, enrols and renews is under [Connecting and enrolment](client-connection.md).

## TLS alone authenticates the Server

A TLS handshake in which only the Server presents a certificate proves to the Client that it
reached the right Server, and it encrypts the connection. It tells the Server nothing about who
connected.

Without a second proof, anyone who reaches the Agent plane could:

- connect as an Agent and receive the Configurations it is aimed at, with the endpoints and
  Server-side parameters they hold;
- download the Packages released to it;
- report false health, descriptions and effective configurations, and so falsify the Server's
  picture of the fleet.

The fleet manager puts configuration and software onto every host it reaches. So the Server must
know which peer it is talking to, and TLS needs a client proof beside it. The fleet makes that
proof a client certificate in the same handshake: mutual TLS.

## Why a certificate, and not a credential or a token

OpAMP leaves the client proof open. Other clients send static headers, Basic credentials or a
bearer token. Two forms of such a secret are possible, and the fleet uses neither.

**One credential for the whole fleet** proves only that a peer belongs to the fleet:

- It cannot say which host a peer is, so the Server cannot shut one host out alone.
- Every host keeps it in clear. Whoever takes one host holds the credential of every host.
- Replacing it means touching every host at once.
- Behind a Gateway, every Agent presents the same value, so nothing tells them apart.

**A token per host** identifies the host, as a certificate does, but it is still a secret that
travels:

| | Token per host | Client certificate |
|---|---|---|
| Says which host a peer is | yes | yes |
| What crosses the network | the secret itself, on every request | a proof that the host holds the key; the key stays on the host |
| Who else can read it on the way | every proxy or log that sees the HTTP request | nobody |
| What the Server keeps | a hash of each token, which it must protect | public data only |
| End, renewal, revocation | to be built | part of X.509, and built |
| First delivery to a host | a secret per host, delivered to it | a bootstrap certificate and an operator's approval of the key's fingerprint |

The Server never makes the private key of a client certificate. The Client makes it on the host
and sends only a certificate request. The one key the Server makes is the bootstrap key, and it is
good only to ask for enrolment.

**An enrolment token is not a credential of the fleet.** A host may ask for its first certificate
with one ([With an enrolment token](client-connection.md#with-an-enrolment-token)). The token goes
to the enrolment listener alone, which files a certificate request and nothing else. It admits
nothing: an operator approves the host by its key fingerprint, and from then on the host presents
its certificate and deletes the token. A token serves a bounded number of hosts and ends within 90
days. The Server keeps only its hash.

**Where a token is simpler.** A third-party OpAMP client, such as a Collector's `opampextension`,
can send a bearer token with a stock extension. A load balancer that terminates TLS can forward a
token but not the Client's handshake. In this fleet, a Collector reports to its Supervisor's
Supervisor Endpoint on the host, and the Client presents the certificate upstream. A load balancer
in front of the Agent plane passes the TLS connection through
([Several instances](server.md#several-instances)).

## Why the certificate is short-lived and renewed

A client certificate lives 30 days by default (`[client_ca] validity_days`), and at most 90.
At two thirds of its life the Client makes a new key on the host and asks for a successor over
its current certificate. No operator takes part. Each renewal replaces the key, not only the
certificate.

This buys three things:

- **An old copy of a key opens nothing.** A key can leave a host without anyone noticing: in a
  backup, a virtual-machine image, a disk taken out of service. A copy that is not used before its
  certificate ends opens nothing, even if nobody revokes it. A copy used while its certificate is
  still valid can renew like the host itself; only a revocation stops that.
- **The renewal path is exercised all the time.** A certificate that lives for years ends on a day
  nobody remembers how to renew it. One that lives for weeks shows a broken renewal on the first
  host that misses it. The Client reports the time each certificate has left as
  `opamp_fleet.certificate.remaining`
  ([Logs, audit and telemetry](client-logging-audit.md#its-own-telemetry)).
- **A revocation has an end.** A revoked certificate is renewed no more. Once it and every
  certificate renewed from it have ended, the Server drops the entry, within one certificate life
  instead of years.

**What renewal does not do.** An attacker who controls a host keeps controlling it and receives
every new key it makes. Against a host that is compromised now, revoke its certificate
([Living with the certificates](setup.md#6-living-with-the-certificates)) and rebuild the host.

**What it costs.** A host renews only once two thirds of its certificate's life have passed. A
host that goes offline just before that has a third of the life left, and if it stays away longer,
its certificate ends and it must enrol again. Choose `validity_days` at least three times the
longest time a host may be away. At 90 days, the most it may be, a host may be away for 30 days.
