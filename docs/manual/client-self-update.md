# Updating the Client itself

[← The Client](client.md) · [User Manual](README.md)

The Client is always its own Agent, of type `supervisor`. A Package of that type replaces the
Client's binary. The consent stands by default.

## At a glance

| | |
|---|---|
| Consent | `[packages] self_update = true`, the default; `false` withdraws it |
| Needs | `[packages] verification_key`, and an installed service: the service manager does the restart |
| Takes | a signed `supervisor` Package, newer than the running version and not below its floor |
| Waits | while its own probation, a Supervisor's install or a Supervisor's apply is under way |
| Switch | stages beside the running version, runs `self-check`, moves `current`, exits with code `10` |
| Probation deadline | `probation_deadline_secs`, default 1800 (30 minutes); `0` fails the start |
| Commits | once the Server replied and every Supervisor healthy at the switch is healthy again |
| Rolls back | after 3 attempts, or past the deadline; exits with code `10` |
| Retry | once, `rollback_retry_secs` after the rollback, default 21600 (six hours); `0` turns it off |

```toml
[packages]
self_update = true                 # the default
verification_key = "<hex-encoded Ed25519 public key>"
probation_deadline_secs = 1800     # the default: a new version has 30 minutes to commit
rollback_retry_secs = 21600        # the default: a rolled-back version is tried once more after 6 h
```

## One update, from offer to end

```mermaid
---
config:
  look: handDrawn
---
stateDiagram-v2
    [*] --> Offered
    Offered --> Refused: unsigned, older, below floor, not SemVer, wrong type
    Offered --> Downloading
    Downloading --> Refused: hash or signature fails
    Downloading --> Verified: hash and signature hold
    Verified --> Held: probation, install or apply under way
    Held --> Verified: nothing holds it any more
    Held --> Dropped: Server offers the version on probation again
    Verified --> Refused: self-check fails
    Verified --> Staged: self-check passes
    Staged --> Probation: probation recorded, current moved, exit 10
    Probation --> Committed: Server replied, named Supervisors healthy
    Probation --> RolledBack: 3 attempts used, or deadline passed
    RolledBack --> Waiting: previous version runs after exit 10
    Waiting --> Offered: after rollback_retry_secs, once
    RolledBack --> Final: second rollback, or retry off
    Refused --> Final: echo written
    Committed --> [*]
    Dropped --> [*]
    Final --> [*]: until another version is offered
```

