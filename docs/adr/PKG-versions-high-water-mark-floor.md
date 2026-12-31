# PKG-versions-high-water-mark-floor: Package versions, the high-water mark, and the floor

- **Status:** 🟢 accepted
- **Date:** 2026-10-26
- **Deciders:** Markus Brigl
- **Applies to:** the version rule of `crates/hivevm-release/src/version.rs` and its callers, the floor statement in `crates/fleet-protocol/src/package.rs`, the Package identity and the store's reading of it in `crates/fleet-server/src/domain/packages.rs`, `crates/fleet-server/src/stores/fs/packages.rs` and `crates/fleet-server/src/migrate.rs`, the candidate test of `crates/fleet-server/src/domain/packages.rs`, the package and `/api/v1/package-floors` routes of `crates/fleet-server/src/operator_plane/api/packages.rs`, the floors' store in `crates/fleet-server/src/stores/fs/` and `crates/fleet-server-ha/src/stores/postgres/`, the layout of `data_dir` in `crates/fleet-server/src/stores/fs/mod.rs`, the `/v1/package-floors` route on the Agent plane in `crates/fleet-server/src/agent_plane/transport.rs` and downstream of a Gateway in `crates/fleet-agent/src/gateway/`, the command trees of `opamp-fleetctl` and its `package sign`, `package fetch` and `package floor` commands in `crates/fleet-tools/`, the Supervisor's check of a package offer in `crates/fleet-agent/src/supervisor/agent/packages.rs`, the self-update's check of an offered version in `crates/fleet-agent/src/packages/update/`, the installed-package record in `crates/fleet-agent/src/platform/storage.rs`, the Client's fetch of the floors in `crates/fleet-agent/src/packages/floors.rs`, the files `package-high-water.json` and `package-floors.json` under the Client's `state_dir`, the purge in `crates/fleet-agent/src/reconfigure.rs`, and every document that tells an operator how a Package is numbered, how an old signed build is kept off the fleet, or how a Supervisor is moved to an older version

## Context

A package signature covers the Agent type, the version and the artifact's SHA-256
(`fleet_core::package::statement`,
[PKG-signed-packages-and-delivery §52](PKG-signed-packages-and-delivery.md)). It binds an artifact
to its own version, but it says nothing about how that version orders against another, and it never
expires. A build the operator signed once stays validly signed forever, including a build with a
flaw that became known later. Whatever stops a downgrade must therefore be a rule about versions,
and it must hold against the Server, because the attack comes from the Server. The specification
puts security before convenience; **Q-1** asks that no package installs without a valid signature,
and **Q-6** that no Client installs a Package below the highest version it has installed for that
Agent type, or below the highest floor the operator signed for it. **G-10** and **G-11** ask that
the Server update an agent's software and the Client's own, verified before it is applied. The
threat model trusts the Server to manage the fleet but not with what a host must verify itself: a
compromised Server must not get a host to run an older signed build.

The forces:

- **The Server manages the Supervisor set.** A Supervisor removed from the set is purged, its
  directory deleted, installed-package record included
  ([CLT-supervisor-set-and-log-level](CLT-supervisor-set-and-log-level.md)). A floor kept
  in the Supervisor's directory is one a compromised Server can reset by sending a set without the
  Supervisor and then one that adds it back, under the same name or another.
- **A version that does not compare cannot be refused by order.** `precedence` in
  `crates/fleet-core/src/version.rs` returns `None` for any value that is not SemVer. Some
  upstream agents' releases use a version such as `1.19`. Were an operator to sign a build under
  it, an ordering test that lets an incomparable version through would let the Server offer that
  build over any installed version, however new.
- **The Client's own update has a floor no Server act lowers:** the binary that is running
  ([CLT-self-update-one-lifecycle](CLT-self-update-one-lifecycle.md)).
- **An honest Server does not move an Agent backwards.** A rollout reaches an Agent only when it
  moves the Agent forward, rollback is not a rollout, and a deliberate Server-driven downgrade is
  left undecided ([SRV-deployments-and-pinned-rollouts](SRV-deployments-and-pinned-rollouts.md)).
  That rule binds an honest Server; the refusal that counts is the Client's.
- **The one move to an older version takes no offer.** When an apply fails within the apply grace,
  the Supervisor renames the predecessor back over the live program
  ([PKG-signed-packages-and-delivery §59](PKG-signed-packages-and-delivery.md)).
- **A mark knows only what this host installed.** An old build the operator signed under a version
  above the current mark, such as a long-ago pre-release of a later version (`2.0.0-rc.1` while
  the fleet runs `1.9.4`), is taken by a host that never ran anything newer. What closes that gap
  is a statement only the operator can make: below this version, nothing of this Agent type is
  taken any more. It must reach every Client, through Gateways too, and a Server that cannot sign
  must not be able to lower it.

## Decision

We will require every Package version to be SemVer 2.0.0, on the Server, in `opamp-fleetctl` and
on the Client, and have every Client refuse a package of an Agent type below the highest version
it has installed for that type, kept under `state_dir` where no purge reaches it, or below the
highest floor the operator signed for that type.

### Versions

1. **A Package is identified by `(agent_type, version)` and nothing else, and the version is
   SemVer.**
   - Both are tokens of 1–64 characters from letters, digits, `.`, `_`, `+` and `-`. Neither
     holds an `@` or a path separator.
   - The version is, beyond that, a SemVer 2.0.0 version (clause 2).
   - The Server answers `400` to a request that would create a Package under any other version.
     The answer's text names the version and says that a Package version is SemVer, for example
     `1.19.0` for upstream's `1.19`.
   - The store reads a Package it already holds under a version that is a token but not SemVer
     as clause 3 says. Such a Package does not fail the store's opening
     ([PKG-signed-packages-and-delivery §8](PKG-signed-packages-and-delivery.md)).
   - A Package has no name of its own, no Selector and no kind. Its entries carry their
     signatures ([PKG-signed-packages-and-delivery §18](PKG-signed-packages-and-delivery.md)).
   - Creating a Package that exists is the same request arriving twice.

