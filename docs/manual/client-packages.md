# Package updates

[← The Client](client.md) · [User Manual](README.md)

How a Supervisor takes a package the Server offers: download, verify, unpack, swap, health gate,
rollback. The Client's own update uses the same download and adds its own steps:
[Updating the Client itself](client-self-update.md).

## At a glance

| | |
|---|---|
| Takes packages | only while `[packages] verification_key` is set, and only signed ones |
| Both signatures | with `[packages] verification_key_ml_dsa` set too, only packages whose Ed25519 and ML-DSA-65 signatures both verify |
| Offered | a package for the Agent type it reports, from the Deployment that claims it |
| Downloads from | its own Server origin, or the Gateway it reports through; nowhere else |
| Largest artifact | `max_artifact_size_bytes`, default 1 GiB |
| Breaks off | resumes by range, up to 5 times; the waits and requests stop at 30 minutes, the bodies not counted |
| Pace floor | 64 KiB/s on average after a body's first minute; a slower body fails the download |
| Never goes back | below the installed version, the type's high-water mark, or the signed floor |
| Health gate | the new version lives `apply_grace_secs` (default 3 s), else it is rolled back |
| Keeps the old version | `retain_previous_secs`, default one day; `0` deletes on success |
| Reports | `Downloading` (every 5 s), `Installing`, then `Installed` or `InstallFailed` |

## From offer to swap

