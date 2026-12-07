# Troubleshooting the Client

[← The Client](client.md) · [User Manual](README.md)

## At a glance

| First look | Where |
|---|---|
| the Client's log | `<state_dir>/logs/` on every platform; also `journalctl -u opamp-fleet` on Linux |
| the service's exit code | `systemctl status opamp-fleet` (`status=…`), `sc query opamp-fleet` |
| the Agent's statuses | its row in the fleet view, or `GET /api/v1/agents` |
| what the Client decided | `state_dir/audit/`, checked by `opamp-fleet audit verify` |

## Find the case

```mermaid
---
config:
  look: handDrawn
---
flowchart TD
    Q{"What do you see?"}
    Q --> X0["Client will not start"] --> A0["the error names the key:<br/>see Start errors"]
    Q --> X1["restarts with exit 101"] --> A1["a panic: report the place<br/>the ERROR line names"]
    Q --> X2["restarts with exit 10"] --> A2{"supervisor package<br/>status?"}
    A2 -- "Installing, on probation until …" --> A2a["switched; it commits once the Server<br/>replied and its Supervisors run again"]
    A2 -- "Installed, the new version" --> A2d["committed:<br/>nothing to do"]
    A2 -- "InstallFailed, did not stay up" --> A2b["rolled back after 3 attempts:<br/>read the new version's log lines"]
    A2 -- "InstallFailed, did not reach the Server<br/>or Supervisors not healthy" --> A2c["rolled back at the deadline:<br/>fix the cause; retry follows"]
    Q --> X3["log file stops growing"] --> A3["disk full or directory unwritable:<br/>stderr says so once"]
    Q --> X4["a package stays Installing"] --> A4{"message?"}
    A4 -- "waiting for …" --> A4a["a probation, install or apply holds it"]
    A4 -- "on probation until …" --> A4c["a new Client version waits to commit:<br/>see exit 10"]
    A4 -- "names the second service" --> A4b["start opamp-fleet-agents"]
    Q --> X5["local edits to blocks gone"] --> A5["the Server's set won:<br/>set server_manages_set = false"]
    Q --> X6["Gateway answers 503"] --> A6{"to every Client?"}
    A6 -- "only some, with Retry-After" --> A6a["max_connections reached"]
    A6 -- "all" --> A6b["no current revocation list,<br/>or unreadable bindings file"]
```