2. **One predicate decides what is SemVer, in the internal crate.**
   - A version is SemVer when `fleet_core::version::parse` accepts it
     ([OPS-cargo-decides-product-version](OPS-cargo-decides-product-version.md)) and no numeric
     pre-release identifier has a leading zero.
   - The Server, `opamp-fleetctl` and the Client all call this predicate. None of them has a
     second copy.
   - `precedence` orders two versions, build metadata ignored. Two builds of one release compare
     equal.

3. **A Package with a non-SemVer version that the store holds is kept, and nothing new is done with
   it.**
   - At startup the store reads it. The Server logs one warning per such Package, naming it and
     the SemVer rule.
   - Such a Package is never a candidate (clause 5).
   - The Server answers `400` to every write to it, with the same text as clause 1: an entry, a
     signature, and adding it to a Deployment.
   - An operator may delete it like any other Package once nothing pins it
     ([SRV-deployments-and-pinned-rollouts](SRV-deployments-and-pinned-rollouts.md), deleting
     what an assignment pins).
   - An assignment that already pins it stays in force, and its offer still goes out
     ([SRV-deployments-and-pinned-rollouts](SRV-deployments-and-pinned-rollouts.md), the pin of
     what an Agent installed). The Client refuses that offer (clause 7). The fleet view shows the
     reason the Agent reports.
   - `server migrate` carries such a Package over as it reads it.
   - The operator republishes the content under a SemVer version, signs it again, and rolls that
     out.

4. **`opamp-fleetctl package sign` signs only a SemVer version.**
   - It refuses a `--version` whose version is not SemVer. It refuses a signing-file entry
     ([PKG-signed-packages-and-delivery §20](PKG-signed-packages-and-delivery.md)) whose version
     is not SemVer.
   - It refuses before it reads the key, and names the version.
   - The operator's key therefore never signs a version that a Client would refuse.

5. **A Package becomes a candidate when its version is SemVer, it fits, it is aimed at the Agent,
   and it moves the Agent forward.**
   - A Package whose version is not SemVer (clause 3) is nobody's candidate, whatever the Agent
     reports.
   - Fit comes first after that. Fit is
     [PKG-signed-packages-and-delivery §14](PKG-signed-packages-and-delivery.md)'s, and it is
     mandatory.
   - The version test
     ([SRV-deployments-and-pinned-rollouts](SRV-deployments-and-pinned-rollouts.md)) runs *with*
     the fit. A Package it holds back is nobody's candidate and appears in no count and no
     proposal.
   - A per-Agent refusal of a non-SemVer Package names the version and the SemVer rule. The
     version reasoning of a refused per-Agent act does the same
     ([SRV-deployments-and-pinned-rollouts](SRV-deployments-and-pinned-rollouts.md)).

6. **A Package is numbered in the space its program numbers itself, written as SemVer.**
   - Some programs self-report an orderable version: the Client and any OpAMP-aware Managed
     Process. A Package numbered below such a program's version can never reach it.
   - An operator who numbers a Package by hand takes the program's own number.
   - A number with fewer than three numeric components is completed with `.0` (`1.19` becomes
     `1.19.0`).
   - A leading zero is dropped from a numeric component (`24.04.1` becomes `24.4.1`).
   - Both rewrites keep the program's own order.
   - A number that cannot be written as SemVer this way gets a SemVer version that the operator
     chooses in the same order.
   - `opamp-fleetctl package fetch` names a Package by this rule. It fetches the release under
     upstream's own tag. It refuses an upstream number it cannot write this way, naming it.

### The high-water mark

7. **A Supervisor takes its own type, only a SemVer version, and never goes back.** It refuses
   each of the following offers before anything is downloaded:
   - an offered package whose name is not the Supervisor's Agent type;
   - one whose version is not SemVer (clause 2);
   - one whose version precedes the installed one by SemVer precedence;
   - one whose version precedes the high-water mark of the Supervisor's Agent type (clause 8).

   An offer equal to either is not refused on that ground. The Supervisor reports every refusal
   in `PackageStatuses.error_message`. The report names the offered version and the version it
   was compared against. The Client's own update keeps its own rules (clause 21).

8. **The high-water mark is the highest version this Client has installed for each Agent type.**
   - It lives in `<state_dir>/package-high-water.json`, a JSON object that maps an Agent type to
     a version.
   - The Client writes the file readable by its own account alone, through a temporary file and a
     rename.
   - The file is keyed by the Agent type, not by Supervisor name. The signature binds an artifact
     to its Agent type, and a Supervisor takes only its own type (clause 7). So the type is the
     one key that a Server cannot change without a signature the operator never made. A Server
     can change a name by re-adding the Supervisor under another one.
   - Every Supervisor of one type on this Client shares the type's mark.
   - The file sits outside `supervisor_dir`. Its name contains a `.`, which no Supervisor name
     can contain (the instance-name grammar of
     [CLT-installed-service-and-layout](CLT-installed-service-and-layout.md)). So no purge can
     delete it, even where an operator places `supervisor_dir` at `state_dir` itself.
   - The mark rises when a Supervisor reports a package `Installed`, that is, once its program
     has survived the apply grace
     ([PKG-signed-packages-and-delivery §58](PKG-signed-packages-and-delivery.md)).
   - The mark never falls. It does not move on `InstallFailed`. It does not move on the rollback
     of [PKG-signed-packages-and-delivery §59](PKG-signed-packages-and-delivery.md).