| Step | What happens |
|---|---|
| 1. Check the offer | Type, version, high-water mark and floor are checked before any download. An offer without a signature is refused. With both keys, an offer that does not carry both signatures is refused too ([below](#both-signatures)). Only a top-level package is taken; an addon is refused `InstallFailed`. |
| 2. Download | Streamed to disk in the Supervisor's `packages/`, never held in memory, over TLS 1.3 ([below](#where-a-download-may-come-from)). |
| 3. Verify | The content hash, and the Ed25519 signature against `verification_key`. With both keys, the ML-DSA-65 signature against `verification_key_ml_dsa` as well. An invalid signature refuses the artifact. |
| 4. Unpack | A `.tar.gz`, `.7z` or `.zip`: the one regular file named like the program. A bare artifact is moved into place. |
| 5. Swap | Over the program in `program/`. The process restarts. |
| 6. Health gate | A version that does not live `apply_grace_secs` is rolled back. |
| 7. Report | `Downloading` with percent and bytes per second, repeated every 5 s; then `Installing`; then `Installed` or `InstallFailed`. |

**Unpacking rules.** An upstream release uploads as published.

- A directory, a link or a 7z anti-item of the program's name is never the member.
- An archive holding the program more than once is refused, naming each place.
- An encrypted `.7z` opens with `[packages] archive_key`. An encrypted `.zip` is refused.

[The rollout walkthrough](rollout.md) runs all of this end to end.

## Both signatures

A Client whose `[packages]` names `verification_key_ml_dsa` beside `verification_key` requires two
signatures on every package, its own update included: the Ed25519 one and an ML-DSA-65 one over the
same statement. ML-DSA-65 is a signature of FIPS 204 that a quantum computer cannot forge, and
Ed25519 stays beside it because the ML-DSA code is young.

- Every Agent of such a Client reports `opamp_fleet.package.signature = ed25519+ml-dsa-65`. The
  Server then sends it both signatures, 3 373 bytes, the Ed25519 one first.
- An offer that carries anything else, the Ed25519 signature alone included, is refused before
  anything is downloaded. The status names `verification_key_ml_dsa`.
- Both signatures are checked on the downloaded bytes before the artifact is opened. The status of
  a refusal names the signature that does not verify.
- A Client without the key sees and does exactly what it did before.
- The key needs a Client built with the `post-quantum` feature. Every release artifact is; a
  Client built from source without `--features post-quantum` fails its start on the key, naming
  the feature.

The key is the host's own. The Server never sets it; the host's operator adds it to
`supervisor.toml` ([the key](client-config-reference.md#packages)). Removing it returns the host to
Ed25519 alone. [Releasing an update](rollout.md#3-sign-it) shows how to sign with both keys.

## Where a download may come from

A download goes to this Client's own Server origin: the scheme, host and port of its endpoint.
`wss` reads as `https`, and `ws` as `http` on the loopback. Every artifact is uploaded to the
Server, so there is no other source. A Client behind a Gateway reaches the Gateway. The Gateway
answers `503` with `Retry-After: 30` while it fetches the artifact, and then serves it from its
[package cache](client-gateway.md#the-package-cache).

```mermaid
---
config:
  look: handDrawn
---
flowchart TD
    O(["package offer"]) --> K{"verification key set,<br/>signed, URL on own origin?"}
    K -- "no" --> F["InstallFailed<br/>nothing fetched"]
    K -- "yes" --> Q["request from own origin"]
    Q --> A{"answer"}
    A -- "redirect on own origin, at most 5" --> Q
    A -- "redirect elsewhere" --> F
    A -- "429 or 503 with Retry-After" --> W{"30 min of asking<br/>used?"}
    W -- "no: wait 1–60 s" --> Q
    W -- "yes" --> F
    A -- "200 or 206" --> B["stream the body to packages/"]
    B --> E{"body complete?"}
    B -- "below 64 KiB/s on average<br/>after the body's first minute" --> F
    E -- "broke off, fewer than 5 resumes" --> R["back off 1–60 s<br/>Range: bytes=held-"] --> Q
    E -- "broke off, 5 resumes used" --> F
    E -- "yes" --> H{"hash and signature hold?"}
    H -- "no" --> F
    H -- "yes" --> I["unpack and swap"]
```

| Situation | What happens |
|---|---|
| A path in the offer | resolved against the own origin; what the Server offers for every artifact, and what a Gateway relays |
| An absolute URL on another origin | refused without a byte fetched; `InstallFailed`, naming the origin |
| A redirect | followed up to 5 times while every hop stays on the own origin; a hop off it fails the download, naming the origin |
| The offer's headers | sent only to the own origin, never logged |
| `429` or `503` with `Retry-After` from the own origin, a Gateway's included | waited out: the `Retry-After`, at least 1 and at most 60 s; the status stays `Downloading` |
| The same from any other host, or past 30 minutes of asking | the download fails, `InstallFailed` |
| The 30 minutes of asking | count the waits and each request until its answer's first byte, not the body |
| The body ends early, a read fails, or the body stops for 60 s | the bytes stay. The Client asks `Range: bytes=<held>-`, at most 5 times, within the same 30 minutes. Each resume waits a backoff step of 1 to 60 s. |
| The answer to a resume | `206` that continues: appended. `200`: the file starts again. Anything else, or a refused request such as a redirect off origin: fails at once with its own reason. |
| A body slower than 64 KiB/s on average after its first minute | cut, as a [Gateway's fetch](client-gateway.md#the-package-cache) is. The download fails without a resume. A body that keeps the pace runs as long as it needs, past the 30 minutes too. |
| A shutdown | ends the download |
| At the end | the hash covers the whole file; a failed download leaves no file |

Every download is TLS 1.3 with the client certificate, on this Client's trust: `[tls] ca_file`
when set, the system's store otherwise.

## A Supervisor never goes back

A signature says nothing about order, and an old build stays validly signed. So before any
download a Supervisor refuses an offer:

- for another Agent type than its own;
- whose version is not SemVer 2.0.0 (`1.19`, `24.04.1`, `nightly`);
- below the version its `installed-package.json` names;
- below the **high-water mark** of its type: the highest version this Client ever installed for it.

An offer equal to either is taken. Each refusal names the offered version and the one it was
compared with.

| The high-water mark | |
|---|---|
| Where | `<state_dir>/package-high-water.json`, type to version, owner-only |
| Kept per | Agent type, shared by every Supervisor of that type. Removing and re-adding a Supervisor does not reset it. |
| Rises | when a Supervisor reports `Installed`, after its apply grace. A failed apply and its rollback move nothing. |
| At every start | each installed record raises its type's mark, so a missing file is rebuilt from what runs |
| A record that is not SemVer | dropped at start with a warning; the program runs on and reports no version |
| A file that does not parse | logged at start; every Supervisor offer is refused, naming the file, until you repair or delete it. Connection, configurations and the self-update go on. |
| The Client Agent | keeps no mark; its floor is the running binary, or its signed floor where higher |

**Only the host lowers a mark.** Stop the Client. Remove the type's entry from
`package-high-water.json`, or delete the file. Delete `installed-package.json` of every Supervisor
of that type. Start the Client. Without host access, upload the old content as a new, greater
version.

## A signed floor

The mark knows only what *this* host installed. An old build may be signed under a higher version,
such as `2.0.0-rc.1` while the fleet runs `1.9.4`. A host that never ran it still takes it. A
**floor** closes that. The operator signs, per Agent type, the version below which nothing is taken
(`opamp-fleetctl package floor`, see [the tools](tools.md#packing-and-signing)), and stores it on
the Server.

| | |
|---|---|
| Fetched | from the endpoint, at the first reply after start, hourly, and before deciding an offer when the last fetch is over a minute old |
| Behind a Gateway | the Gateway's copy, refreshed at its start and hourly; while its fetches fail, it keeps what it holds |
| Kept | per type, the highest that verifies against `verification_key`, in `<state_dir>/package-floors.json`, owner-only |
| With both keys | fetched from `/v1/package-floors/ml-dsa-65` and kept only when both signatures verify ([below](#a-floor-with-both-signatures)) |
| Ignored | a floor that does not verify, or one lower than the kept one; both are logged |
| A failed fetch | keeps the floors held |
| A Supervisor offer below the floor | refused before download, `InstallFailed`, naming both versions. The stricter of mark and floor decides. |
| An offer of the package it already runs | answered as installed, even below the floor |
| The Client's own update below its floor | refused before the downloaded build is staged |

- **What is installed stays.** A Managed Process below its floor keeps running. Its Agent says so in
  its health, naming both versions, until it takes an offer at or above the floor.
- The Client Agent says nothing of it. Its next update replaces the build.
- A rollback puts the predecessor back, whatever the floor.
- **A floor file that does not parse** refuses every offer, the self-update included, naming the
  file, until you repair or delete it.
- A kept floor is not verified again, so a later change of the key does not undo it.

**Only the host lowers a floor.** Removing it on the Server only stops serving it to Clients that
have not kept it. Stop the Client, remove the type's entry from `package-floors.json` or delete the
file, and start it.
Without host access, upload the old content as a new, greater version.

### A floor with both signatures

A Client with both keys ([both signatures](#both-signatures)) keeps a floor only when its Ed25519
and its ML-DSA-65 signature both verify.

- It fetches `/v1/package-floors/ml-dsa-65` in place of `/v1/package-floors`. The Server serves
  there only the floors that carry both signatures.
- A floor whose pair does not verify is ignored and logged, as is one with an Ed25519 signature
  alone.
- `package-floors.json` keeps its format: the version and the Ed25519 signature. A floor is
  verified when it is kept, so a Client rolled back to a release before reads the file.
- Sign each floor with both keys: `opamp-fleetctl package floor --ml-dsa-key`
  ([the tools](tools.md#keeping-old-builds-off-the-fleet)). A host with both keys takes no floor
  signed with Ed25519 alone.

## Package updates: rollback and retention

| When | What happens |
|---|---|
| The new version fails its health gate | It is rolled back to the version it replaced. |
| A **first** install fails, with nothing behind it | The verified program stays in place, `InstallFailed`. `program/` never goes empty, and the Server does not offer the same artifact in a loop. |
| An install fails or an offer is refused | The Supervisor writes the offer to `package-echo.json` in its directory, before reporting. Each start reports `InstallFailed` with the error, beside the running version, and tells the Server the offer is answered. |
| Another package set is offered, or an install succeeds | `package-echo.json` is removed. An unreadable one is ignored with a warning. |
| A program keeps failing to start | After 3 failed starts in a row the Supervisor stops trying. A run that lasts 10 s, or its apply grace if longer, ends the streak. The Agent reports `not restarting: the program keeps failing to start`. It waits for a new configuration, a new package, or a restart. A rolled-back predecessor is held the same way. |
| An update succeeds | The superseded version stays for `retain_previous_secs`, then goes. Each Supervisor keeps at most the one previous version. |

```toml
[updates]
retain_previous_secs = 86400   # the default: one day; 0 deletes on success
```

A block of an unwrapped kind may set its own `retain_previous_secs`.

## Uninstall

A Supervisor with a package installed that is offered a package set without it uninstalls it.
The Server offers such a set only where the operator asked for the uninstall
([rollout, section 10](rollout.md#10-uninstall-it)).

| Step | What happens |
|---|---|
| 1. Report | The Agent reports `Uninstalling`, with the version and hash it has. |
| 2. Stop | The Managed Process stops. The Plugin keeps running. |
| 3. Delete | The program, the version kept for `retain_previous_secs` and the kind's `data` directory move aside, beside the Supervisor's directory, and are deleted. Files a process account wrote are deleted by the second service. A `data` that is a link goes as a link; what it points to stays. |
| 4. Report again | The Agent omits the package and echoes the offered hash. Its health is unhealthy, `no process installed`. Its identity, state and Configurations stay. |

A deletion that fails reports `UninstallFailed` with the reason, kept in `package-echo.json` across
a restart. What was moved aside is deleted again at the next start; where that leaves the Supervisor
with no program and no data, the Agent reports the package gone. Until a package is installed again,
the Supervisor starts nothing. An offer installs it like a first install, and a version below the
type's high-water mark is still refused. The Client's own Agent never uninstalls itself: it echoes
the set and keeps its version.

## Agents that are more than one file

An executable with the shared objects it loads, such as Fluent Bit, names where the program sits
in the package:

```toml
[[supervisor]]
type = "command"
name = "fluent-bit"
command = "fluent-bit"            # bare, as everywhere else
program_path = "bin/fluent-bit"   # where the program sits inside the package
args = ["-c", "${config_dir}/fluent-bit-conf"]
```

- The whole archive is unpacked into `<supervisor_dir>/<name>/program/tree/`, keeping its
  structure. The program is `program/tree/bin/fluent-bit`.
- **The path matches from its end.** A version-named top directory, such as
  `fluent-bit-3.1.0/`, is dropped. Several matches refuse the install and list them; write more of
  the path.
- **The running tree is kept whole** as `program/tree.rollback` until the new one survives
  `apply_grace_secs`, and put back whole if not.
- Members outside the program's own directory, such as a `LICENSE` beside it, are not written. The
  count is logged.
- **Use `.tar.gz` for a tree on Unix.** It carries file modes. A `.7z` or `.zip` stores Windows
  attributes, so only the program becomes executable.
  That costs nothing for a tree that runs on Windows, which is why the GLPI Agent's portable
  Windows build ships as the `.zip` upstream published ([GLPI Agent recipe](glpi-agent.md)).

One bad member refuses the whole archive, before anything is written:

| Refused | Why |
|---|---|
| a path with `..`, or an absolute path | It names somewhere outside the target directory. |
| a symbolic or hard link, except an absolute link the kind names by exact path and target | Its target is not where it sits. A named link is kept in a `.tar.gz` tree only, with nothing at or beneath it. |
| more than 10 000 members, or more than 2 GiB unpacked | An archive that expands without end. |