| State | Package status | What happens | Audit record |
|---|---|---|---|
| Offered | — | The offer is checked before anything is staged ([which offers](#which-offers-it-takes)). | — |
| Refused | `InstallFailed` | Nothing is staged. The offer is recorded as the echo in `self-update.json`. | `package.refused` or `self_update.failed` |
| Downloading | `Downloading` | Fetched like any package ([the download](client-packages.md#where-a-download-may-come-from)). | — |
| Verified | `Installing` | The hash and the signature hold. | — |
| Held | `Installing`, `waiting for …` | The verified artifact waits ([the waits](#the-waits)). | — |
| Dropped | — | The Server went back to the version on probation ([the waits](#the-waits)). | — |
| Staged | `Installing` | The new version sits beside the running one, and `self-check` passes. | `self_update.staged` |
| Probation | `Installing`, `on probation until <time>` | `self-update.json` carries it across restarts. The version may still roll back ([probation](#probation-commit-or-rollback)). | — |
| Committed | `Installed` | The probation leaves the record. The commit counts in `opamp_fleet.self_update.results`. | `self_update.committed` |
| RolledBack | `InstallFailed`, with the cause | `current` points back, the process exits `10`, the previous version starts. | `self_update.rolled_back` |
| Waiting | `InstallFailed` | The retry in `self-update.json` counts down `rollback_retry_secs`. | `self_update.retried` when it ends |
| Final | `InstallFailed` | The echo stays until another version is offered or one commits. | — |

## Which offers it takes

| The offer… | Result |
|---|---|
| arrives anyway, though no `verification_key` is set | refused before download; without a key none is normally offered |
| has no signature, or one that does not verify | `InstallFailed`, nothing staged |
| is older than the running version | refused: a signature carries no order |
| is not SemVer | refused |
| is below the floor signed for `supervisor` | refused before staging ([A signed floor](client-packages.md#a-signed-floor)) |
| has another name than `supervisor` | refused and reported, never applied |

The type `supervisor` is compiled into the binary. The Server offers no package of another type
either. Neither guard replaces the other. A Collector artifact typed as `supervisor` passes the
Server; the name check here still stops it.

## The waits

The Client holds a verified artifact while one of these lasts. The message names the first that
applies:

| Message | The update waits while |
|---|---|
| `waiting for the probation of <version>` | the running version is still on probation, as when a hotfix follows a release |
| `waiting for the install of <supervisor>` | a Supervisor installs a package of its own |
| `waiting for the apply of <supervisor>` | a Supervisor reports its configuration `APPLYING` |

- Once nothing holds it, the update goes ahead after the Server's next reply.
- A Configuration or package arriving meanwhile is handled as usual, and the update waits for it.
- A Supervisor removed from the set, or whose supervision ended, holds nothing.
- The wait for a probation lasts up to `probation_deadline_secs`. A version that rolls back installs
  nothing it held; the Server offers it again as its rollout decides.
- When the Server goes back to offering the version on probation, the held version is dropped and
  its artifact deleted. Nothing installs after the commit.
- A run that ends during a wait installs nothing, and the Server offers it again.
- A Supervisor's package verified after `current` moved is not installed. The new version installs
  it.

## The switch

1. The verified artifact is staged as a new version beside the running one.
2. The Client runs `supervisor self-check` on it. It proves the binary runs on this host and is
   this Client at the offered version.
3. The Client records the new version's probation in `self-update.json` in `state_dir`, and moves
   `current`.
4. It shuts down as for any stop: Managed Processes stop gracefully, the goodbyes go out.
5. It exits with code `10` and the service manager starts the new version. The Client never
   restarts itself.

`self-check` ignores the build's commit: `1.2.3` and `1.2.3+a1b2c3d` are one release, and the hash
pins the bytes. A pre-release is not ignored: a `1.2.3-dev` build offered as `1.2.3` is refused.

Exit code `10` is non-zero on purpose. systemd, launchd and the SCM restart only a service that
failed. So `systemctl status` shows `status=10` after a switch or a rollback.

## Probation: commit or rollback

The self-update record holds the switch time and each Supervisor healthy at the switch.

**It commits** once both hold:

- the Server has replied to the new version;
- each Supervisor the record names, still in the set, reports healthy again.

A Supervisor already down at the switch is not named. A named one the Server removes from the set
no longer counts.

**Until the commit its package stays `Installing`**, with the message `on probation until <time>`.
The time is the deadline below, in UTC. The Server keeps offering the version, and the Client does
not acknowledge it before the commit. On the commit the package reports `Installed` and acknowledges
the offer. So `Installed` means the new version has committed. The commit also shows as
`self_update.committed` in the audit record and as `committed` in `opamp_fleet.self_update.results`.

**It rolls back** to its predecessor:

| Cause | Detail | Reported as |
|---|---|---|
| it does not stay up | Each start is an attempt; a run that ends in a [panic](client-logging-audit.md#when-the-client-panics) fails one. After three attempts it rolls back. | `the new version <version> did not stay up after 3 attempts` |
| no reply by the deadline | `probation_deadline_secs` from the switch. A restart does not reset it. A reply that came in an earlier run, with no named Supervisor still down, is reported the same way. | `did not reach the Server within <n> s` |
| Supervisors still down at the deadline | A reply came, but named Supervisors are not healthy. | `its Supervisors <names> were not healthy again within <n> s` |

- The record notes the reply, the Supervisors still down, and the rollback before `current`
  moves back. The cause survives a restart and a crash during the rollback.
- Each rollback counts in `opamp_fleet.self_update.results` with `update.outcome` `rolled_back`.
  The `reason` of the audit entry carries the same text.
- **A version that refuses the host's `supervisor.toml` fails each start**, and after three it
  rolls back. A build without the `post-quantum` feature, offered to a host whose `[packages]`
  names `verification_key_ml_dsa`, is one: offer such hosts release artifacts, or a build with the
  feature.
- **A Server outage longer than the deadline rolls hosts back**, though the build was fine. The
  retry takes them forward again. Raise `probation_deadline_secs` where such outages are routine.

## After a failure: the echo and the one retry

**The echo.** On a failure or a refusal, the Client records the offer in `self-update.json` before
it reports. Every start tells the Server the offer is answered, so it is not offered again. This
holds for a rollback, a refused signature or check, and an update that did not take over.

**The retry.** After a rollback the previous version also records the retry in `self-update.json`.

- After `rollback_retry_secs`, counted from the rollback across restarts, the Client drops the
  echo and asks for its offer once more. It installs what the rollout assigns.
- A second rollback of the same offer is final, even when another offer arrived during its
  probation. It records the echo again, and the host stays on the previous version until the
  Server offers another.
- Only a rollback earns the retry. A refused signature or check, or a failed `self-check`, fails
  the same way again.
- An offer of another version, or a committed update, drops the echo and the retry.
- `rollback_retry_secs = 0` turns the retry off.

The Server does not offer the same bytes to a host that echoes them, even in a new rollout. To try
sooner, offer a new version.

## Going back to a version before 0.8.9

The retry and the echo across restarts belong to the *previous* version. A version before 0.8.9
has neither. A rollback to it:

- earns no retry;
- forgets the failed offer at its next restart, and installs the new version once more.

That version still hears of the rollback, with its cause. The Client leaves it
`update-outcome.json` before it moves `current` back, and then removes `self-update.json`. A crash
between the two leaves `self-update.json`, which that version neither reads nor removes. Before
the next update of such a host by a package or by `service install`, remove `self-update.json`.

A version before 0.8.9 that installs this one writes `update-marker.json`, without a switch time
and without Supervisors. The new version reads it once into `self-update.json` and removes it. It
then commits at the Server's first reply, and its deadline counts from its first start.

A version before 0.8.9 refuses keys it does not know, such as `probation_deadline_secs`. Remove them
before taking a host back by hand. With a process account, see
[Before going back](client-process-account.md#before-going-back-to-an-older-release).

## The version it reports

**The Client reports the version it runs**, whoever installed it: a package, a `.deb`, an `.rpm`,
an MSI or a hand. It does so from its first report. A Package reaches an Agent only as an upgrade.
So a Client installed by hand comes under package management with the next release that is newer.

**Replacing the binary by hand does not fool it.** `<state_dir>/installed-package.json` records what
the Client installed, and survives `service uninstall` without `--purge`. A record that does not
name the running version is discarded at start, with a warning naming both. The Server then sees
its package as an upgrade and updates the host back. To hold a host on an older Client, set
`self_update = false`.

`opamp-fleet --version` prints the full string. Quote it when asking which build a host runs.

## Publishing a release as a Package

Every release has one archive per platform, `supervisor_<version>_<os>_<arch>.tar.gz`. That file
*is* the artifact: upload it as downloaded. Its member is `supervisor`, and the release's SHA-256 is
the one the Client verifies. Fields are separated by `_` because a package name and a pre-release
(`1.2.3-dev`) carry `-`.

The Package is typed `supervisor`, its version is the release number, and each entry is signed. It
reaches a Client only through a Deployment that holds it.

**In the UI:**

1. **Packages** tab: press **＋ Create** and choose the first archive. Its name fills the type, the
   version and the platform. Press **OK**.
2. Add each further platform's archive with **＋ Add entry**.
3. Press **Signing info**, and sign the file with `opamp-fleetctl package sign --signing-info`
   ([Signing a whole Package](tools.md#signing-a-whole-package-at-once)).
4. Press **Import signing file** on the same tab.
5. **Deployments** tab: add the Package to the channel, press **OK**, then the row's **Roll out**.

**Over the API:**

```console
$ curl --cacert ca.pem -X PUT -H 'Content-Type: application/json' -d '{}' \
       https://<server>:4321/api/v1/packages/supervisor/1.2.3
$ curl --cacert ca.pem -X PUT --data-binary @supervisor_1.2.3_linux_amd64.tar.gz \
       https://<server>:4321/api/v1/packages/supervisor/1.2.3/entries/linux/amd64
$ curl --cacert ca.pem -X PUT -H 'Content-Type: application/json' -d "{\"signature\": \"$sig\"}" \
       https://<server>:4321/api/v1/packages/supervisor/1.2.3/entries/linux/amd64/signature
$ curl --cacert ca.pem -X PUT https://<server>:4321/api/v1/deployments/stable/packages/supervisor/1.2.3
```

The rollout act is the Deployment's, as for any Package
([the walkthrough](rollout.md#6-roll-it-out)).