9. **The mark is seeded at every start from what is installed.**
   - At startup, each Supervisor's installed-package record with a SemVer version raises its
     Agent type's mark to at least that version.
   - So a Client whose `state_dir` holds no mark file starts with a mark that matches what its
     Supervisors already run, before its first connection. The same holds for a file that was
     deleted.
   - If a write of the file fails, the Client logs a warning and keeps the raised mark in memory.
     The next start seeds the mark again from the record.

10. **An installed-package record whose version is not SemVer is dropped at load.**
    - The Client logs a warning that names the Supervisor and the version, and deletes the
      record. Nothing enters the mark from it.
    - The program in `program/` keeps running.
    - The Agent then reports no `agent_has_version` for the package. A rollout of the SemVer
      republish therefore reaches it as a first rollout
      ([SRV-deployments-and-pinned-rollouts](SRV-deployments-and-pinned-rollouts.md)).

11. **A mark file that cannot be read refuses every Supervisor package.**
    - A mark file may exist but not parse, or map a type to a value that is not SemVer. The
      Client never reads such a file as empty.
    - Startup logs an error naming the file.
    - Every Supervisor then refuses every package offer, and reports it with a reason that names
      the file. The refusal lasts until the operator repairs or deletes the file.
    - The Client keeps its connection, its configurations and its own self-update.

12. **Only the host lowers the mark.**
    - No Server route, no offer, no delivered Supervisor block and no key of `supervisor.toml`
      reads or writes the file.
    - An operator who wants a Supervisor on an older version stops the Client. The operator
      deletes the file, or removes that type's entry from it.
    - The operator also deletes `installed-package.json` of every Supervisor of that type,
      because clause 9 seeds the mark again from those records. Then the operator starts the
      Client.
    - Deleting the whole file resets the marks of every type that no remaining record names.
    - The recommended path needs no host access: release the old content as a new, greater
      version ([SRV-deployments-and-pinned-rollouts](SRV-deployments-and-pinned-rollouts.md)).

13. **A removed Supervisor is purged, and its Agent type's high-water mark stays.**
    - Removal is keyed by name. Only a name absent from the new set is removed. A changed block
      keeps its directory, identity and installed package.
    - The purge runs only after the write succeeded, because a failed write restarts the old set
      from whole directories.
    - The purge deletes `<supervisor_dir>/<name>/` recursively: program, staging, configuration,
      installed-package record and `instance-uid`.
    - A Supervisor later re-added, under the same name or another, is a new Agent, installed
      afresh.
    - The purge does not touch `<state_dir>/package-high-water.json` (clause 8). So whatever the
      re-added Supervisor installs is held to the mark of its Agent type.

### The floor

14. **A floor is a signed statement of an Agent type and a version.**
    - The statement is `opamp-fleet-floor-v1`, the Agent type and the version, one per line, each
      ended by a newline (`fleet_core::package::floor_statement`).
    - The operator signs it with the Ed25519 package key.
    - The version is SemVer by clause 2.
    - The prefix differs from the package statement's `opamp-fleet-package-v1`. So no package
      signature verifies as a floor, and no floor as a package.
    - `opamp-fleetctl package floor --agent-type … --version …` signs it. It prints the
      signature in hex, as `package sign` does.

15. **The Server stores one floor per Agent type and serves them to every member.**
    - On the Operator plane, `PUT /api/v1/package-floors/{agent_type}` with the version and the
      hex signature stores a floor.
    - `GET /api/v1/package-floors` lists the floors.
    - `DELETE /api/v1/package-floors/{agent_type}` removes one.
    - The Server answers `409` to a `PUT` whose version SemVer orders below the stored one for
      that type. A floor is raised, or removed and set anew.
    - Where the Server holds `[packages] verification_key`, it checks each floor when it is
      written. It reports the floor valid or invalid, as it does for a package signature. That
      report is feedback only, since the Client's check decides.
    - The Server stores the floors as it stores its other records, in its data directory or in
      PostgreSQL ([SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md)). In the
      data directory they are the file clause 23 adds to its layout.
    - The Server audits every action.
    - On the Agent plane, `GET /v1/package-floors` answers every admitted member with all floors.
      The answer is a JSON object that maps an Agent type to its version and signature. The route
      stands behind the admission of `/v1/opamp`.

16. **A Gateway serves the floors it holds to the hosts behind it.**
    - A Gateway fetches the floors from its Server when it starts, and then once an hour.
    - It answers `GET /v1/package-floors` on its downstream listener with what it last fetched.
      The route stands behind the handshake and the revocation verdict of its `/v1/opamp`.
    - The Gateway refuses the floors to an enrolling peer.
    - It checks no signature on the hosts' behalf. Each host checks its own.
    - A host behind a Gateway therefore takes a floor only after the Gateway's next fetch. It
      keeps the old floors while the Gateway's fetches fail.

