# Enrolment and admission paths for more kinds of deployment, without a shared secret

**Kind:** idea.

**Observed.** On 2026-12-09 the human compared how other fleet managers enrol a host and connect
it to their server, and asked for this entry. The human wants several paths, so that more kinds of
deployment fit, and none of them may weaken the security the fleet has today.

What the others do, as their documentation says on 2026-12-09:

| Product | Enrolment | Credential in use | A host revoked alone |
|---|---|---|---|
| Datadog Agent | none; the organisation's API key in `datadog.yaml` | the same API key on every request | no: rotating the key touches every host |
| Bindplane | none; the project's secret key from the install command | `Authorization: Secret-Key <key>`; mTLS optional in its own Collector | no: the secret belongs to the project |
| Elastic Agent (Fleet) | an enrolment token for the first contact; nobody approves | a Fleet Server API key per agent; mTLS optional (`client_authentication`) | yes, by its API key |
| Elastic, a Collector over OpAMP | none; the enrolment key in the extension's header | `Authorization: ApiKey <enrolment key>` | no |

Today this fleet enrols by a bootstrap certificate or an enrolment token. An operator approves each
host by its key's fingerprint. From then on the host presents a certificate of its own on every
connection, renews it, and the Server can revoke it alone
([SEC-admission-bootstrap-ca-optional](../adr/SEC-admission-bootstrap-ca-optional.md),
[SEC-bootstrap-certificates-and-enrolment](../adr/SEC-bootstrap-certificates-and-enrolment.md),
[SEC-enrolment-by-token](../adr/SEC-enrolment-by-token.md)). Three kinds of deployment do not fit
that well:

- **Many hosts at once**, such as an autoscaling group, a golden image or a Kubernetes DaemonSet.
  The manual approval of each fingerprint does not scale there.
- **A third-party OpAMP agent**, such as a stock Collector with its `opampextension` or the
  `opampsupervisor`, connecting without this project's Client. It knows no enrolment.
- **A load balancer that terminates TLS** in front of the Agent plane. It cannot forward the
  Client's handshake.

**What every new path keeps.** The candidates below are judged against this floor:

- Each host or agent ends with a credential of its own, never one the fleet or a project shares.
- The Server can revoke one host alone, and a Gateway refuses what the Server revoked.
- The private key, or the secret, is made on the host and never crosses the network in clear.
- A secret that opens enrolment only lets a host ask; it is never admission.
- An operator chooses each path explicitly and per scope. No path is on by default.
- Every decision of a path is written to the audit record.

**Candidates.** Each would need its own ADR, and most supersede a clause of the records above.

1. **Approval by policy instead of by hand.** An enrolment token may carry rules under which the
   Server approves a request on its own: a count, an end, a source network, labels it sets. The
   host still makes its key and gets a certificate. This is Elastic's flow with a certificate in
   place of an API key, and it covers autoscaling and golden images. The risk is a leaked token
   while it lasts, and the count and the end bound it.
2. **Approval by attestation.** The Server approves a request that carries a proof the platform
   signs: a cloud instance identity document (AWS, Azure, GCP) or a Kubernetes service-account
   token. A TPM quote is a later step. No secret is copied into an image at all.
3. **Certificates for third-party agents.** The operator tool issues a client certificate from the
   fleet's client CA for a stock Collector, from a request made on that host. The extension
   presents it through its standard `tls` settings (`cert_file`, `key_file`), so the agent
   connects to the Agent plane directly over mTLS. Renewal is the operator's or a script's job,
   since a stock agent has no renewal of its own.
4. **Enrolment by a standard protocol.** The Server's enrolment listener speaks EST (RFC 7030) or
   ACME as well, so an existing device-management tool or PKI agent can enrol a host.
5. **A certificate from the customer's PKI.** The Server admits a certificate an enterprise CA
   issued, mapped to a host by a rule on its subject. Revocation then also reads that CA's list.
6. **A trusted TLS-terminating load balancer.** The balancer passes the verified client
   certificate on in a header, over mTLS to the Server, and the Server trusts that header from
   that balancer alone. The certificate stays the credential.
7. **A per-agent bearer credential**, as a last resort for a third-party agent that cannot present
   a certificate. The Server issues it once, after an approved enrolment. It is bound to one
   `instance_uid`, kept only as a hash, has an end, and is revoked alone. It crosses the network
   inside TLS on every request, which is why it stays the last resort
   ([why a client certificate](../manual/client-identity.md)).

**Rejected as they stand.** A secret shared by the organisation or a project, as Datadog and
Bindplane use it, and an enrolment key sent as the credential on every request, as Elastic's
Collector path does. Neither lets the Server shut one host out, and whoever takes one host holds
every host's credential.

**Not verified.** Whether Bindplane offers a secret per agent, and what happens to connected agents
when a secret is deleted, is not in its documentation. The details of the cloud identity documents
and of EST or ACME were not researched for this entry.

**Where.** The admission in `crates/fleet-server/src/agent_plane/agent_cases.rs` and `enrolment.rs`,
the token store in `crates/fleet-server/src/trust/enrolment_token.rs`, the local CA in `ca.rs`, the
operator tool's `pki` commands in `crates/fleet-tools/src/pki.rs`, and the records named above.

Sources, read on 2026-12-09:

- Elastic:
  [Fleet enrollment tokens](https://www.elastic.co/docs/reference/fleet/fleet-enrollment-tokens)
- Elastic:
  [mutual TLS](https://www.elastic.co/docs/reference/fleet/mutual-tls)
- Elastic:
  [add an OTel Collector in Fleet](https://www.elastic.co/docs/reference/fleet/add-otel-collector)
- Datadog:
  [set up Remote Configuration](https://docs.datadoghq.com/agent/guide/setup_remote_config/)
- Datadog:
  [Fleet Automation remote management](https://docs.datadoghq.com/agent/fleet_automation/remote_management)
- Bindplane:
  [change the project secret key](https://docs.bindplane.com/how-to-guides/infrastructure-and-operations/change-project-secret-key)
- Bindplane:
  [connect Collectors with the OpAMP extension](https://docs.bindplane.com/how-to-guides/collector-management/bring-your-own-collector/connecting-other-opentelemetry-collectors-using-the-opamp-extension)
- opamp-go:
  [`StartSettings`](https://pkg.go.dev/github.com/open-telemetry/opamp-go/client/types#StartSettings)
