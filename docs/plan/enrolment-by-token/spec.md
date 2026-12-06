# Spec: Enrolment by token, and the bound on a client certificate's life

## Problem

An operator who provisions hosts with automation, such as cloud-init, an MDM or Ansible, has to
deliver a `bootstrap.p12` and its password to every new host. Such tools pass a string in a file
most easily. A PKCS#12 file with a password is the awkward part of every rollout.

The specification now also asks that a client certificate end within 90 days (Q-7). The Server
accepts any `[client_ca] validity_days` above zero, so an operator can issue certificates that live
for years without noticing.

## Solution

An operator issues an enrolment token on the Operator plane, for a rollout of one or more hosts,
with the subject values those hosts take. The provisioning tool writes the token to a file on each
host. The Client asks for enrolment with it on the Server's enrolment listener, over TLS without a
certificate. Its request waits in the same queue as a request by bootstrap certificate. The
operator approves it by its key's fingerprint, and the host then connects with its own client
certificate. A token never admits a host by itself.

The Server refuses a client certificate life above 90 days at startup, naming the setting.

## Existing behaviour

- A host enrols only with a bootstrap certificate in the handshake of the Agent plane. That stays
  as it is, and its tests stay green unchanged: the enrolment tests of the Server, the Client's
  enrolment end-to-end tests, and the Gateway's enrolment end-to-end tests.
- The Agent plane requires a client certificate in every handshake. That stays: the mutual-TLS
  tests of the Server pin it, and no ticket may change them.
- The pending queue, the window, approval, rejection and the rejected keys keep their behaviour for
  requests by bootstrap certificate. A pending request gains a second kind of requester.
- `[client_ca] validity_days` above 90 starts today. Ticket 06 refuses it, which breaks a
  `server.toml` that names more. The upgrade notes and the changelog say so.
- No stored data moves. Token records are new; a Server without tokens reads its records as
  before.

## Goals served

- G-17 — the Agent is identified by a certificate issued to its host after an approved enrolment.
- Q-1 — the Agent plane keeps admitting only by client certificate. The enrolment listener is the
  one exception the specification allows, and only for a certificate request.
- Q-2 — the enrolment listener bounds what an unauthenticated peer sends, and its request head is
  fuzzed.
- Q-7 — a client certificate ends within 90 days.

## User stories

1. As an operator, I want to issue an enrolment token for a rollout, with the subject values of the
   hosts it enrols, so that my provisioning tool writes one string instead of a PKCS#12 file.
2. As an operator, I want a token to end on its own and serve a bounded number of hosts, so that a
   leaked token is good for little and not for long.
3. As an operator, I want to see every token with its end and how many hosts it has filed, and to
   delete one at once, so that I stay in control of the ways into the fleet.
4. As an operator, I want every host that asks with a token to wait for my approval, so that a
   stolen token enrols nobody unseen.
5. As an operator, I want a request by token to show in the queue like one by bootstrap
   certificate, naming the token, so that I approve both the same way.
6. As a provisioning engineer, I want `service install` to take a token file and the enrolment
   endpoint, so that an unattended install enrols with a token.
7. As a host's administrator, I want the token file removed once the host holds its certificate, so
   that no secret stays on the host for longer than it serves.
8. As a security officer, I want the Agent plane to keep refusing every peer without a client
   certificate, so that the token path cannot weaken admission to the fleet.
9. As a security officer, I want the Server to keep only a hash of each token and never log one, so
   that its records and logs give no token away.
10. As an operator running several Server instances, I want every instance to admit the same tokens
    and never file more hosts for a token than it allows.
11. As an operator, I want the Server to refuse a client certificate life above 90 days, so that no
    setting makes host certificates long-lived by mistake.

## Implementation decisions

- The decision is the proposed record SEC-enrolment-by-token; each ticket implements its clauses.
  Nothing is implemented before the human has reviewed it.
- The Server gains enrolment tokens as a record of their own beside the bootstrap certificates, with
  a filesystem and a PostgreSQL adapter behind the state-store contract.
- The pending request's requester becomes one of two kinds: a bootstrap certificate, or a token by
  its id. The queue, the REST listing, the UI and the audit entry name either.
- The enrolment listener is a third listener in the instance that opens the Agent plane. It shares
  the Agent plane's server certificate, its admission throttle and its enrolment handling, and it
  differs only in admitting by a bearer token instead of a certificate.
- The Client gains an `[enrolment]` section with the token file and the enrolment endpoint. Its
  enrolment step chooses the token or the bootstrap identity, never both.
- The bound on `validity_days` is a startup refusal, as Q-1's refusals are. How it is decided needs
  the human's word: an amendment of the record that chose the default, or a new one (ticket 06).

## Testing decisions

- Server behaviour is tested through its listeners and REST API, as the enrolment and REST tests of
  the Server do today. A test client sends OpAMP with an `Authorization` header to the enrolment
  listener.
- The Client's path is tested end to end with a real Server, as the Client's enrolment end-to-end
  tests do for a bootstrap certificate.
- The PostgreSQL store is tested by the store contract tests and the several-instances tests.
- The enrolment listener's request head gets a fuzz target beside the existing ones.
- Each test cites the clause of SEC-enrolment-by-token or the criterion it verifies.

## Out of scope

- Enrolment by token through a Gateway; a Gateway still admits no peer without a certificate.
- A token that replaces the operator's approval.
- Retiring the bootstrap certificate.
- Correcting the "fortnight offline" sentence in SEC-admission-by-client-certificate §8; it stays
  in the backlog for the human.

## ADR impact

- Proposed: SEC-enrolment-by-token. The human reviews it before ticket 01 starts.
- Bound by: SEC-admission-by-client-certificate, SEC-bootstrap-certificates-and-enrolment,
  SRV-instance-opens-chosen-planes, SRV-state-stores-contract-pair, SEC-append-only-audit-record,
  SEC-tls13-bounded-input-capped-waits, CLT-modes-and-gateway, and the `NUC-` records the sensor
  lists for the paths each ticket names.
- The specification change of Strategy, Threats and Q-7 on this branch is the human's to land; it
  names the records whose basis it moves.
- Ticket 06 needs a record of how the Server holds the bound on `validity_days`, or the human's
  word that an amendment of SEC-admission-by-client-certificate carries it.