17. **A Client keeps the highest verified floor of each Agent type.**
    - It fetches the floors from its endpoint after its first reply, then once an hour while it is
      connected. It also fetches them before it decides a package offer when its last fetch is
      more than a minute old.
    - It verifies each against `[packages] verification_key`. Per Agent type it keeps the highest
      version that verifies, in `<state_dir>/package-floors.json`. That file is a JSON object that
      maps an Agent type to a version and the signature it came with. The Client writes it
      readable by its own account alone, through a temporary file and a rename.
    - The Client ignores and logs a floor that does not verify, or that orders below the one
      kept. A failed fetch keeps the floors held and is logged. The Client decides an offer
      against the floors held.
    - The file lies outside `supervisor_dir` and its name holds a `.`, so no purge reaches it
      (clause 8).
    - A floor is verified when it is kept, not again when the file is read. So a later change of
      the key does not undo it.
    - A floors file may exist but not parse, or map a type to a value that is not SemVer. The
      Client never reads such a file as empty. It then refuses every package offer, its own
      included, and reports it with a reason that names the file. The refusal lasts until the
      operator repairs or deletes the file.

18. **No package below its type's floor is taken.**
    - A Supervisor refuses an offer whose version SemVer orders below the floor kept for its Agent
      type. It refuses before anything is downloaded. It reports the offer `InstallFailed` with a
      reason that names the version and the floor.
    - The check stands beside the high-water mark and the installed record of clause 7. The
      stricter one decides.
    - An offer of the package the Supervisor already runs is no install. The Supervisor answers it
      as installed, below the floor too (clause 19).

19. **What is installed stays.**
    - A Managed Process whose installed version lies below its type's floor keeps running, and so
      does the Client.
    - A Supervisor reports in its Agent's health that it runs below the floor, naming both
      versions. It takes the next offer at or above the floor.
    - The Client Agent reports no such health. Its version is the running build's, and its next
      update at or above the floor replaces it.
    - The rollback of
      [PKG-signed-packages-and-delivery §59](PKG-signed-packages-and-delivery.md) puts back the
      installed predecessor whatever the floor says, since it takes no offer. The health then
      says so too.

20. **Only the host lowers a floor.**
    - No Server route, no offer, no delivered Supervisor block and no key of `supervisor.toml`
      lowers what `package-floors.json` holds.
    - An operator who wants a Client below a floor stops the Client. The operator removes that
      type's entry from the file, or deletes the file, and starts the Client.
    - The Server's `DELETE` only stops serving a floor to the Clients that have not kept it.

21. **The Client's own floor is the higher of its running build and the floor of its Agent type.**
    - The Client refuses an offered version of its own that is not SemVer (clause 2).
    - It refuses one that orders below the running build
      ([CLT-self-update-one-lifecycle](CLT-self-update-one-lifecycle.md)).
    - It refuses one that orders below the floor kept for its Agent type.
    - It keeps no high-water mark: the Client's Agent type is not a key in
      `package-high-water.json`.
    - The crash-loop pointer move back to the previous version is local and takes no offer. It
      stays as [CLT-self-update-one-lifecycle](CLT-self-update-one-lifecycle.md) decides it.

### The floor in the operator program and the data directory

22. **One program, two command trees.**
    - `opamp-fleetctl package` holds `fetch`, `pack`, `sha256`, `sign`, `keygen` and
      `public-key`, each with the options and output it has. It also holds `floor` as clause 14
      states it.
    - `opamp-fleetctl pki` holds `init`, `server-cert`, `bootstrap-ca`, `status` and
      `p12-extract` as [OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md) states
      them.
    - `opamp-fleetctl --version` prints the version every binary of this project prints
      ([OPS-cargo-decides-product-version](OPS-cargo-decides-product-version.md)).
    - No other program name exists for any of these commands: no alias, no wrapper, no symlink.

23. **The layout of `data_dir` is fixed, and no other is read.** With `store = "fs"`, under
    `data_dir`:

    | Path | One file per | Domain |
    |---|---|---|
    | `configurations/<name>.json` | Configuration, with its retained revisions | Configurations ([SRV-deployments-and-pinned-rollouts](SRV-deployments-and-pinned-rollouts.md)) |
    | `deployments/<name>.json` | Deployment | Deployments |
    | `packages/<agent_type>@<version>.json` | Package: identity and entries, no bytes | Packages ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md)) |
    | `blobs/<sha256>` | artifact, with the filesystem blob store | Blobs ([SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md)) |
    | `agents/<instance_uid>.json` | Agent: report, assignment, labels | Fleet ([SRV-fleet-record-agents-hosts](SRV-fleet-record-agents-hosts.md)) |
    | `hosts/<host>.json` | Host | Hosts |
    | `certificates/<issuer>-<serial>.json` | certificate the Server signed | Certificate register |
    | `revocations.json` | the revocation list | Revocations |
    | `bootstrap/<issuer>-<serial>.json`, `.p12` | bootstrap certificate the Server issued | Bootstrap |
    | `enrolment.json` | the window and its pending requests | Enrolment ([SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md), the enrolment window) |
    | `package-floors.json` | the floor of every Agent type | Package floors (clause 15) |
    | `audit/audit-<first seq>.jsonl` | audit file | Audit |
    | `server.lock` | Server; empty, no record, the file the Server locks | Lock ([SRV-one-server-per-data-dir](SRV-one-server-per-data-dir.md)) |

    - With `store = "postgres"`, `data_dir` holds `blobs/` with the filesystem blob store and
      `server.lock`, and nothing else.
    - The Server accepts there an `audit/` an earlier Server on the filesystem store left, as the
      closed archive of its audit record
      ([SRV-state-stores-contract-pair §27](SRV-state-stores-contract-pair.md)). The Server writes
      nothing into it.
    - Beside a bucket, the Server accepts a `blobs/` an earlier filesystem blob store left. It is
      the place the switch from the filesystem to S3 copies from
      ([SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md)). The Server does not
      create it there.
    - `<issuer>` is the first 16 hex characters of the SHA-256 of the issuer's DER name.
      `<serial>` is the serial in the register's lowercase hex form.
    - Each of the following fails startup, naming the path:
      - a file or directory the layout does not name;
      - a file that does not parse;
      - a file whose name disagrees with its content.
    - A path of the filesystem layout found under a `data_dir` used with `"postgres"` fails
      startup. The message names the path and `server-ha migrate-to-postgres`. `blobs/`,
      `audit/` and `server.lock` are exempt, as the items above admit them.
    - The one other exception is a temporary file the Server's own write left behind. It is a
      regular file whose name ends in `.tmp` and whose rename never happened. The Server removes
      it at startup, since the record beside it is the one before the write.