| Symptom | Cause | What to do |
|---|---|---|
| The Client will not start | A configuration error. Each is fatal and names the key. | See [Start errors](#start-errors). |
| It restarts with exit code `101` | It [panicked](client-logging-audit.md#when-the-client-panics). | Report the place the `ERROR` line names. The fleet view shows it after the restart. |
| It restarts with exit code `10`, package `Installing`, `on probation until <time>` | A self-update switched. The new version is [on probation](client-self-update.md#probation-commit-or-rollback) until the Server has replied and its Supervisors run again. It may still roll back. | Nothing. The package reports `Installed` at the commit, and the audit record notes `self_update.committed`. |
| It restarts with exit code `10`, package `Installed` at the new version | The new version has committed. | Nothing. |
| It restarts with exit code `10`, package `InstallFailed` | A new version [rolled back](client-self-update.md#probation-commit-or-rollback). The message names the cause: `did not stay up`, `did not reach the Server`, or Supervisors not healthy. | Fix it. Raise `probation_deadline_secs` where outages or slow Supervisors are routine. The host tries once more after `rollback_retry_secs`. |
| The log file stops growing | The log directory is full or unwritable. | Read the one line on stderr: `journalctl -u opamp-fleet` on Linux. On Windows nobody sees it; check the disk. [More](client-logging-audit.md#where-the-services-logs-are). |
| The `supervisor` package stays `Installing`, `waiting for …` | The update [waits](client-self-update.md#the-waits) for a probation, an install or an apply. | Let the named wait end. A probation ends at the commit or at the deadline. |
| A Supervisor's package stays `Installing`, naming the second service | The [second service](client-process-account.md) is down. | Start it: `systemctl start opamp-fleet-agents`. |
| Local edits to `[[supervisor]]` blocks are gone | A local edit lasts until the Server's next offer. The start logged each changed block. | Put the edit into the Configuration, or set [`server_manages_set = false`](client-supervisors.md#keeping-the-supervisor-set-on-the-host). |
| Some Clients behind a Gateway get `503` with `Retry-After` | The Gateway holds `max_connections`. | Raise it with the process's open-file limit ([Connections](client-gateway.md#connections-upstream-and-downstream)). |
| Every Client behind a Gateway gets `503` | No revocation list younger than 300 s, or the bindings file cannot be read. The log says which. | Check the Gateway reaches its Server and is marked as a Gateway. Or [recover the file](client-gateway.md#what-a-gateway-keeps-on-disk). |

## Start errors

| Message about | What to do |
|---|---|
| `accepts_packages` / `package` in a `[[supervisor]]` block | Both were removed. Delete them. Every Agent consents to packages, and a Deployment chooses the artifact. [`CHANGELOG.md`](../../CHANGELOG.md) has the migration. |
| a program that is not a bare file name | `binary` and `command` name a file in the Supervisor's `program/`, never a path ([How a block names its program](client-supervisors.md#how-a-block-names-its-program)). |
| an unknown key | Every key is checked; a typo fails the start. |
| `[tls] cert_file and key_file are required` | Give the Client a certificate and key: one the client CA issued, or a bootstrap pair to [enrol](client-connection.md#enrolment-the-first-certificate) with. |
| an endpoint refused as plaintext | `ws://` and `http://` work only to `127.0.0.1` or `::1`. Use `wss://` or `https://`, with `[tls] ca_file` for a private CA. |
| `[gateway.tls] is required`, or its `client_ca_file` | A Gateway serves over mutual TLS only. Give it `cert_file`, `key_file` and `client_ca_file`. |
| ``unknown field `allowed_sources` `` | Delete it. Downloads come only from the Client's own origin. |
| a zero in a bound | See the `0` column of [the reference](client-config-reference.md#every-key-at-a-glance). |
| `[proxy] url`, `[proxy] no_proxy` | The proxy is `http://<host>:<port>`, and each no-proxy entry one of [four forms](client-connection.md#the-no-proxy-list). The message names the entry. |
| `[proxy] username` and the loopback | Basic goes to a proxy on `127.0.0.0/8` or `::1` alone. Reach a remote proxy that demands authentication [through a relay](client-connection.md#a-proxy-that-demands-authentication). |

## More cases

| Symptom | Cause | What to do |
|---|---|---|
| A Foreign Agent runs but never gets new configuration | Its command line points where the Client does not write. | Use [`${config_dir}`](client-supervisors.md#path-placeholders), and match the file name to the Configuration's name. |
| An Agent is connected but out of sync | The Client refused a configuration. | Read `remote_config_status` and `remote_config_error` on its row in `GET /api/v1/agents`. |
| An Agent is offered no package | No `verification_key`, so no `AcceptsPackages`; or two Deployments claim it (`package_conflict` on its row); or its platform's entry is unsigned. | The start log names a missing key. |
| A download fails naming an origin | The URL or a redirect leaves the Client's own origin ([Where a download may come from](client-packages.md#where-a-download-may-come-from)). | This Server offers only paths, so a redirect or a foreign Server is the source. |
| A Supervisor reports `not restarting: the program keeps failing to start` | Three failed starts in a row. | Fix the program or its configuration; a new configuration, package or restart tries again. |
| The install refuses the process account, or no program starts behind it | See [When the install refuses](client-process-account.md#when-the-install-refuses). | |
| The log says the proxy `demands credentials` or `refused the credentials` (`407`) | The proxy wants authentication the Client did not send, or refused its Basic. | Check `username` and the first line of `password_file`. A remote proxy that demands authentication is reached [through a relay](client-connection.md#a-proxy-that-demands-authentication). |
| The log says the proxy `refused the CONNECT` with a status | The proxy does not allow a tunnel to the Server's host or port. | Have the proxy allow `CONNECT` to the endpoint's host and port, or list the host in [`no_proxy`](client-connection.md#the-no-proxy-list) where it is reachable directly. |
| A certificate error only with `[proxy]` | The proxy intercepts TLS. | Exempt the Server's host from the interception; the Client trusts no proxy's CA. |
| A host lost its Server after an upgrade | It reached it through `HTTPS_PROXY` or `HTTP_PROXY`, which the Client no longer reads. | Write the proxy into [`[proxy]`](client-connection.md#proxy-through-an-http-proxy). |
| `admission failed` and `401` in the log | The Server refused the certificate: revoked, or a bootstrap certificate where an issued one is needed. | Fix it on either side; no restart is needed ([Admission](client-connection.md#admission)). |
| Every Agent registered as new after a move | `supervisor_dir` changed, and the `instance-uid` files stayed in the old tree. | Expected; nothing migrates. |