**Out of scope:** a deliberate downgrade driven by the Server, which
[SRV-deployments-and-pinned-rollouts](SRV-deployments-and-pinned-rollouts.md) leaves undecided; a
list of withdrawn builds by hash; an expiry or a signing time in the package statement; rotating the
package key; a floor per Platform or per Deployment; the floors in the bundled UI, beyond what the
REST API serves; a Server that withholds a floor, which delays it until the Client reaches one that
serves it; raising the mark from a version that a Managed Process reports about itself, as opposed
to one this Client installed; an operator command that lowers a mark; reporting the mark to the
Server; the Gateway refusing to cache a non-SemVer offer, which the Client's refusal decides, as the
Client's signature check decides the rest
([PKG-signed-packages-and-delivery §19](PKG-signed-packages-and-delivery.md)).

## Latitude

None.

## Alternatives considered

- **SemVer only, without a mark.** This closes the `1.19` path. It leaves the purge path open,
  because after a purge and a re-add there is no installed record to compare against, and any
  signed SemVer build of the type is taken. Rejected.
- **A mark per Supervisor name.** A Server that manages the set chooses the name, so it re-adds the
  Supervisor under a new one, and the new name has no mark. Rejected.
- **The mark inside the Supervisor's directory**, the `installed-package.json` record. The purge
  deletes it, and that is the attack. Rejected.
- **Let the purge keep `installed-package.json`.** This is still keyed by name and still bypassed
  by a re-add under another name. It also leaves a record about a program that is gone. Rejected.
- **The installed version alone as the floor, with versions that do not compare taken.** The
  signature still binds such a version, but an operator's `1.19` would be offerable over any
  installed version, and a Supervisor after a purge would take any version. Rejected for the
  rule of clause 7.
- **The running build alone as the Client's own floor, any offered value that is a version
  taken.** A build the operator once signed under a version above the running one, such as a
  long-ago pre-release of a later version, stays installable on every host that never ran it, and
  a Server that is compromised can offer it. Rejected for the floor of its Agent type beside the
  running build, and for SemVer as the test of a version.
- **A lowest allowed version inside the signed package statement.** Each new signature would name
  the oldest version a host may hold afterwards. An old build carries its old signature, which
  states the old minimum. The floor would only take effect once a host had installed something
  newer, and it would need its own persisted store, which is clause 8 again. It would also change
  the signing format and every existing signature. Rejected.
- **A signed floor document with freshness, as in TUF's snapshot and timestamp roles.** It would
  also defeat a Server that withholds a newer floor, but it needs a second key role and a
  timestamp the Client checks. The floor of clause 14 is one statement per type under the one
  package key; withholding only delays it (Out of scope).
- **Server side only: refuse non-SemVer versions and track a floor per host on the Server.** A
  compromised Server is the threat, and it would not enforce its own floor. Rejected as the only
  defence. The Server-side refusal of clause 1 stays, as feedback to the operator.
- **Refuse a non-SemVer offer on the Client only.** This is safe, but the Server would still create
  Packages that no Client takes, and the operator would learn this only from the Agents' refusals.
  Rejected in favour of refusing on both ends.
- **Fail the Server's startup on a stored non-SemVer Package.** This is loud, but it leaves the
  operator with a Server that does not start, and with assignments that pin a Package nothing can
  delete while the Server is down. Keeping the Package read and inert (clause 3) is just as safe,
  because the Client refuses it. Rejected.
- **Rename a stored `1.19` to `1.19.0`.** The signature covers the version string, so a rename
  voids every signature on the Package. Rejected.
- **A signed list of withdrawn builds by hash.** It is exact, but the operator must know and name
  every bad build, and the list only grows. A floor names one version and covers every build below
  it, known or not. Not taken; it stays possible beside a floor.
- **A signing time in every package statement and a signed cut-off date.** It would also catch
  builds whose version nobody remembers, but it changes the package statement
  ([PKG-signed-packages-and-delivery §52](PKG-signed-packages-and-delivery.md)), and every signature
  the fleet holds would have to be made again. Rejected.
- **Rotating the package key.** It removes every old signature at once, and with it every good one.
  It is a fleet-wide operation with no counterpart in the Client. Rejected as the way to withdraw
  one build.
- **Carrying the floor in the package offer**, as an extra entry of `packages_available` under a
  reserved name. It needs no route, but it gives a protocol field a second meaning that another
  OpAMP implementation would read as a package. Rejected.
- **A `CustomMessage`.** It is `[Development]` in the Baseline and not implemented here
  ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md) rejects it for the
  revocation list for the same reason). Rejected.
- **A floor file on the host alone.** It needs no Server, but every host would need configuration
  management the fleet does not have. Rejected.
- **A floor the Server may lower by a later signed statement with a sequence number.** A floor that
  only rises cannot be turned back by a compromised Server replaying an old statement, and the host
  can still lower it. Rejected.
- **Stopping a Managed Process below the floor.** A floor set too high would stop every Agent of
  its type across the fleet. Rejected; the health names the case instead.
- **Refusing every offer while the floors cannot be fetched.** A Server or Gateway that is briefly
  unreachable would stop every update. Rejected; the kept floors decide.

## Sources / Prior art

- The code read for the version rule and the mark:
  - `crates/fleet-agent/src/supervisor/agent/packages.rs`, the Supervisor's version check of an
    offer, against `installed_package`.
  - The installed-package record in `installed-package.json` in the Supervisor's own directory
    (`crates/fleet-agent/src/platform/storage.rs`; `crates/fleet-agent/src/supervisor/mod.rs`).
  - `crates/fleet-core/src/version.rs` (`precedence`), which returns `None` when either side does
    not parse.
  - `crates/fleet-server/src/domain/packages.rs` (`validate_identity_token`, `PackageId::new`), the
    one gate every write and every load goes through.
  - `crates/fleet-agent/src/reconfigure.rs` (`purge_removed`), which deletes the whole Supervisor
    directory.
  - `crates/fleet-agent/src/packages/update/installer.rs`, the self-update's refusal of a value that
    does not parse and of a lower version.
  - `crates/fleet-agent/src/supervisor/process.rs` (`is_semver`), the leading-zero rule of SemVer
    item 9 that `parse` does not hold.
  - `crates/fleet-protocol/src/package.rs`, the signed statement.
  - `crates/fleet-agent/src/config/mod.rs`, the Supervisor name grammar, which has no `.`.
- Semantic Versioning 2.0.0: item 2, a normal version is `X.Y.Z` of non-negative integers without
  leading zeros; item 9, a numeric pre-release identifier has no leading zero; item 10, build
  metadata is ignored in precedence; item 11, precedence compares major, minor and patch, then
  pre-release, and a pre-release ranks below its release. Recalled, not re-read for this record.
- The Update Framework (TUF) specification, the client workflow and the *rollback* and *freeze*
  attacks it names: a repository that serves validly signed but outdated metadata or packages,
  which TUF answers with version numbers that only rise and a signed timestamp. Recalled, not
  re-read.
- Android Verified Boot, *rollback protection*: a rollback index kept on the device, in
  tamper-evident storage outside the image it protects, that only rises, below which no signed
  image boots. It is the same split as clause 8: the floor does not live where the attacker can
  reset it. Recalled, not re-read.
- Mozilla's add-on and Chrome's extension blocklists, as the alternative of withdrawing builds by
  identity. Recalled, not re-read; cited for their shape, not for detail.
- Google Update's `RollbackToTargetVersion`: with the policy unset, a version higher than the one
  available is left alone.
- `docs/HARDENING.md`, its list of what a compromised Server cannot do.

## Consequences

- Positive: a compromised Server cannot move a Supervisor's Agent type below the highest
  version this Client has installed for it. Neither purging and re-adding the Supervisor nor a
  non-SemVer label gets past the refusal. The Supervisor path and the self-update path follow the
  same version rules.
- Positive: an operator can keep any build below a version off the whole fleet with one signature,
  without knowing which builds exist, the Client's own updates included. A compromised Server can
  neither forge nor lower a floor, so an old build signed under a version above a host's mark is
  refused once its type's floor is above it.
- Negative / trade-offs:
  - **Residual:** an old build signed under a version above both the mark and the floor is still
    taken. An operator who does not want such a build reachable raises the floor above it or
    deletes its Package.
  - **A mistaken high version sticks.** If a host installs a Package numbered by mistake, such as
    `100.0.0`, it refuses everything below that until an operator lowers the mark on that host
    (clause 12). The way back without host access is a Package under a version above the mistake.
    A floor set too high cannot be taken back from the Server either: each host is
    lowered by hand, or the operator releases the old content as a new, greater version.
  - **Two Supervisors of one type share a floor.** On one Client, a new Supervisor of a type cannot
    be started on an older version than another Supervisor of that type has had.
  - **The mark and the floors outlive a reinstall.** `service uninstall` keeps `state_dir`
    ([CLT-installed-service-and-layout](CLT-installed-service-and-layout.md)), so reinstalling
    the Client keeps them. Removing `state_dir` removes them, together with the Client's identity.
  - **A floor can be withheld.** It takes effect on a host only once a Server or Gateway that
    serves it has been reached, and behind a Gateway only after the Gateway's next fetch.
  - One more signed statement, store, route and file under `state_dir`. Every Client asks for the
    floors once an hour, and before an offer at most once a minute. The floors' store is part of
    the PostgreSQL schema. With the filesystem store it is a file that a Server without the floors
    does not name, so such a Server refuses to start on the data directory until the file is moved
    away.
  - **Non-SemVer content:** a Server with a stored non-SemVer Package starts, warns about each
    one, and offers it only where an assignment already pins it; a Client refuses those offers.
    The operator republishes such content under a SemVer version (`1.19` becomes `1.19.0`), signs
    it again and rolls it out; an Agent whose record named the old version reaches that rollout as
    a first rollout (clause 10). A script that creates Packages under non-SemVer versions gets
    `400`.
- Follow-ups: the floors in the bundled UI; a list of withdrawn builds beside the floor; rotating
  the package key; whether a Managed Process's self-reported version raises the mark; an operator
  command that lowers a mark on a host.

## Enforcement

Tests that carry `Verifies: PKG-versions-high-water-mark-floor`:

- **fleet-core**, in [`version.rs`](../../crates/hivevm-release/src/version.rs) and
  [`package.rs`](../../crates/fleet-protocol/src/package.rs):
  - The SemVer predicate takes `1.2.3`, `1.19.0` and `1.2.3-rc.1+abc`. It refuses `1.19`,
    `24.04.1`, `v1.2.3`, `1.0.0-01`, `nightly` and a value of 65 characters
    (`a_package_version_is_semver`, clauses 1, 2).
  - An upstream number is written as SemVer in its own order
    (`an_upstream_number_is_written_as_semver_in_its_own_order`, clause 6).
  - The floor statement is the three lines of clause 14
    (`the_floor_statement_is_the_prefix_the_type_and_the_version`).
- **Server routes** (clause 1): `PUT /api/v1/packages/otelcol/1.19` is answered `400` with a text
  naming SemVer. `PUT /api/v1/packages/otelcol/1.19.0` creates the Package. The tests:
  `a_package_is_created_only_under_a_semver_version` in
  [`tests/packages.rs`](../../crates/fleet-server/tests/packages.rs), and
  `a_write_takes_a_semver_version_and_a_load_any_token` in
  [`packages.rs`](../../crates/fleet-server/src/domain/packages.rs).
- **Server store** (clause 3):
  - A store holding a Package `otelcol@1.19` opens and warns, naming the Package. That Package is
    no candidate for an Agent that reports nothing
    (`a_stored_package_whose_version_is_not_semver_loads_and_is_no_candidate` in
    [`packages.rs`](../../crates/fleet-server/src/domain/packages.rs)).
  - An entry write, a signature write and adding it to a Deployment are each answered `400`. Its
    `DELETE` succeeds while nothing pins it
    (`a_stored_package_whose_version_is_not_semver_takes_no_write_and_can_be_deleted` in
    [`tests/packages.rs`](../../crates/fleet-server/tests/packages.rs)).
  - An Agent record whose assignment pins it loads, and that Agent is still offered the Package
    (`an_assignment_pinning_a_non_semver_package_loads` in
    [`fs/agents.rs`](../../crates/fleet-server/src/stores/fs/agents.rs)).
- **Server floors** (clauses 15, 23). These tests show the following:
  - `PUT`, `GET` and `DELETE` of `/api/v1/package-floors` work in both stores. A `PUT` below the
    stored floor is answered `409`.
  - The Server reports its check against `[packages] verification_key` and never refuses on it. A
    package signature is reported as no floor.
  - Every change is audited, and the floors' file is part of the `data_dir` layout.
  - `GET /v1/package-floors` is admitted as `/v1/opamp` is. It is refused to a revoked
    certificate and to an enrolling host.

  The tests:
  - `a_floor_is_raised_and_never_lowered` and `a_floor_signature_is_checked_and_never_refused`
    in [`floors.rs`](../../crates/fleet-server/src/domain/floors.rs);
  - `the_floor_port_contract_holds_on_postgres` and
    `the_floor_port_contract_holds_on_the_filesystem` in
    [`postgres/floors.rs`](../../crates/fleet-server-ha/src/stores/postgres/floors.rs);
  - `a_floor_is_put_listed_raised_never_lowered_and_deleted` and
    `every_change_of_a_floor_is_audited` in
    [`tests/packages.rs`](../../crates/fleet-server/tests/packages.rs);
  - `the_floors_file_is_part_of_the_layout` in
    [`fs/mod.rs`](../../crates/fleet-server/src/stores/fs/mod.rs);
  - `the_floors_are_handed_to_a_member_and_refused_to_a_revoked_certificate` and
    `the_floors_are_refused_to_an_enrolling_host` in
    [`tests/mutual_tls.rs`](../../crates/fleet-server/tests/mutual_tls.rs);
  - `a_floor_set_on_one_instance_is_served_by_the_other`,
    `a_gateway_whose_instance_stopped_serves_the_list_and_the_floors_the_other_holds` and
    `an_instance_with_an_older_floor_in_memory_cannot_lower_the_stored_one` in
    [`tests/instances.rs`](../../crates/fleet-server-ha/tests/instances.rs);
  - `the_openapi_document_describes_the_contract` in
    [`tests/rest_api.rs`](../../crates/fleet-server/tests/rest_api.rs).
- **Server layout** (clause 23): a `data_dir` holding `agents/`, or `package-floors.json`, used
  with `store = "postgres"` fails startup naming `server-ha migrate-to-postgres`. An old `audit/`
  is kept as the archive, and the Server creates none
  (`a_data_dir_beside_the_database_holds_the_blobs_alone` in
  [`fs/mod.rs`](../../crates/fleet-server/src/stores/fs/mod.rs)).
- **opamp-fleetctl** (clauses 4, 6, 14, 22):
  - `package sign --version 1.19` fails naming the version, without reading the key file. So does
    a signing file with an entry at `1.19`
    (`sign_refuses_a_version_that_is_not_semver_before_reading_the_key` in
    [`package.rs`](../../crates/fleet-tools/src/package.rs)).
  - `package floor` signs the floor statement and refuses a version that is not SemVer
    (`floor_signs_the_floor_statement_and_refuses_a_version_that_is_not_semver` in
    [`package.rs`](../../crates/fleet-tools/src/package.rs)).
  - `package fetch` turns upstream `1.19` into the Package version `1.19.0` and fetches tag
    `1.19` (`fetch_names_the_package_in_semver_and_fetches_upstreams_tag` in
    [`fetch.rs`](../../crates/fleet-tools/src/fetch.rs)).
  - The `package` tree names `floor`. `opamp-fleetctl pki --help` lists `p12-extract` among
    exactly the commands clause 22 names
    (`the_program_has_two_trees_holding_the_operator_commands` in
    [`main.rs`](../../crates/fleet-tools/src/main.rs)).
- **Client, own type and older versions** (clause 7):
  `a_package_for_another_type_or_an_older_version_is_refused` in
  [`supervisor/agent.rs`](../../crates/fleet-agent/src/supervisor/agent.rs).
- **Client, non-SemVer offer** (clause 7): a Supervisor with no installed record and no mark
  refuses an offer at `1.19`. Nothing is downloaded, and `error_message` names the version
  (`a_supervisor_refuses_an_offer_whose_version_is_not_semver` in
  [`supervisor/agent.rs`](../../crates/fleet-agent/src/supervisor/agent.rs)).
- **Client, purge and re-add** (clauses 8, 13): a Supervisor `a` of type `otelcol` installs
  `0.110.0`. A set without `a` purges it. A set that adds `b` of type `otelcol` follows, and so
  does one that adds `a` again. Each re-added Supervisor refuses `0.109.0`, naming the mark. It
  takes `0.110.0+other` and `0.111.0`
  (`a_purged_and_re_added_supervisor_is_held_to_its_types_mark` in
  [`reconfigure.rs`](../../crates/fleet-agent/src/reconfigure.rs)).
- **Client, when the mark rises** (clause 8): a failed apply rolls back to the predecessor. It
  leaves the mark where it was, and the predecessor runs. An `Installed` raises the mark. The
  Client writes the mark readable by its own account alone. The test is
  `the_mark_rises_only_when_a_package_is_installed` in
  [`supervisor/agent.rs`](../../crates/fleet-agent/src/supervisor/agent.rs).
- **Client, seeding** (clause 9): with no mark file and an installed record at `0.110.0`, an offer
  at `0.109.0` is refused after a restart
  (`the_start_seeds_the_mark_from_the_installed_records` in
  [`supervisor/mod.rs`](../../crates/fleet-agent/src/supervisor/mod.rs)).
- **Client, unreadable mark file** (clause 11): with a mark file that does not parse, every
  Supervisor offer is refused, naming the file. The Client still connects
  (`an_unreadable_mark_file_refuses_every_supervisor_package` in
  [`supervisor/mod.rs`](../../crates/fleet-agent/src/supervisor/mod.rs)).
- **Client, lowering the mark on the host** (clause 12): the mark entry and the type's installed
  records are deleted while the Client is stopped. An offer at `0.109.0` is then taken
  (`the_host_lowers_the_mark_by_deleting_the_entry_and_the_records` in
  [`supervisor/mod.rs`](../../crates/fleet-agent/src/supervisor/mod.rs)).
- **Client, old record** (clause 10): an installed record at `1.19` is dropped at load with a
  warning, and the Agent reports no `agent_has_version`
  (`an_installed_record_whose_version_is_not_semver_is_dropped_at_load` in
  [`supervisor/agent.rs`](../../crates/fleet-agent/src/supervisor/agent.rs)).
- **Client, floors** (clauses 17 to 21). These tests show the following:
  - A floor that does not verify, a package signature among them, is ignored. So is one lower
    than the kept one.
  - A failed fetch keeps the kept floors.
  - An unreadable `package-floors.json` refuses every offer, the Client's own included.
  - A Supervisor refuses an offer below its type's floor before downloading and reports
    `InstallFailed`. It answers an offer of what it runs as installed.
  - A Managed Process below the floor keeps running and its health says so. A rollback to a
    predecessor below the floor still happens.
  - The self-update refuses a version below its type's floor.

  The tests:
  - `a_floor_that_does_not_verify_or_orders_below_the_kept_one_is_ignored`,
    `a_failed_fetch_keeps_the_kept_floors`,
    `a_kept_floor_is_not_verified_again_when_the_file_is_read` and
    `an_unreadable_floors_file_answers_every_floor_with_its_name` in
    [`floors.rs`](../../crates/fleet-agent/src/packages/floors.rs);
  - `unreadable_floors_refuse_every_supervisor_offer`,
    `a_supervisor_refuses_an_offer_below_its_floor_and_reports_install_failed`,
    `an_offer_of_what_runs_below_the_floor_is_answered_as_installed`,
    `a_managed_process_below_its_floor_keeps_running_and_its_health_says_so` and
    `a_rollback_to_a_predecessor_below_the_floor_still_happens` in
    [`supervisor/agent.rs`](../../crates/fleet-agent/src/supervisor/agent.rs);
  - `a_queued_download_below_a_floor_raised_since_is_refused` in
    [`engine.rs`](../../crates/fleet-agent/src/engine.rs);
  - `the_self_update_refuses_a_version_below_its_types_floor` in
    [`update/installer.rs`](../../crates/fleet-agent/src/packages/update/installer.rs);
  - `a_signed_package_below_the_floor_the_server_serves_is_refused` in
    [`tests/packages_e2e.rs`](../../crates/fleet-agent/tests/packages_e2e.rs).
- **Gateway floors** (clause 16): a host behind a Gateway receives the floors the Gateway last
  fetched, behind the downstream admission. An enrolling peer is refused them. The tests:
  `a_host_behind_the_gateway_is_handed_the_floors_it_fetched_behind_the_admission` in
  [`tests/gateway_revocation_e2e.rs`](../../crates/fleet-agent/tests/gateway_revocation_e2e.rs),
  and `a_gateway_refuses_the_floors_to_an_enrolling_peer` in
  [`tests/gateway_enrolment_e2e.rs`](../../crates/fleet-agent/tests/gateway_enrolment_e2e.rs).
- **Self-update** (clause 21): `install_refuses_a_downgrade`,
  `install_refuses_a_version_that_is_not_semver` and
  `the_probe_refuses_an_offer_that_is_not_a_version` in
  [`update/installer.rs`](../../crates/fleet-agent/src/packages/update/installer.rs).
