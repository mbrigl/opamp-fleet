# SRV-state-stores-contract-pair: The Server's state lives under one data directory or in PostgreSQL and S3, one store per domain, an approval records its certificate with its decision, and the schema drops a column only a release after none names it

- **Status:** 🟢 accepted
- **Date:** 2026-12-05
- **Deciders:** Markus Brigl
- **Applies to:** every storage port in `crates/fleet-server/src/` (`agent_store.rs`, `configs.rs`, `deployments.rs`, `packages.rs`, `blobs.rs`, `bootstrap.rs`, `enrolment.rs`, `revocation.rs`, `audit.rs`) and every adapter under `crates/fleet-server/src/stores/fs/`, `crates/fleet-server-ha/src/stores/postgres/` and `crates/fleet-server-ha/src/stores/s3.rs`, the embedded schema and its migrations, the wiring in `crates/fleet-server/src/lib.rs`, `crates/fleet-server/src/program.rs`, `crates/fleet-server/src/files.rs` and `crates/fleet-server-ha/src/shared.rs`, `data_dir`, the `[blobs]` and `[database]` sections and the `[audit]` keys `max_file_bytes`, `keep_files` and `retain_days` of `server.toml` and their parsing in `crates/fleet-server/src/config.rs` and `crates/fleet-server/src/stores/sections.rs`, `config/server.toml`, the `server migrate`, `server-ha migrate-to-postgres` and `server-ha blobs-to-s3` commands, the `object_store`, `tokio-postgres`, `deadpool-postgres` and `tokio-postgres-rustls` dependencies in `Cargo.toml` and `deny.toml`, the S3 and PostgreSQL adapters' tests and the CI jobs that run them, the rustfs and postgres services in `observability/compose.yaml` and their forward into the Dev Container, the approval of an enrolment request in `crates/fleet-server/src/fleet/approval.rs` and `crates/fleet-server/src/operator_plane/api/enrolment.rs` and the audit entries it writes, `docs/ARCHITECTURE.md`, and every document that names where the Server keeps its state

## Context

### The Server's state and its stores

The Server's state has three parts:

- its records: Configurations with their revisions, Deployments, Package records, Agents with
  their labels and assignments, Hosts, the certificate register, the revocation list, bootstrap
  entries with their PKCS#12 files, and the enrolment window with its queue;
- its audit record;
- the bytes of its Packages' artifacts.

G-19 asks that the operator chooses where they live. The artifacts live under the data directory
or in an S3-compatible object store, the records under the data directory or in PostgreSQL. An
Agent receives the same verified bytes either way, through the Server, and the fleet never reaches
a store itself. G-2 asks the Server to report each connected Agent's state through its REST API,
and what it reports must outlast a restart.

Each store is a port with adapters ([DEV-ports-and-adapters](DEV-ports-and-adapters.md)). A port
speaks in domain types, and what must hold together is one call. Integrity rules are port queries:
whether a Package is assigned, whether a Deployment pins a Package, which revisions are still
referenced. A database adapter can then enforce them without in-memory scans. A rollout writes
revisions and assignments that must hold together.

What a port stores is secret-bearing whatever the backend
([SRV-fleet-record-agents-hosts §5](SRV-fleet-record-agents-hosts.md)): effective configurations,
bootstrap PKCS#12 files, the certificate register. Q-1 forbids sending a credential or a package
unencrypted beyond the loopback. That holds for the Server's traffic to its database and its object
store as much as for an Agent's. Q-3 bounds what a new dependency may bring:
[SEC-tls13-transports-bounded](SEC-tls13-transports-bounded.md) keeps the TLS
stack on rustls with *ring*, without `aws-lc-rs` and without OpenSSL, and TLS 1.3 alone. Q-2 caps
every wait, connection count and queue a peer can grow; on PostgreSQL that includes what the Agent
adapter keeps of its commits for the reads in flight, which an Agent's reports can grow.

The artifacts are the largest part of the state. One entry of 1 GiB is allowed
(`max_package_size_bytes`), and the fleet's software multiplies that. On the Server's host they
share a disk with the audit record and the register, are backed up with them, and bind the Server
to one machine. Files bind the records to one host and one disk too. A backup is a copy of a
directory taken while the Server writes into it, and nothing but the Server reads the records
consistently. So the Server also keeps its state in stores the operator runs, on which several
instances serve one fleet:

- every record store in PostgreSQL;
- the artifacts in S3-compatible storage, content-addressed and immutable, streamed through the
  Server in both directions;
- the password read from a file, and the connection verified against the database's certificate
  and host name.

Several Server instances on one database or one bucket raise their own questions: presence,
leases, notifying the other instances.
[SRV-instances-share-one-database](SRV-instances-share-one-database.md) answers them.

An installation of the older layout keeps its trust data. Starting empty would lose the revocation
list, and a revoked certificate would be admitted again. The Server reads no older store shapes.

A reader without this record would expect several things that it decides against:

- that S3 and PostgreSQL replace the filesystem;
- that the Server hashes every stored object again at startup, as it hashes every file;
- that the Server creates its database;
- that both record stores keep the whole fleet in memory, or that neither does; clause 3 decides
  that the Server on files answers from memory, and the instances on PostgreSQL from the database;
- that the stores' endpoints and options come from the `AWS_*` and `PG*` environment variables, as
  their clients read them by default.

### An approval and its certificate

An approval signs a certificate, which is then recorded in three places: the register, the Host the
approval mints, and the decision on the request, which hands the certificate to its host. Written
one after the other, each committed on its own, a decision that fails after the other two leaves a
valid certificate in the register that nobody holds. Beside it stands a Host with no binding, and
the request still waits. Approved again, it is signed a second time for the same key.

On PostgreSQL the commit of a decision fails on a lost connection or on the bound of a call. It
also fails when a commit elsewhere on the database server holds the notification lock longer than
the session's `lock_timeout`, the bound clause 24 puts on each wait for a lock. The audit record
cannot be written with the decision. One writer task per instance gives every entry its place in
the chain of its lease ([SEC-audit-records-chained](SEC-audit-records-chained.md)) and writes
the entries in batches. An entry is accepted before the act it records
([SEC-audit-records-chained §5](SEC-audit-records-chained.md)).

### The schema

On PostgreSQL the Server applies its schema itself, and several instances serve one database.
During a rolling update, instances of a release and of the release after it serve side by side
([SRV-instances-share-one-database §16](SRV-instances-share-one-database.md)). Three facts of
PostgreSQL bind a change of the schema:

- A column the newer release removes fails every statement of the older one that still names it.
- A column that is `NOT NULL` without a default fails every `INSERT` of a release that no longer
  names it.
- A default changes no stored row. PostgreSQL applies it only to later inserts and updates.

## Decision

We will keep the Server's state in stores the operator chooses, one per domain, and record an
approved certificate with its decision.

- The records live under one `data_dir` or in one PostgreSQL database.
- The artifact bytes, kept by their SHA-256, live under `data_dir` or in one bucket of an
  S3-compatible object store.
- Each store sits behind a port shaped for a database or an object store.
- The operator chooses both stores in `server.toml`.
- The Server reaches each external store over TLS 1.3, configured in its own configuration alone.
- An offline command moves an old layout.

1. **One key chooses the record store; `data_dir` holds what is kept on the Server's disk.**
   - `[database] store` is `"fs"`, the default, or `"postgres"`. Any other value fails startup,
     naming the key. `server-ha` offers both, in production. `server` offers `"fs"` alone and
     refuses the other, naming `server-ha`
     ([SRV-ha-server-own-crate §5](SRV-ha-server-own-crate.md)).
   - `data_dir` (default `fleet-data`) is where the Server keeps what it keeps on its own disk.
     - With `"fs"` it holds every record, the audit record among them.
     - With `"postgres"` and the filesystem blob store it holds the blobs, beside them
       `server.lock`, and no record. The audit record is then in the database (clause 12).
     - Its layout is fixed
       ([PKG-versions-high-water-mark-floor](PKG-versions-high-water-mark-floor.md)).
   - With `"postgres"` and `[blobs] store = "s3"` the Server keeps nothing on its own disk.
     - It creates no `data_dir`. A configuration that names one fails startup, naming the key.
     - It reads its configuration, its TLS files and its secret files, all of them read-only.
     - It writes to no file.
     - The Server's image therefore names no data directory. An operator gives one to a Server in
       the image that keeps state on its disk
       ([OPS-releases-glibc-floor-installers §16](OPS-releases-glibc-floor-installers.md)).
   - `config_dir` and `packages_dir` do not exist. A `server.toml` that names either fails
     startup, naming the key and the program's command `migrate`.
   - The Server creates every directory under `data_dir` with mode `0700`. It writes every file
     with mode `0600`. So only the Server's account reaches them.
     - These are Unix modes, as the Server ships on Linux only.
     - Built for Windows, the Server sets no ACL, so `data_dir` keeps the access its parent
       directory hands down. The operator restricts it to the Server's account there, as no
       installer exists for the Server on Windows.
   - The Server writes every file through a temporary file and a rename. `server.lock` is
     created in place ([SRV-one-server-per-data-dir §1](SRV-one-server-per-data-dir.md)).
   - Where a record answers a security decision, the Server syncs the rename to disk before it
     answers the decision. The register, the revocation list and the audit are such records.

2. **One port per domain, shaped for a database.**
   - Every domain of the `data_dir` layout is a port in its core module. The filesystem adapters
     live under `fs/`. A port speaks in domain types, never in paths.
   - What must hold together is one call to the port.
     - A rollout writes the Agents' assignments and the revisions they pin through one operation.
     - The filesystem adapter writes the revisions before the assignments. A crash then leaves at
       most an unreferenced revision, which the next load collects.
     - A database adapter makes the same call one transaction.
   - An approval is one call to the enrolment port. It writes the register entry of the
     certificate it signed and the Host it mints with its decision (clause 9).
   - Integrity questions are port queries, not scans in the caller. Examples are "is this
     Configuration, Package or Deployment pinned by an assignment?" and "which revisions are
     referenced?". The filesystem adapter may answer them from what it holds in memory.
   - A port never assumes that it is the only writer. Nothing outside the adapter caches its
     records across a request without the adapter's say.
   - A port whose record has parts writes them as parts.
     - A Configuration's revisions are added and removed by hash.
     - A Package's entries are added and removed by platform.
     - A Deployment's members are added and removed by name.
     - A call that decides from what is stored reads it in its own transaction and locks the row.
       Examples are the revisions a Configuration keeps and a floor that is never lowered.
     - A database adapter deletes no part the call does not name.
   - Five ports speak per entry: the enrolment window, its queue, the certificate register, the
     revocation list and the Hosts.
     - Their calls revoke or lift one entry, register or remove one certificate, write one Host,
       or bind one `instance_uid`.
     - Their calls queue, decide or expire one request, or open or close the window.
     - The filesystem adapter may write a whole file for each call, as one Server is its only
       writer.
     - A database adapter changes the rows the call names and no other. It deletes nothing the
       call does not name.

3. **On the filesystem store the Server answers from memory; on PostgreSQL from the database.**
   - With `store = "fs"` there is one Server. It loads every record through its port at startup
     and answers from memory. It writes through the port before an act is answered, as
     [SRV-fleet-record-agents-hosts §4](SRV-fleet-record-agents-hosts.md) states.
   - With `store = "postgres"` an instance holds in memory only the Agents it carries.
     - The Operator plane reads the fleet from the database
       ([SRV-instances-share-one-database §8](SRV-instances-share-one-database.md),
       [SRV-instances-share-one-database §13](SRV-instances-share-one-database.md)).
     - It reads through the port's `get` and `query`
       ([SRV-fleet-record-agents-hosts §2](SRV-fleet-record-agents-hosts.md)) and its `query_page`
       and `reported_values` ([API-lists-paged-by-cursor §9](API-lists-paged-by-cursor.md)).
     - An instance, too, writes through the port before an act is answered.

4. **The filesystem adapter keeps one JSON file per Agent, `data_dir/agents/<instance_uid>.json`;
   the PostgreSQL adapter keeps one row per Agent.**
   - The directory is created with mode `0700`. Writes go through a temporary file and an atomic
     rename.
   - Every file is loaded at startup. A file that does not parse fails startup, naming it.
   - The envelope is this adapter's format.
     - Scalars, the labels and the effective-configuration text are readable JSON.
     - The wire-typed fields are protobuf bytes in base64. The Baseline already governs that
       encoding's compatibility rules, so a field upstream adds round-trips unread.
   - The envelope carries a `version`. A version this Server does not write fails the load. The
     Server does not guess at it.
   - The PostgreSQL row holds the same fields, the wire-typed ones as `bytea` (clause 21).
     - Startup reads the assignments alone. One that does not decode fails startup, naming its
       `instance_uid`.
     - Any other field of a row that does not decode fails the read that meets it, naming its
       `instance_uid`.

5. **Configurations persist one record each.**
   - With the filesystem store each is `data_dir/configurations/<name>.json`.
     - It is written through a temporary file and an atomic rename, and loaded at startup.
     - `DELETE` removes the file.
     - A file that does not parse fails startup, naming it.
   - With PostgreSQL each is a row, with its revisions in rows of their own. `DELETE` removes them
     in one transaction.
   - [SRV-deployments-and-pinned-rollouts](SRV-deployments-and-pinned-rollouts.md) decides what the
     record holds besides the saved fields: the revisions a rollout pins.

6. **The Package store's layout is fixed, and no other is read.**
   - With the filesystem store a Package is `packages/<agent_type>@<version>.json`. It holds the
     Package's identity and every entry's metadata, the hash of its blob included.
   - The Deployments are in `deployments/`.
   - A loose file, or one that does not parse, fails startup, naming the path. Skipping it would
     open a store that merely looks empty.
   - With PostgreSQL a Package and its entries, and each Deployment, are rows of the Server's
     schema. A row that does not decode fails startup, naming it.
   - With either store the bytes are in the blob store.

7. **The store is the Server's only source of software.**
   - The Package records in the Server's record store and the chosen blob store hold every
     Package. The REST API manages them, and the Server restores them at startup.
   - The Server declares `OffersPackages` and `AcceptsPackagesStatus` only while the store holds a
     Package. An undeclared capability is never exercised.
   - The directories under `data_dir` are `0700` and every file `0600` (clause 1).

8. **An operator opens an enrolment window for a bounded time, and it is closed by default.**
   - `POST /api/v1/enrolment/window` with `{"open_for_secs": n}` opens the window, or moves its
     end to `n` seconds from now. `n` runs from 1 to 86400. The Server answers anything else
     `400`.
   - `GET /api/v1/enrolment/window` reports whether the window is open and until when.
   - `DELETE /api/v1/enrolment/window` closes it early.
   - The enrolment port persists the window's end and its pending requests before the act that
     changes them is answered.
     - With the filesystem store they are in `data_dir/enrolment.json`, with PostgreSQL in the
       database.
     - An approved request is persisted with its certificate.
     - A pending move is persisted with its `kind`, the renewed certificate and that certificate's
       end, in `data_dir/enrolment.json` and in the PostgreSQL table
       ([SEC-post-quantum-hybrid §43](SEC-post-quantum-hybrid.md)). The migration that
       adds them to the table names the release before it as the oldest Server that understands it
       ([SRV-instances-share-one-database §16](SRV-instances-share-one-database.md)).
     - A restart keeps an open window open until its end and keeps its requests.
     - A window whose end has passed is closed when it is loaded.
   - When the window closes, the Server closes every enrolment connection.
     - Every pending enrolment request expires, an approved one whose certificate the host has not
       yet collected included. That host enrols again in the next window.
     - A pending move outlives the window. It expires as
       [SEC-post-quantum-hybrid §43](SEC-post-quantum-hybrid.md) decides.
     - The rejected keys outlive the window. The same port persists them
       ([SEC-enrolment-bootstrap-or-token §27](SEC-enrolment-bootstrap-or-token.md)).

9. **The Server keeps a register of what it signed.**
   - For each certificate the register holds:
     - issuer, serial and subject;
     - the SHA-256 fingerprint of its public key;
     - `not_after`;
     - the `instance_uid` of the message that carried the CSR;
     - its host
       ([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md));
     - on a renewal, the certificate it renewed, its **predecessor**.
   - The predecessor is the certificate the CSR's renewal proof names
     ([CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md)).
     - The register names a registered certificate as a predecessor only when the renewed
       certificate carries the key the entry holds.
     - A new entry's Host and subject values come from the predecessor's entry.
     - The human chose these two rules on 2026-12-05
       ([SEC-post-quantum-hybrid §43](SEC-post-quantum-hybrid.md)).
     - Without a proof it is the certificate the connection presented, which is never a Gateway
       host's.
     - It is never the `instance_uid` the message names. That value is self-asserted, and a chain
       must not be left on its say-so.
   - A proof is checked against the client CA and its key, so it holds through a Gateway too.
     Behind a Gateway a certificate is renewed only with a proof, in its own chain and host.
   - An enrolment has no predecessor and is the root of its chain.
   - An issuer is identified by the SHA-256 of its DER-encoded name. So no text form of a name can
     fail to match.
   - The register lives in `data_dir/certificates/`, one file per certificate, with the
     filesystem store. With PostgreSQL it is one row per certificate. Each entry is written before
     the certificate is offered.
   - An approval's entry, and the Host it mints, are written with the decision on its request. A
     decision that is not written therefore leaves neither.
     - With PostgreSQL they are written in the transaction that decides the request. That
       transaction holds the request's row from before the signature until it commits.
     - A decision asked through another instance while one holds the request's row signs nothing and
       decides nothing. That instance answers it `409`: a rejection at once, an approval once its
       wait for the row outlasts `lock_timeout`. Once the request is decided, it answers `404`.
     - With the filesystem store the decision is written first, then the entry and the Host. The
       certificate is offered once both are written.
     - On the filesystem store an entry that cannot be written takes the decision back.
     - At startup, a request found decided whose certificate the register does not hold waits
       again.
     - The Server's memory takes the entry and the Host up once the decision is written.
     - A request whose decision was not written still waits. Approved again, it is signed anew.
     - The certificate signed before is then recorded only in the audit record, and was never
       offered.
   - On PostgreSQL, when the transaction of a decision fails, the instance tells a refusal from an
     outcome it does not know.
     - A refusal is an answer of the database server to the UPDATE that writes the decision, or an
       ERROR it answers to the COMMIT. The transaction was rolled back, and the instance rolls the
       signature back.
     - Any other failure leaves the outcome unknown. Such failures are:
       - a lost connection, or the bound of a call;
       - a FATAL or a PANIC at the COMMIT, which may end a backend whose commit is already
         durable;
       - an error of any other statement of the transaction.
     - On an unknown outcome the instance reads the request back under a share lock on its row.
       The lock waits until the transaction that decided the request has ended.
     - Decided with the certificate this instance signed, the commit landed and the approval
       stands.
     - Waiting, or decided with another certificate, the instance rolls the signature back.
     - A read back that fails, or waits out its bound, leaves the outcome unknown.
     - Unless the approval stands, the request waits, and the approval answers that it was not
       written.
   - The audit record names each signature and what came of it
     ([SEC-audit-records-chained](SEC-audit-records-chained.md)):
     - `issuance.signed` is recorded before the decision is written. For an enrolment it names the
       request under `request`.
     - `enrolment.approved` is recorded once the decision is written, before the approval is
       answered. It names the certificate under `serial`.
     - `issuance.undecided` carries `serial`, `request` and an outcome. With the outcome
       `rolled_back` it records a signature whose decision was not written. With the outcome
       `unknown` it records one whose request failed to be read back; the register answers for it.
     - A certificate of an enrolment counts as issued where `enrolment.approved` names its serial.
       It counts as not issued where `issuance.undecided` names it with the outcome `rolled_back`.
     - For a signature neither names, and for the outcome `unknown`, the register answers while
       the certificate is valid. The certificate was issued if `GET /api/v1/certificates` lists
       it.
     - A signature neither names follows a crash before or after the decision, or an
       `enrolment.approved` the record failed to take.
     - Nothing in the chain is removed or rewritten for such a signature.
   - The register holds at most 100 000 certificates.
     - It holds at most 10 000 in one chain, below one root, the first certificate the chain
       renews from.
     - It refuses a renewal once fewer than 1 000 places are left. So renewals alone cannot shut
       out an enrolment.
     - A CSR beyond any of these bounds is refused.
   - An entry stays while the certificate, or one renewed from it, is still valid.
     `GET /api/v1/certificates` lists it.

10. **The revocation list is persisted and bounded.**
    - It lives in `data_dir/revocations.json` with the filesystem store and in the database with
      PostgreSQL.
    - It is written before the request is answered, atomically or in one committed transaction,
      and survives a restart.
    - It holds at most 100 000 entries. The Server answers a revocation beyond that `507`.
    - With PostgreSQL the list carries one version, a counter.
      - The transaction of every revocation and every lift increments it.
      - So does the transaction of every change to the register: an entry written for a renewal
        or an approval, and one the prune removes.
      - What [SEC-admission-bootstrap-ca-optional §28](SEC-admission-bootstrap-ca-optional.md)
        revokes depends on the register as much as on the list. An instance that missed the
        notification of an entry therefore finds the version moved.
      - An instance never takes its own next write of the list as naming a register it does not
        hold.
      - Every instance reads the same version. It is the `ETag` of the Gateways' list
        ([SEC-admission-bootstrap-ca-optional §34](SEC-admission-bootstrap-ca-optional.md)). An
        instance compares it at each renewal of its lease
        ([SRV-instances-share-one-database §10](SRV-instances-share-one-database.md)).
    - A certificate entry is dropped with its register entry once neither the certificate nor any
      renewal of it is valid.
    - With PostgreSQL a register entry is removed only while the database holds no valid
      certificate renewed from it. That holds whatever the register of the pruning instance holds.
    - An entry for a certificate the register never held stays until an operator removes it.

11. **The Server records the bootstrap certificates it issued, keyed by issuer and serial, and
    keeps a PKCS#12 file until its certificate ends, is revoked or its entry is deleted.**
    - Before it answers, the Server writes the bootstrap certificate's record. The record holds
      the serial, the subject, the SHA-256 fingerprint of the public key, the issuing time,
      `not_after`, and whether a PKCS#12 file was made.
      - With the filesystem store the record is `data_dir/bootstrap/<issuer>-<serial>.json`.
      - A PKCS#12 file, when one was made, is written beside it as `<issuer>-<serial>.p12`.
      - Both files are `0600` and written atomically.
      - With PostgreSQL the record and the file are one row, written in one transaction.
    - `GET /api/v1/bootstrap-certificates` lists every entry. It says whether each is revoked and
      whether its PKCS#12 file can be downloaded (`p12`).
    - `GET /api/v1/bootstrap-certificates/{serial}/p12` answers `200` with the file, as often as
      it is asked.
      - The answer carries `application/x-pkcs12`,
        `Content-Disposition: attachment; filename="bootstrap.p12"` and `Cache-Control: no-store`.
      - It answers `404` when the certificate has no such file, is revoked, has ended, or its
        entry was deleted.
      - The `{serial}` names the entry of the bootstrap CA in force.
    - An entry and its PKCS#12 file are removed once the certificate has ended, or when an operator
      deletes the entry
      ([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)).
    - A revocation with the authority `bootstrap` removes the file before it is answered. Lifting
      the revocation ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md))
      does not bring the file back.
    - The Server keeps at most 10 000 valid entries. It answers a request beyond that `409`.
    - A bootstrap certificate is revoked as
      [SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md) states for
      revocation, with the authority `bootstrap`.
    - The audit records these acts
      ([SEC-audit-records-chained](SEC-audit-records-chained.md)):
      - each issuance as `enrolment.bootstrap_issued`, with serial, subject, `not_after` and `p12`;
      - each download of a PKCS#12 file as `enrolment.bootstrap_p12_downloaded`, with the serial;
      - each deletion as `enrolment.bootstrap_deleted`, with the serial and subject.
    - When the audit cannot be written, nothing is handed out or deleted. The Server answers the
      request `503`.

12. **How long the record goes back.**
    - The audit record is one hash chain on the filesystem store
      ([SEC-audit-records-chained](SEC-audit-records-chained.md)). On the PostgreSQL store
      it is one hash chain per lease of a Server instance.
      - It is kept where the Server keeps its records: in files under `data_dir/audit/` with
        `store = "fs"`, in the database with `store = "postgres"`.
      - Each instance writes its chain by one writer thread of its own, in the order the decisions
        were taken.
    - On the filesystem store the audit is written to `data_dir/audit/audit-<first seq>.jsonl`.
      - The directory is `0700` and each file `0600` on Unix. On Windows they stand under the data
        root's restricted ACL.
      - Each entry is one line, written with a single append and synced to disk.
      - A write that fails partway is cut back to the last whole line.
      - A file reaching `[audit] max_file_bytes` (default 64 MiB) is closed and a new one opened.
      - The Server keeps `[audit] keep_files` files (default 16) and deletes the oldest. Before it
        does, it records `audit.rotated` with the deleted file's last hash.
    - On the PostgreSQL store, entries stored more than `[audit] retain_days` days ago are deleted.
      - `retain_days` defaults to 365, is at least 1 and at most 36 500.
      - The prune runs at each instance's start and once a day after.
      - An entry's age is the database's time when it was stored.
      - From each chain the longest run of entries from its start that are all that old is
        removed. So no younger entry goes.
      - Each instance prunes its own chain.
      - Closed chains are pruned by the same `retain_days`, by one instance at a time. Closed
        chains are those closed at a shutdown and those closed for a lapsed lease.
      - The instance that prunes closed chains holds a session-level advisory lock for it. An
        instance that finds the lock held leaves them to the next day.
      - A chain that is open and whose lease no instance holds is pruned once it is closed.
      - Before it deletes, an instance records one `audit.pruned` in its own chain for each chain it
        prunes. The entry names that chain as `pruned_chain`, the last removed `seq` as `last_seq`,
        and that entry's hash as `last_hash`.
      - The instance deletes only once those entries are written.
      - "Days" are periods of 24 hours, whatever the database's time zone.
    - A prune runs in rounds.
      - A round removes at most 100 000 entries across the chains it prunes, taking each chain's
        run from its start.
      - A round records its own `audit.pruned` entries before it deletes.
      - While a round removes as many entries as a round may, the next round follows right away.
        So a backlog drains over as many rounds as it needs.
      - The first round that removes fewer entries ends the prune.
      - A round deletes from every chain in one transaction. So a round that stops part-way deletes
        nothing, and every round leaves a record that verifies.
      - Within that transaction a round deletes in batches of a bounded number of entries. So no
        statement outgrows the statement timeout every connection of the Server holds.
      - A round that does not end within five minutes is cut off. The five minutes include its
        wait for its `audit.pruned` entries.
      - The transaction of a cut-off round deletes all it was to delete or nothing. The
        `audit.pruned` entries the round wrote before that transaction stay either way.
      - The prune then stops. The next start or day goes on from where the record was left.
      - A round that prunes no chain ends the prune too, as a next round would do nothing
        differently.
    - An `audit.pruned` is an entry like any other and is pruned in its turn.
      - An instance may remove an `audit.pruned` whose link is still needed. It then records that
        link again in a new `audit.pruned`.
      - A link is still needed when two things hold. The chain it names begins right after the
        entry it records as last removed, or is closed with no entries left on that entry's hash.
        And the same round does not prune that chain further.
      - A chain the same round prunes further is linked by the `audit.pruned` recorded for it in
        that round.
      - An entry the instance removes may name the archive as its `predecessor`. Such an entry is
        the `audit.chain_opened` of the first chain, or an `audit.pruned` that carried the
        predecessor. A new `audit.pruned` then carries the predecessor on as `predecessor_chain`,
        `predecessor_seq` and `predecessor_hash`.
      - A closed chain with no entries left keeps its record.
    - The filesystem store holds one chain, which is never closed, and its rotation bounds it.
    - `max_file_bytes` and `keep_files` apply to the filesystem store alone. `retain_days` applies
      to the PostgreSQL store alone. A key that does not apply to the configured store fails
      startup, naming it.

13. **Artifact bytes are kept by their hash, behind a blob port.**
    - The port is `put(stream) → (sha256, size)`, `get(sha256) → stream`, `exists(sha256)`,
      `delete(sha256)` and `list() → [(sha256, size)]`.
    - The port is synchronous. An adapter that speaks an asynchronous protocol bridges inside
      itself, and no caller changes.
    - A blob is named by the lowercase hex SHA-256 of its bytes and by nothing else. Bytes already
      stored are stored once.
    - A blob that no Package entry references is deleted when its last entry goes, and at startup.
      - Only the startup sweep lists every blob.
      - A sweep after an act deletes the blobs the act let go.
      - On PostgreSQL the sweep reads from the stored entries whether an entry references a blob,
        under the lock of clause 14. It does not read what the instance holds. So a blob that an
        entry written through another instance names is kept.
    - The size limits of a Package entry
      ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md)) count the blobs.
    - A Package's metadata names a blob by its hash only.

14. **One blob store, chosen in `server.toml`.**
    - `[blobs] store` is `"fs"`, the default, or `"s3"`. Any other value fails startup, naming the
      key. `server-ha` offers both, in production. `server` offers `"fs"` alone and refuses the
      other, naming `server-ha` ([SRV-ha-server-own-crate §5](SRV-ha-server-own-crate.md)).
    - One Server instance alone reads and writes the filesystem blob store.
    - With `"s3"` every instance on one database uses the same bucket and prefix.
    - On PostgreSQL every sweep of unreferenced blobs (clause 13) runs under an advisory lock. So
      does every clearing of `<prefix>staging/` (clause 16). So one instance does them at a time
      ([SRV-instances-share-one-database §2](SRV-instances-share-one-database.md)).
    - The lock is taken whatever the blob store.
      - With `"fs"` the instance is alone, and the lock decides nothing.
      - The PostgreSQL record store does not ask which blob store it serves. One rule for every
        PostgreSQL Server costs one session per sweep.
    - A sweep holds the lock alone. An upload takes it shared.
      - The upload takes it inside the transaction that writes its entry, checks there that its
        blob is stored, and commits. The lock goes with the transaction.
      - A sweep therefore never runs between an upload's check and its commit. It never deletes a
        blob that an entry is about to name.
      - An upload whose blob a sweep deleted first is refused, to be uploaded again.
      - An upload whose transaction does not commit writes no entry. That includes an upload whose
        session ended.
    - A sweep marks what it deletes before it deletes it, and deletes nothing else.
      - On the session that holds the lock, in one statement, it marks each blob it would delete
        that no stored entry names.
      - It deletes only the blobs that statement marked. Once its session has ended, the statement
        fails and nothing is deleted.
      - A mark names the lease of the sweep's instance. At startup that is the lease the instance
        is about to take, which is not live yet. A command's sweep names none.
      - Before each deletion the sweep asks whether its lock still holds. On the same session it
        renews the time of that blob's mark and finds the mark still there.
      - Before it calls the blob store, the sweep finds that no more than 15 seconds have passed
        since it sent that renewal. It reads the clock that counts a suspend, on which the lease of
        [SRV-instances-share-one-database §3](SRV-instances-share-one-database.md) is measured.
      - Once any of these checks fails, the sweep deletes nothing more and says so in the log.
      - The sweep passes over a blob whose mark another sweep took away.
      - An upload whose blob is marked is refused, to be uploaded again. The refusal falls in the
        transaction that checks that the blob is stored.
    - A sweep takes its marks away once its deletions are done, whether its lock still holds or
      not.
      - It also takes them away when its marking failed, since the statement may have landed
        without its answer.
      - Its instance tries again every `[database] lease_renew_secs` to take away marks it failed
        to take away.
      - Every sweep, holding the lock, takes away the marks of a lease that is not live, or of no
        lease. It takes them once they were last renewed more than 130 seconds before. The
        database's clock reads both times.
      - The 130 seconds add up as follows. A renewal that answered was sent at most 15 seconds
        before its answer, the bound of every call of clause 24. One call to the blob store follows
        it. On the S3 store of clause 17 that call takes at most about 100 seconds. That is a
        connection of 10 seconds, retries started within 60, and 30 seconds of silence. 15 seconds
        more leave room for the waits between retries and for the clocks of two primaries after a
        failover.
      - So a sweep that renewed a mark is no longer deleting that blob once its mark may be taken
        away.
      - No entry is written that names a blob a sweep may still be deleting once that sweep's
        session ended and its lock is gone.
      - A mark not yet renewed for its deletion may be taken away meanwhile. Its sweep then passes
        over its blob.
    - Two cases are outside this.
      - A process may be suspended for longer than 130 seconds while its call to the blob store is
        in flight. It may then delete a blob whose mark another sweep has taken away meanwhile. A
        request sent before the suspend is sent on, or tried again, once the host runs. Nothing in
        the process can call it back.
      - Under asynchronous replication, a failover may reach a standby the marks had not reached.
        The new primary then lacks them while the old sweep may still be deleting. So the exclusion
        holds across a failover only with the synchronous replication that
        [SRV-instances-share-one-database §17](SRV-instances-share-one-database.md) requires.

      In each case the next start fails on that entry, naming it, and its artifact is uploaded
      again.
    - A sweep's lock is a session-level advisory lock, held on a connection of its own, outside
      the pool.
      - Each sweep in progress takes one session more, which the database's `max_connections`
        must allow for.
      - A sweep waits 60 seconds for the lock, its session's `statement_timeout` raised to let it.
      - An upload waits as long as the database's `lock_timeout` of 5 seconds.
      - A sweep's session that ends while it holds the lock is logged, and the sweep deletes
        nothing more. A blob it marked stays refused to uploads until the mark is cleared.
      - A session that ends before it had the lock is not logged.
    - A startup sweep that cannot have the lock fails startup, naming the lock.
    - A sweep after an act that cannot have the lock logs it. The blobs it would have deleted stay
      until the next startup.
    - A sweep after an act runs once the act has let go of every lock of its Server's own, such as
      the fleet's. So no other act waits behind its wait for the lock.

15. **The filesystem blob store keeps one file per blob in `data_dir/blobs/`.**
    - It streams an upload to a staging file inside `blobs/`, hashes it on the way, and renames it
      to its hash.
    - At startup every blob is hashed again. One whose content does not match its name fails
      startup, naming it.

16. **The S3 store keeps one object per blob under a fixed layout.**
    - `[blobs.s3]` names `endpoint`, `bucket`, `region` and an optional `prefix`.
      - Objects live at `<prefix>blobs/<sha256>`.
      - An upload in progress lives at `<prefix>staging/<lease>/<random>`.
      - The Server touches no key outside `<prefix>`.
      - A key under `<prefix>blobs/` that is not a hash, or any other key under `<prefix>`, fails
        startup, naming the key.
    - `<lease>` is the identifier of the lease of the instance that writes the upload
      ([SRV-instances-share-one-database §3](SRV-instances-share-one-database.md)). With the
      filesystem record store, which has one Server and no lease, it is `fs`.
    - A staging object is left behind only by an upload that was cut off, or by one whose staging
      object failed to be deleted.
    - The clearing runs with every sweep of clause 13.
      - Such a sweep runs at startup, after an entry is replaced or deleted, after a Package is
        deleted, and after an upload fails.
      - The clearing also runs whenever an instance takes over a lapsed lease.
    - The clearing deletes the staging keys of every lease that is not live, and never those of a
      live one.
      - With the filesystem record store it deletes everything under `<prefix>staging/`, at
        startup alone, as every upload in progress is its one Server's.
      - A starting instance therefore never deletes an upload another instance is still writing.
    - The next sweep on any instance takes a staging object left by a lease released at an orderly
      shutdown. It also takes one that a takeover's clearing failed to delete. There is no periodic
      clearing.
    - A multipart upload that was cut off before it completed is not an object, and the clearing
      does not see it. The operator expires its parts with a lifecycle rule on the bucket that
      aborts incomplete multipart uploads.
    - The Server does not create the bucket. A bucket that does not exist or cannot be listed
      fails startup, naming the bucket and the error.
    - `put` streams the upload into a multipart upload at a staging key and hashes it on the way.
      - Once the hash is known, the Server copies the staging object to its hash key, unless that
        key already exists.
      - It then deletes the staging object.
      - A stream that fails leaves no object under `blobs/`.
    - At startup the Server lists `<prefix>blobs/` for each blob's hash and size and downloads
      nothing. The integrity of what it serves rests on three checks:
      - the hash the Server computed at upload;
      - the signature over every artifact;
      - the hash the Client checks before it installs
        ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md)).
    - `get` streams the object through the Server to the Agent. The fleet never reaches the store.
      The Server hands out no presigned URL, neither for downloads nor for uploads.

17. **The S3 connection is TLS 1.3 and is configured in the Server's configuration alone.**
    - `endpoint` is `https://`. An `http://` endpoint is accepted only on the loopback. Any other
      fails startup, naming the key (Q-1).
    - The HTTP client is built with the TLS 1.3, *ring*-only configuration the rest of the project
      uses. `object_store` is built without its `aws-lc-rs` feature.
    - `[blobs.s3] ca_file` adds one PEM root for a store whose certificate no public root signs.
    - Endpoint, region, bucket, prefix and every TLS or HTTP option come from the Server's own
      configuration and from nothing else
      ([SRV-configuration-toml-and-environment](SRV-configuration-toml-and-environment.md)).
    - The Server reads no `AWS_*` variable that would change them, such as `AWS_ENDPOINT` or
      `AWS_ALLOW_HTTP`.
    - Every request is bounded.
      - The bounds cover its connection, the silence before its answer begins, and the silence
        between two pieces of it.
      - A request has a bounded number of retries in a bounded time.
      - A store that stops answering fails the call that needs it.
      - No request to the store runs while the Server holds the lock its offers and listings wait
        for.
    - A `prefix` holding a character the S3 client would percent-encode fails startup, naming the
      key. The keys the Server writes would otherwise not be those it lists.

18. **S3 credentials are never written into `server.toml`.**
    - With `access_key_id` and `secret_access_key_file` set, the Server reads the secret from that
      file and signs with that key pair.
    - An `access_key_id` without the file, or the reverse, fails startup, naming both keys.
    - The account that owns the file and its group may read it, and nobody else.
      - The group lets an orchestrator mount a secret for a group (`0440` with Kubernetes'
        `fsGroup`).
      - Only the account that owns the file may write it.
      - A file others may read, or its group may write, fails startup, naming the key.
    - Without them, the Server uses the workload identity of its platform, in this order:
      - a web identity token (`AWS_WEB_IDENTITY_TOKEN_FILE` with `AWS_ROLE_ARN`);
      - the container credentials of ECS or EKS (`AWS_CONTAINER_CREDENTIALS_RELATIVE_URI`, or
        `AWS_CONTAINER_CREDENTIALS_FULL_URI` with the EKS Pod Identity token
        `AWS_CONTAINER_AUTHORIZATION_TOKEN_FILE`);
      - the instance metadata service.

      These are the only `AWS_*` variables the Server reads.

19. **Switching from the filesystem to S3 copies what is missing.**
    - With the filesystem record store, `store = "s3"` and an existing `data_dir/blobs/`, the
      Server copies at startup.
      - It hashes every file there that a Package entry references and that the bucket does not
        hold.
      - It uploads each such file as `put` does, and logs each one.
      - A file whose content does not match its name fails startup, naming it.
      - The Server does not delete `data_dir/blobs/` and does not write to it again. With
        `store = "s3"` it does not create it. Removing it is the operator's.
    - With PostgreSQL and S3 the Server has no `data_dir` (clause 1). Two commands make the copy
      instead, never a start:
      - `server-ha migrate-to-postgres` copies from the old `data_dir`, as the records move
        (clause 27).
      - `server-ha blobs-to-s3 --data-dir <data_dir>` serves a Server already on PostgreSQL with the
        filesystem blob store.
    - `server-ha blobs-to-s3` runs once, with the `server.toml` the Server will start with.
      - That file names the database and the bucket and no `data_dir` (clause 1).
      - The command refuses to run while any instance holds a live lease.
      - It holds the lock of clause 14 alone for its whole run. An instance that starts meanwhile
        waits at its startup sweep and fails, naming the lock. It does not delete the command's
        staging objects.
      - It uploads, as above, every blob of `<data_dir>/blobs/` that a Package entry references and
        the bucket lacks.
      - It then checks that the bucket holds the blob of every entry. It fails, naming an entry
        whose blob the bucket does not hold.
      - It only reads `<data_dir>`. Removing the directory afterwards is the operator's.
    - The reverse switch copies nothing. A Package entry whose blob the chosen store does not hold
      fails startup, naming the entry.

20. **The object store is external; the adapter only connects to it.**
    - The Server ships with no object store. It creates nothing in one but the objects of
      clause 16.
    - In production the bucket, its credentials, its policies, its retention and its backups are
      the operator's.
    - For development, rustfs runs as a service of `observability/compose.yaml`. That is the
      Compose project on the host beside the Dev Container
      ([NUC-container-hides-host-daemon](NUC-container-hides-host-daemon.md)).
      - The Dev Container forwards its port onto its own loopback, as it forwards the Collector's.
      - A development Server reaches it at an `http://127.0.0.1` endpoint, which clause 17 allows,
        through `[blobs.s3]` like any other store.
    - The S3 adapter's tests run against the store that `FLEET_TEST_S3_ENDPOINT`,
      `FLEET_TEST_S3_BUCKET` and the credentials of clause 18 name.
      - CI runs them in a job with a rustfs service, its image pinned.
      - Where no store is named, the tests are skipped and say so.
      - The tests never start a store of their own.
    - The project supports S3-compatible stores in general. Development and CI use rustfs.

21. **One PostgreSQL adapter per port, one transaction per call.**
    - Every port of clause 2 but the blob port has an adapter that keeps its records in tables of
      the Server's schema. The records are:
      - Configurations with their revisions, Deployments and Package records;
      - Agents with their labels and assignments, and Hosts;
      - the certificate register and the revocation list;
      - bootstrap entries with their PKCS#12 files, and the enrolment window with its queue;
      - the audit record, one chain per lease of a Server instance (clause 12).
    - What one port call writes is one transaction.
      - A rollout's revisions and assignments commit together or not at all.
      - A bootstrap entry commits with its PKCS#12 file.
      - An approval's register entry and Host commit with its decision (clause 9).
    - The wire-typed fields of an Agent are kept as protobuf bytes, as the filesystem envelope
      keeps them (clause 4). So a field upstream adds round-trips unread. Scalars are columns.
    - Text an Agent or a CSR chose is kept as `bytea`, and every JSON document as `json`.
      - Examples of such text are an Agent's effective configuration and a certificate's subject.
      - PostgreSQL's `text` and `jsonb` refuse a NUL character, which a file keeps.
      - One Agent's report must never fail the writes of others or a rollout.
      - The same bytes round-trip as with the filesystem store.
    - A call that answers a security decision returns only after its transaction has committed.
    - The creation of a new Agent's record commits without waiting for the database to flush it to
      disk.
      - Creations count one after another on one row. So they are not each held for a flush.
      - A crash of the database may lose the records created last, with their count in the same
        transaction. Each such Agent's next report creates its record again.
      - Every transaction committed after such a creation waits for its flush too. So no take,
        binding, report or audit entry committed later outlives a record it follows.
    - A call of the enrolment, register, revocation or Host port changes the rows it names and no
      other (clause 2). It counts the bound it can pass in the same transaction.
    - A Configuration's revisions, a Package's entries and a Deployment's members are rows of their
      own. A package floor is one row per Agent type.
    - A floor is written under `SELECT … FOR UPDATE`, after the check that it is not lowered
      ([SRV-instances-share-one-database §19](SRV-instances-share-one-database.md)).

22. **The Server applies its own schema.**
    - The schema is embedded in the binary as numbered migrations.
      - At startup the Server applies, in one transaction, every migration the database has not yet
        seen.
      - It records each in a table of its own.
    - A migration only adds: tables, columns with defaults, indexes, a default for a column that
      has none (`ALTER COLUMN … SET DEFAULT`), and triggers with the functions they run. Such a
      default changes no stored row.
    - A migration changes nothing else, with one exception. A migration may remove a column or a
      table, and only in a release after the one that stopped naming it.
    - Naming counts in every statement that release runs while serving.
    - Each migration names the oldest Server version that understands the schema it leaves. The
      schema table records it.
    - A database whose schema names a version newer than a Server fails that Server's startup,
      naming both versions. The Server then changes nothing in it.
    - Migrations 3 to 10 name release 0.8.0, the release in which several instances share a
      database.
      - A Server of 0.7.1 holds no lease, keeps its audit record in files, and leaves the
        revocation list's version where it was.
      - It therefore refuses the schema once a Server of 0.8.0 has applied them. It does not serve
        beside its instances
        ([SRV-instances-share-one-database §16](SRV-instances-share-one-database.md)).
      - A rollback to 0.7.1 after the upgrade restores the database from its backup.
    - Migration 13 adds the table of the sweeps' marks (clause 14). It names 0.8.0, which reads and
      writes none of them.
    - Migration 14 adds the count of the Agents' records.
      - The count is one row. A trigger on the Agents' table raises and lowers it as rows are added
        and removed.
      - So the Agent-record ceiling is decided without reading every row.
      - A new Agent's record is created in one statement, under no other lock. That statement locks
        the count's row and inserts only while the count is below the ceiling.
      - The migration names 0.8.0, whose additions and removals the trigger counts as well.
    - Migration 27 adds the removal marks, the removal an assignment pins, and two triggers
      ([PKG-uninstall-explicit-until-put-back §7](PKG-uninstall-explicit-until-put-back.md)).
      - One ends the mark and the removals pinned through a Deployment when a Package of the type
        is put into it.
      - The other ends a removal where an update changes the Agent's Deployment or Package and
        leaves the removal as it was.
      - The migration names 0.8.10. A Server of 0.8.10 to 0.8.15 names none of it, and the
        triggers end what its writes go past.
    - The contract pair has left the schema. It was the Deployments' `packages` and
      `configurations` columns, which mirrored their member tables, and the Hosts' `instance_uids`
      arrays, which the bindings' table replaced. It left in two migrations:
      - Migration 19, of release 0.8.5, gives each column of the pair a default: `'{}'` for
        `instance_uids` and `configurations`, `'[]'` for `packages`. It names 0.8.4 as the oldest
        Server. No statement that release 0.8.5 runs while serving names a column of the pair.
      - Migration 20, of release 0.8.6, drops the three columns and nothing else. It names 0.8.5
        as the oldest Server. So an instance of 0.8.6 refuses to start beside a live lease of 0.8.4
        or older ([SRV-instances-share-one-database §16](SRV-instances-share-one-database.md)).
      - Migration 20 is the one migration that removes anything.
    - A Server checks its schema only at its own start.
      - A Server of 0.7.1 holds the exclusive lock of clause 23, under the same key, for its whole
        run.
      - An instance that shares the database therefore tries that lock, shared and without
        waiting, in the transaction that migrates the schema. It holds the lock until that
        transaction ends.
      - While another Server holds the lock, the instance applies no migration and fails startup.
        Its message says that another Server holds the database alone and must be stopped first.
      - An instance that must be alone holds the lock already, and does not try it again.
    - The migrations run under an advisory lock.
      - An instance that finds the lock held waits for it. It then reads the schema table again and
        applies only what is still missing.
      - So instances of a new version started together apply each migration once.
    - The Server creates tables, indexes, its schema table, and the trigger that keeps the count of
      the Agents' records with its function. It creates nothing else.
    - The database, the role, its rights and its extensions are the operator's.

23. **Every Server on a database schema is an instance with a lease.**
    - The Server works in the schema that is the role's default. Servers in different schemas of
      one database share nothing, as the tables are the schema's.
    - In its schema each Server takes an instance id and a lease before it opens either listener.
      It renews the lease while it runs.
    - An instance that cannot renew before its lease lapses ends its sessions and closes its
      listeners.
    - It takes a new lease once the database answers again.
    - [SRV-instances-share-one-database §1](SRV-instances-share-one-database.md) to
      [SRV-instances-share-one-database §3](SRV-instances-share-one-database.md) state the lease.
    - An instance with the filesystem blob store (clause 14) must be the only instance in the
      schema. So must an instance with a CA key in a file
      ([SRV-instances-share-one-database §2](SRV-instances-share-one-database.md)). Such an
      instance acts as follows.
      - It takes an exclusive lock.
      - It fails startup beside another live lease.
      - It makes a second instance fail startup.
      - It refuses every call once the lock's connection ends.

24. **The database connection is TLS 1.3, verified, and configured in `server.toml` alone.**
    - `[database.postgres]` names `host`, `port` (default 5432), `dbname`, `user` and
      `password_file`, and optionally `ca_file`. A missing key fails startup, naming it.
    - The connection requires TLS.
      - The client is built with the TLS 1.3, *ring*-only configuration the rest of the project
        uses.
      - It verifies the database's certificate against the public roots, or against the one PEM
        root `ca_file` names.
      - It verifies that the certificate names `host`, what libpq calls `verify-full`.
      - `tokio-postgres-rustls` is built with its `ring` feature and without `aws-lc-rs`.
    - Without TLS the Server connects only to a loopback IP literal, and only when
      `[database.postgres] tls = false` says so. `tls = false` with any other `host` fails startup,
      naming both keys (Q-1).
    - The password is read from `password_file`.
      - The account that owns the file and its group may read it, and nobody else. The group lets
        an orchestrator mount a secret for a group.
      - Only the account that owns the file may write it.
      - A file others may read, or its group may write, fails startup, naming it.
      - No password is written into `server.toml`.
      - The Server reads no `PG*` environment variable.
    - Connections come from a `deadpool-postgres` pool of `[database] pool_size` connections.
      - `pool_size` is 16 by default and runs from 2 to 256. The database's `max_connections` must
        allow for it for each instance.
      - At most half of the pool creates Agents' records at once. The others serve every other
        call while creations wait for the count's row.
      - A creation waits for a pooled connection up to the bound of its whole call. So a new Agent
        is not answered `Unavailable` while a connecting fleet holds every connection for a few
        seconds.
      - Every other call waits five seconds at most, and fails as a failed write fails.
    - A database that cannot be reached at startup fails startup, naming host and database.
    - A database lost while the Server runs fails the calls that need it. They answer as a failed
      write answers.
    - Every call is bounded, since its caller holds the Server's locks while a record is written.
      - On the client's side the bounds cover the wait for a pooled connection and the whole call.
      - On the database's side they cover each statement, each wait for a lock, and a transaction
        left idle.
      - TCP keepalives notice a host that is gone.
      - A database that takes a connection and never answers fails the call within its bound.

25. **The database is external; the adapter only connects to it.**
    - In production the database, its role, its replication and its backups are the operator's.
    - For development, PostgreSQL runs as a service of `observability/compose.yaml`. That is the
      Compose project on the host beside the Dev Container
      ([NUC-container-hides-host-daemon](NUC-container-hides-host-daemon.md)).
      - The Dev Container forwards its port onto its own loopback.
      - A development Server reaches it at `127.0.0.1:5432`, with `tls = false`, as clause 24
        allows on the loopback.
    - The PostgreSQL adapter's tests run against the database that `FLEET_TEST_POSTGRES_HOST`,
      `FLEET_TEST_POSTGRES_PORT`, `FLEET_TEST_POSTGRES_DBNAME`, `FLEET_TEST_POSTGRES_USER` and
      `FLEET_TEST_POSTGRES_PASSWORD_FILE` name.
      - They connect over TLS against the root `FLEET_TEST_POSTGRES_CA_FILE` names, when it is set.
      - CI runs them in a job against a PostgreSQL it starts, its image pinned. That PostgreSQL
        speaks TLS 1.3 with a certificate of a CA made for the run.
      - Where no database is named, the tests are skipped and say so.
      - The tests never start a database of their own.
      - Each test works in a schema of its own and drops it afterwards.

26. **An old layout is moved by `server migrate`, offline, and the Server never reads it.**
    - `server migrate --config-dir <old> --packages-dir <old> --data-dir <new>` runs while the
      Server is stopped.
      - It refuses a `data_dir` that is not empty. One that holds `server.lock` alone counts as
        empty ([SRV-one-server-per-data-dir §2](SRV-one-server-per-data-dir.md)).
      - It copies rather than moves, so the old directories stay as the backup.
    - What it does with each kind of data:
      - **Trust data:** the certificate register, the revocation list, the host register,
        bootstrap entries with their PKCS#12 files, and the audit files are carried over whole.
        The audit chain is kept: its lines are copied, not rewritten.
      - **Packages:** artifacts go to `blobs/`. Each entry takes the signature a Deployment held
        for it. The statement names no Deployment, so these are the same bytes wherever the entry
        was held. When two Deployments held different signatures, the migration names the entry
        and takes none. A referenced entry is dropped with a line naming it.
      - **Agents:** records are carried over, with each Agent's labels moved into its record.
      - **Configurations and Deployments:** they keep their content. A Configuration loses its
        Selector. The migration lists every Configuration with the Selector it had, for the
        operator to place in a Deployment
        ([SRV-deployments-and-pinned-rollouts](SRV-deployments-and-pinned-rollouts.md)).
      - A Configuration without an Agent type is not carried, because the Server would refuse it
        at startup. The migration names it. Its file stays in the old directory, for the operator
        to save again with a type.
    - The migration prints what it carried, dropped and listed. It exits non-zero when it failed to
      carry trust data.
    - A Server started on an empty `data_dir` while `server.toml` still names `config_dir` or
      `packages_dir` fails startup, naming the program's command `migrate` (clause 1).

27. **An existing `data_dir` is copied into PostgreSQL offline.**
    - `server-ha migrate-to-postgres --from <data_dir> [--data-dir <new>]` runs while the Server is
      stopped, with the `server.toml` that names the database.
    - It refuses a database that holds any of the Server's tables, and a `--data-dir` that is not
      empty. One that holds `server.lock` alone counts as empty.
    - It applies the schema. It copies every record of the old `data_dir` into the database in one
      transaction.
    - It reads the old `data_dir` in place and changes nothing there.
      - It creates no directory, changes no mode and removes no leftover temporary file. A
        Server's start would repair those.
      - It copies no record elsewhere to read it. So no private key is written a second time.
    - With the filesystem blob store it copies `blobs/` into the new `data_dir`.
    - With S3 it takes no `--data-dir`, as a Server on PostgreSQL and S3 has none (clause 1).
      - A `--data-dir` named fails the copy, naming the flag.
      - Before the transaction it uploads into the bucket every blob of the old `data_dir/blobs/`
        that a Package entry references and the bucket does not hold.
      - It copies them as clause 19 does: hashed, a file whose content does not match its name
        failing the copy, naming it.
      - A Package entry whose blob neither store holds fails the copy, naming the entry.
      - What it uploaded stays in the bucket when the transaction fails. A second run finds it
        there.
    - It copies no audit entry.
      - The old `data_dir/audit/` stays where it is as the closed archive.
      - The migration records the `seq` and the hash of the archive's last entry in the database.
        The first chain names them as its predecessor
        ([SEC-audit-records-chained §9](SEC-audit-records-chained.md)).
      - No Server writes to the archive again. Its instances open their chains in the database
        (clause 12).
    - It copies rather than moves, so the old `data_dir` stays as the backup.
    - It prints what it copied. It exits non-zero when it failed to copy all of it, and then leaves
      the database without the Server's tables.
    - Moving records back from PostgreSQL to files is not provided.

28. **The Agent adapter keeps its commits only for the reads in flight.** The PostgreSQL Agent
    adapter notes a commit of this instance only while a read is in flight. It drops each note at
    or below where the oldest read in flight began. With no read in flight, it keeps none.

**Out of scope:**

- presence, leases and notifying other instances
  ([SRV-instances-share-one-database](SRV-instances-share-one-database.md));
- copying the archived filesystem audit record into the database, which clause 27 links instead;
- paging and filtering in the database, which
  [API-lists-paged-by-cursor](API-lists-paged-by-cursor.md) decides;
- moving records from PostgreSQL back to files, or blobs from S3 back to the filesystem;
- Object Lock and bucket versioning, which the operator may enable but the Server neither needs
  nor checks;
- server-side encryption beyond what the bucket's own default applies;
- keeping the effective configuration other than as the display text it is;
- migrating between two `data_dir` versions, which the first such change decides;
- anything that runs, provisions, replicates or monitors a production store or database.

## Latitude

None.

## Alternatives considered

- **Two roots, `config_dir` and `packages_dir`, with the new stores beside them.** It keeps
  Configurations in a top level shared with every other store, Deployments under the package root,
  a label directory open beyond the Server's account, and two keys for one state.
- **Two roots: one for state, one for bulk artifacts.** It puts the large bytes on their own
  volume, but it is a second key before anyone needs it. A `blob_dir` can be added when one does,
  and the S3 store meets the need.
- **PostgreSQL and S3 as the only stores from the start.** It reaches several instances in one
  step. But it binds the model of the records to high-availability questions, and makes every test
  depend on a database.
- **Start empty after a change of the layout.** It is the simplest. It loses the revocation list,
  so revoked certificates are admitted again (Q-1).
- **Read the old layout in the Server.** No step for the operator. But readers for older shapes
  are untestable over time and untrue as documentation. A one-shot tool can be tested against
  fixtures and then left alone.
- **Keep the enrolment queue in memory.** It is simpler. It loses approved certificates on a
  restart and cannot work across two instances.
- **An embedded database as the default record store** (SQLite; Bindplane's bbolt-then-Postgres
  path), or **SQLite as the second store.** Embedded and simple, but a second storage idiom for
  small records loaded whole. It binds the records to one host as files do, no step towards
  several instances.
- **S3 or PostgreSQL replaces the filesystem, which stays as a test double only.** Several
  instances need the shared stores, but one Server needs neither. Every small installation would
  need a database and an object store before it gains anything.
- **`aws-sdk-s3`.** The official SDK reads every credential source AWS defines, the shared config
  files included. It brings the largest dependency tree of the three options and its own HTTP and
  TLS stack, which is more for `cargo-deny` and Q-3 to check.
- **`rust-s3`.** Small, but it lacks web identity and container credentials, so it misses the
  workload identity clause 18 asks for.
- **`object_store` with its default `aws` feature.** It pulls `aws-lc-rs`, a C build with cmake,
  against [SEC-tls13-transports-bounded](SEC-tls13-transports-bounded.md). The
  `aws-base`, `ring` and `reqwest` features build the same client on *ring*.
- **Hash every object again at startup.** That downloads the whole store at every start, which for
  a fleet's software costs minutes and egress. The signature and the Client's own hash check
  already refuse altered bytes.
- **Hash every download on its way to the Agent.** It detects an altered object on the Server, at
  the cost of CPU per download, and only after the bytes have been sent. The Client refuses them
  anyway.
- **Presigned URLs for downloads or uploads.** They move the traffic off the Server. But the fleet
  would then reach the store directly, outside the admission by client certificate, and an upload
  would bypass the Server's own hash and the audit record.
- **Take the store's configuration from the `AWS_*` environment, or the database's from `PG*`
  variables, as their clients do by default.** `AWS_ALLOW_HTTP`, `AWS_ENDPOINT`,
  `PGSSLMODE=disable` or `PGHOST` set in a service's environment would then move the Server to
  plaintext or to another store without its configuration saying so.
- **S3 or PostgreSQL tests only where a developer names a store.** No service in CI, nothing in
  the development stack. A defect in an adapter would then be found only by whoever runs the tests
  against a store, not by every pull request.
- **A Compose project of its own for the stores.** It would keep the observability stack to its
  one purpose, but a developer would start and forward two stacks on the host instead of one.
- **MinIO as the reference store.** MinIO no longer maintains its open source distribution.
  rustfs is S3-compatible, Apache-2.0, and reached 1.0 in 2026.
- **An explicit copy command in `opamp-fleetctl` instead of copying blobs at startup.** It keeps
  startup free of a long first run. But it adds a command, and a state in which the Server refuses
  to start until the command has run.
- **`sqlx`.** Widely used, with a pool and migrations built in. Its compile-time checked queries
  need a database or prepared offline data at build time, and its tree is larger. Its TLS feature
  set has to be kept off `aws-lc-rs` as well. The smaller `tokio-postgres` takes plain SQL, tested
  against a real database.
- **`diesel`.** An ORM with a query DSL, synchronous at its core, with `diesel-async` apart. It
  brings a model layer the ports do not need.
- **One rule of memory for both record stores.** Keeping the whole fleet in memory on PostgreSQL
  would make every instance hold every Agent and learn of every change, and a start read the whole
  database. Querying per request on the filesystem store would add a read of files to every report.
  Each store keeps the mode of clause 3.
- **One Server per database schema, held by an advisory lock, and the whole fleet in memory with
  either record store.** A second Server against the same schema would fail startup, and the
  database would be a durable copy of what one Server holds. Several instances serve one fleet from
  one database ([SRV-instances-share-one-database](SRV-instances-share-one-database.md)), and a
  copy of the fleet in each instance's memory would be stale as soon as another instance writes.
- **The Server creates its database and role.** It would need a superuser's credentials, and it
  takes a decision that belongs to whoever runs the database.
- **A client certificate towards the database instead of a password.** Managed services such as
  RDS offer no client-certificate sign-in. The password comes from a file.
- **`data_dir` with either record store, the audit record a file under it.** A Server on
  PostgreSQL and S3 would still need a disk of its own, and the image could not run without one.
  The chains of several instances could not live in one directory of one host. Clauses 1 and 12
  keep the audit record in the database with PostgreSQL.
- **Migrate into PostgreSQL at Server startup instead of a command.** It saves a step. But the
  first start would copy a whole `data_dir` while serving nothing, and a failure would leave a
  half-filled database for the next start.
- **The register entry, the Host and the decision on a request written one after the other, each
  committed on its own.** A decision that fails after the other two leaves a valid certificate in
  the register that nobody holds, beside a Host with no binding. Approved again, the request is
  signed a second time for the same key. Clause 9 writes the three with the decision.
- **Mark an approval's register entry and Host as pending until its decision commits.** The entry
  would be written in a transaction of its own, marked with its request, and the decision's
  transaction would clear the mark. An approval asked again would find the pending certificate and
  hand it out instead of signing anew. But every reader of the register would have to know the
  mark: admission, the list, the Gateways' list and its `ETag`, the bounds and the prune. A mark
  left by a decision that failed would have to be cleared by a sweep. It saves only a signature
  that grants nothing.
- **Write the audit entry in the transaction that decides the request.** One writer per instance
  orders the chain of a lease. An entry written by the decision's transaction would have to stop
  that writer until the commit, and take the chain's hash back on a rollback, past entries other
  acts wrote meanwhile.
- **Record the signature only once its decision committed.** The entry would then follow an act
  that already counts, against
  [SEC-audit-records-chained §5](SEC-audit-records-chained.md). A record that cannot take it
  could no longer refuse the act.
- **Remove a column a release after the one that stopped using its values.** A release may still
  name a column whose values it no longer writes, in its `INSERT`s. Where that column is `NOT NULL`
  without a default, no later release can drop it, or let it be `NULL`, while such a Server serves
  beside it. Releases 0.8.1 to 0.8.4 did exactly that with the contract pair. Clause 22 therefore
  counts a release as done with a column once it stops naming it.
- **`DROP NOT NULL` instead of a default.** It does not only add: the column's values may become
  `NULL`. A Server of 0.8.4 decoded each Host's array as a list and failed on a `NULL`.
- **No `ALTER COLUMN` at all.** Release 0.8.5 would have kept naming the columns and written only
  constant empty values. The release after it would still have needed a default before it could
  stop naming them. The removal would have moved out by one more release, with no gain in safety:
  a default changes no stored row.
- **0.8.1 as the oldest Server of migration 19.** It was the technical lower bound: a Server of
  0.8.0 still read an array for an `instance_uid` that no binding held.
  [SRV-instances-share-one-database §16](SRV-instances-share-one-database.md) lets only a release
  and the one after it serve side by side, so the rule names 0.8.4. A rolling update from 0.8.1,
  0.8.2 or 0.8.3 straight to 0.8.5 is refused; such a skip scales the old instances to zero first,
  as the manual asks.
- **State only the rule of clause 22, and keep the schedule of the contract pair in the backlog.**
  The record would then name no plan for the columns, and the tests that hold the steps would cite
  no clause.

## Sources / Prior art

- The PostgreSQL documentation of
  [`ALTER TABLE`](https://www.postgresql.org/docs/current/sql-altertable.html): a new default
  "will only apply in subsequent `INSERT` or `UPDATE` commands; it does not cause rows already in
  the table to change"; a subcommand takes an `ACCESS EXCLUSIVE` lock unless noted otherwise; and
  `DROP COLUMN` "does not physically remove the column, but simply makes it invisible to SQL
  operations". The column types and the statements of 0.8.4 were read at the tag `version/0.8.4`.
- [DEV-ports-and-adapters](DEV-ports-and-adapters.md) (ports and adapters).
- [Bindplane Bolt
  Store](https://bindplane.com/docs/advanced-setup/backup-and-disaster-recovery/bolt-store)
  and [Postgres Store](https://docs.bindplane.com/how-to-guides/postgres/postgres-store): one
  store interface, interchangeable backends.
- `object_store` 0.14.2 ([docs.rs](https://docs.rs/object_store/0.14.2/object_store/),
  [repository](https://github.com/apache/arrow-rs-object-store)), MIT or Apache-2.0: its features
  `aws`, `aws-base`, `ring` and `reqwest`; the credential providers in `src/aws/builder.rs`
  (static keys, web identity, ECS task, EKS pod, instance metadata); `with_http_connector`, which
  takes a `reqwest::Client`; `with_root_certificate` and `with_allow_http`. A probe built with
  `aws-base`, `ring` and `reqwest` resolved `ring` and `reqwest` 0.13 with no `aws-lc-rs` and ran.
- `AmazonS3Builder`, for the environment variables `from_env` reads:
  <https://docs.rs/object_store/0.12.4/object_store/aws/struct.AmazonS3Builder.html>
- [RustFS documentation](https://docs.rustfs.com/) and
  [RustFS 1.0 reaches GA](https://linuxiac.com/rustfs-1-0-s3-compatible-object-storage-reaches-ga/):
  Apache-2.0, S3-compatible, multipart uploads, and MinIO's end of maintenance of its open source
  products.
- `tokio-postgres` 0.7.18 ([docs.rs](https://docs.rs/tokio-postgres/0.7.18/tokio_postgres/),
  [repository](https://github.com/rust-postgres/rust-postgres)), MIT or Apache-2.0:
  `SslMode::{Disable, Prefer, Require}` and `ChannelBinding` in `src/config.rs`.
- `deadpool-postgres` 0.14.2
  ([docs.rs](https://docs.rs/deadpool-postgres/0.14.2/deadpool_postgres/)),
  MIT or Apache-2.0, feature `rt_tokio_1`.
- `tokio-postgres-rustls` 0.14.0 ([repository](https://github.com/jbg/tokio-postgres-rustls)), MIT,
  features `ring` and `aws-lc-rs`, neither on by default; it passes the host to rustls as the
  server name. A probe built with `tokio-postgres` (`runtime`), `deadpool-postgres` (`rt_tokio_1`)
  and `tokio-postgres-rustls` (`ring`) over a TLS 1.3-only, *ring*-only `rustls::ClientConfig`
  resolved `ring` and `rustls` 0.23 with no `aws-lc-rs` and no OpenSSL, and built.
- [PostgreSQL: SSL support in libpq](https://www.postgresql.org/docs/current/libpq-ssl.html), for
  `verify-full`, and [explicit locking: advisory
  locks](https://www.postgresql.org/docs/current/explicit-locking.html#ADVISORY-LOCKS).
- The code as it stands: the ports in `crates/fleet-server/src/` (`AgentStore`, `ConfigBackend`,
  `DeploymentBackend`, `PackageBackend`, `BlobStore`, `BootstrapStore`, `EnrolmentStore`,
  `LedgerStore`), their adapters under `crates/fleet-server/src/stores/fs/` and
  `crates/fleet-server-ha/src/stores/postgres/`, the S3 adapter, `server migrate` in
  `crates/fleet-server/src/program.rs` and `crates/fleet-server/src/migrate.rs`, and the TLS 1.3
  provider in `crates/hivevm-tls/src/lib.rs`.

## Consequences

- Positive: one key and one tree. Every directory is the Server's account's alone, and each
  directory has the shape of a table or bucket.
- Positive: identical artifacts are stored once, and a blob's name is its integrity check.
- Positive: an approval survives a restart.
- Positive: a decision that does not commit leaves no certificate recorded. Approving the request
  again leaves one certificate for its key and one Host. The audit record says of a signature
  whether it was decided. Where it cannot, after a crash or an outcome not known, the register
  does.
- Positive: integrity rules sit behind the ports, so a database adapter enforces them without
  in-memory scans.
- Positive: G-19. The fleet's software can live in storage that scales, is replicated and is
  backed up apart from the Server. The records can live in a database the operator replicates,
  backs up and restores with its own tools. Workload identity lets a Server in a cloud reach its
  bucket with no secret on disk.
- Positive: the ports, the core and the REST API are the same with every store, and the
  filesystem store remains the simplest installation. Several instances share the same adapters
  and a schema that is migrated in two-release steps.
- Positive: a column leaves the schema in two releases, and a Server of the release before
  survives each step.
- Negative / trade-offs: every installation of the old layout runs `server migrate` once, and
  changes `server.toml` to `data_dir`. The migration cannot place the old Configurations; the
  operator does it from the list.
- Negative / trade-offs: re-hashing every blob of the filesystem store at startup costs time with
  a large store. An object altered in the bucket is not detected by the Server; it is served, and
  the Client refuses it.
- Negative / trade-offs: four dependencies for `cargo-deny` to check, with feature sets that must
  stay off `aws-lc-rs`: `object_store` with `reqwest`'s stream feature and an XML parser,
  `tokio-postgres`, `deadpool-postgres` and `tokio-postgres-rustls`.
- Negative / trade-offs: on PostgreSQL the approval holds the register's table lock from the
  register's write until its decision commits. A commit that waits for the notification lock then
  holds renewals on every instance as long. An approval whose decision does not commit has spent a
  signature and a serial.
- Negative / trade-offs: on the filesystem store, a decision whose register entry can be neither
  written nor taken back stays decided on disk until the next start puts its request back.
- Negative / trade-offs: two stores per port to test and document. The S3 and PostgreSQL tests
  need a store, so they run in CI jobs of their own and against the development stack, and are
  skipped in a plain `cargo test`.
- Negative / trade-offs: with PostgreSQL and the filesystem blob store the Server's state is in two
  places, the database and `data_dir`. A backup takes both.
- Negative / trade-offs: on the filesystem store the whole fleet is loaded at startup and held in
  memory, so a start takes as long as reading it. On PostgreSQL every list the Operator plane shows
  is a query (clause 3).
- Negative / trade-offs: a first start on S3 with a large `data_dir/blobs/` takes as long as the
  upload of what is missing.
- Negative / trade-offs: a migration that gives a column a default or drops one takes an
  `ACCESS EXCLUSIVE` lock on its table while it changes the catalogue. It takes it at the start of
  the first instance of its release. A rolling update that skips a release is refused, and such a
  skip scales the old instances to zero first.
- Follow-ups:
  - whether the sweep of unreferenced blobs moves to a background task once the store is shared;
  - whether a separate blob directory is needed;
  - for the operator manual: backing up and restoring PostgreSQL and the bucket is the operator's.
    A database restored from before a revocation lets the revoked certificate in again. After a
    restore the operator sets again the revocations the audit record holds since the backup.

## Enforcement

Each test below carries `Verifies: SRV-state-stores-contract-pair`, unless its item says
otherwise.

- Layout, ports and the migration of the old layout (clauses 1 to 7 and 26):
  - [`fs/mod.rs`](../../crates/fleet-server/src/stores/fs/mod.rs):
    `the_data_directory_has_one_layout_and_no_other`;
  - [`config.rs`](../../crates/fleet-server/src/config.rs):
    `a_leftover_config_dir_or_packages_dir_fails_startup_naming_server_migrate`;
  - [`fs/agents.rs`](../../crates/fleet-server/src/stores/fs/agents.rs):
    `a_rollout_cut_short_after_its_revisions_leaves_a_state_the_next_load_accepts`,
    `the_store_answers_what_its_assignments_pin`, `a_failed_release_removes_a_record_it_created`;
  - [`fleet/rollout.rs`](../../crates/fleet-server/src/fleet/rollout.rs):
    `a_rollout_that_fails_part_way_leaves_disk_and_memory_as_they_were`;
  - [`fleet_tests/session.rs`](../../crates/fleet-server-ha/src/fleet_tests/session.rs):
    `a_record_that_does_not_decode_can_be_forgotten`,
    `forgetting_an_agent_held_nowhere_collects_the_revision_only_it_pinned`;
  - [`fleet_tests/ownership.rs`](../../crates/fleet-server-ha/src/fleet_tests/ownership.rs):
    `an_instance_on_postgres_loads_no_fleet_and_reads_again_only_what_it_holds`;
  - [`tests/instances.rs`](../../crates/fleet-server-ha/tests/instances.rs):
    `an_agent_carried_by_one_instance_is_read_through_another_that_holds_none_of_it`;
  - [`fs/revocation.rs`](../../crates/fleet-server/src/stores/fs/revocation.rs):
    `each_host_is_a_file_of_its_own_and_its_name_must_match`;
  - [`tests/shutdown_signal.rs`](../../crates/fleet-server/tests/shutdown_signal.rs):
    `sigterm_shuts_the_server_down_gracefully`;
  - [`migrate.rs`](../../crates/fleet-server/src/migrate.rs):
    `migrate_carries_an_old_layout_into_a_data_directory`,
    `migrate_refuses_a_data_directory_that_is_not_empty_and_fails_on_lost_trust_data`,
    `differing_signatures_leave_the_entry_unsigned_and_named`,
    `a_mismatching_artifact_leaves_the_blob_another_entry_holds`,
    `a_package_that_does_not_carry_leaves_its_deployments_and_assignments`,
    `a_deployment_naming_a_deleted_package_loses_that_name`,
    `the_check_fails_on_a_floor_or_enrolment_file_the_server_would_refuse`,
    `the_check_keeps_what_has_ended`;
  - [`tests/migrate_cli.rs`](../../crates/fleet-server/tests/migrate_cli.rs):
    `migrate_writes_a_new_data_directory_once_and_says_so`.
- Enrolment, bootstrap, register and audit (clauses 8 to 12):
  - [`enrolment.rs`](../../crates/fleet-server/src/trust/enrolment.rs):
    `an_approved_enrolment_survives_a_restart`,
    `a_window_whose_end_passed_while_down_is_closed_on_load`,
    `an_act_that_cannot_be_persisted_changes_nothing`;
  - [`fs/enrolment.rs`](../../crates/fleet-server/src/stores/fs/enrolment.rs):
    `the_window_persists_in_enrolment_json`;
  - [`fs/bootstrap.rs`](../../crates/fleet-server/src/stores/fs/bootstrap.rs):
    `a_pkcs12_file_is_kept_owner_only_and_removed_with_its_entry`,
    `entries_survive_a_reopen_and_a_removal_persists`;
  - [`bootstrap.rs`](../../crates/fleet-server/src/trust/bootstrap.rs):
    `the_record_lists_what_is_valid_and_forgets_what_ended`;
  - [`agent_cases.rs`](../../crates/fleet-server/src/agent_plane/agent_cases.rs):
    `the_gateways_list_body_keeps_its_bytes`;
  - [`tests/mutual_tls.rs`](../../crates/fleet-server/tests/mutual_tls.rs):
    `an_enrolment_through_a_gateway_is_decided_as_any_enrolment`;
  - [`tests/instances.rs`](../../crates/fleet-server-ha/tests/instances.rs):
    `a_decision_asked_through_one_instance_while_another_decides_is_answered_409`;
  - [`audit_log.rs`](../../crates/fleet-server/src/stores/audit_log.rs):
    `a_batch_rotates_where_a_single_line_would`;
  - [`config.rs`](../../crates/fleet-server/src/config.rs):
    `each_audit_key_applies_to_its_own_store_alone`;
  - [`postgres/audit_prune.rs`](../../crates/fleet-server-ha/src/stores/postgres/audit_prune.rs):
    `entries_older_than_retain_days_are_removed_and_what_is_left_still_verifies`,
    `closed_chains_are_pruned_by_one_instance_at_a_time`,
    `the_links_a_pruned_audit_pruned_recorded_are_carried_on`,
    `a_prune_that_stops_between_two_chains_deletes_nothing`,
    `a_run_too_long_for_one_statement_is_deleted_in_batches`,
    `a_backlog_larger_than_one_round_drains_in_rounds`,
    `a_round_lets_go_of_the_prune_lock_before_it_answers`,
    `a_round_whose_session_ends_while_it_holds_the_prune_lock_prunes_nothing_and_says_so`,
    `a_round_that_prunes_no_chain_ends_the_prune`,
    `nothing_is_pruned_before_its_audit_pruned_is_written`,
    `entries_stored_before_the_migration_take_their_lines_time`,
    `the_scheduled_prune_cuts_at_retain_days_of_24_hours_across_a_change_of_daylight_saving_time`.
  - The tests [SEC-audit-records-chained](SEC-audit-records-chained.md) names verify
    clause 12 as well.
- Blobs (clauses 13 to 20):
  - [`fs/blobs.rs`](../../crates/fleet-server/src/stores/fs/blobs.rs):
    `identical_bytes_are_one_blob_named_by_its_hash`,
    `a_blob_that_does_not_match_its_name_fails_the_open_naming_it`;
  - [`packages.rs`](../../crates/fleet-server/src/domain/packages.rs):
    `identical_bytes_are_one_blob_that_goes_with_its_last_entry`,
    `a_corrupt_artifact_fails_reopen`,
    `a_store_in_an_older_layout_refuses_to_open_and_names_what_is_in_the_way`,
    `an_upload_never_records_a_blob_a_deletion_takes`,
    `a_slow_blob_store_holds_no_reader_of_the_packages`,
    `a_store_that_cannot_be_asked_fails_the_upload_and_keeps_the_blob`,
    `a_sweep_whose_marking_fails_takes_its_marks_away`,
    `a_sweep_asks_before_each_deletion_and_passes_over_a_blob_no_longer_marked`,
    `a_sweep_suspended_after_it_renewed_a_mark_deletes_nothing_more`,
    `a_sweep_paused_within_the_bound_of_its_renewal_deletes_as_before`,
    `marks_that_could_not_be_taken_away_are_taken_away_by_the_next_try`;
  - [`s3.rs`](../../crates/fleet-server-ha/src/stores/s3.rs):
    `the_blob_port_contract_holds_on_the_filesystem`,
    `the_blob_port_contract_holds_on_s3`,
    `leftover_staging_objects_go_and_unknown_keys_fail_startup_on_s3`,
    `a_bucket_that_does_not_exist_fails_startup_naming_it`,
    `a_store_that_never_answers_fails_the_call_within_the_limits`,
    `a_ca_file_without_a_certificate_fails_startup`,
    `aws_variables_change_neither_the_endpoint_nor_plaintext`,
    `the_secret_file_is_read_and_must_be_the_servers_alone`,
    `the_copy_from_the_filesystem_verifies_each_file_and_leaves_it`,
    `the_cleanup_leaves_the_staging_objects_of_a_live_lease_and_deletes_a_lapsed_ones`,
    `the_cleanup_lists_the_staging_keys_before_it_asks_which_leases_are_live`,
    `a_store_opened_before_its_lease_takes_no_upload_until_the_lease_is_named`;
  - [`s3/wired.rs`](../../crates/fleet-server-ha/src/stores/s3/wired.rs):
    `the_next_sweep_on_any_instance_deletes_a_released_leases_staging_object_once`,
    `two_staging_cleanups_at_once_delete_a_released_leases_staging_object_once`,
    `the_download_reads_what_the_upload_stored_on_the_filesystem`,
    `the_download_reads_what_the_upload_stored_on_s3`,
    `switching_to_s3_copies_what_the_bucket_lacks_and_leaves_the_file`;
  - [`config.rs`](../../crates/fleet-server/src/config.rs):
    `the_blob_store_is_chosen_and_checked_naming_the_key`,
    `the_blob_store_is_configured_from_the_environment_too`,
    `max_package_size_bytes_past_one_copy_in_the_bucket_is_refused`;
  - [`postgres/packages.rs`](../../crates/fleet-server-ha/src/stores/postgres/packages.rs):
    `a_sweep_keeps_a_blob_an_entry_stored_through_another_writer_names`,
    `an_upload_holds_off_a_sweep_until_its_entry_is_committed`,
    `an_upload_whose_blob_a_sweep_took_first_is_refused`,
    `an_upload_whose_session_ends_before_its_commit_writes_no_entry`,
    `a_hold_whose_session_ends_is_marked_lost`,
    `an_upload_beside_a_sweep_whose_session_ended_keeps_its_artifact`,
    `a_sweep_whose_hold_is_lost_deletes_nothing_more_and_says_so`,
    `a_sweep_marks_nothing_once_its_session_has_ended`,
    `a_sweep_takes_away_old_marks_of_a_lease_that_is_not_live_and_keeps_the_others`,
    `a_sweep_renews_a_marks_time_and_finds_a_blob_another_sweep_unmarked`,
    `the_marks_outlive_a_renewal_its_call_and_the_longest_blob_call`,
    `a_startup_sweeps_marks_outlive_its_lost_session_and_keep_an_uploads_artifact`,
    `a_lapsed_leases_marks_outlive_its_lost_session_and_keep_an_uploads_artifact`,
    `a_sweep_whose_hold_is_lost_cleans_up_no_staging_object`,
    `a_sweep_waits_its_whole_wait_for_the_lock_and_an_upload_five_seconds`,
    `a_startup_sweep_that_cannot_have_the_lock_fails_naming_it`,
    `a_bucket_that_does_not_answer_the_check_is_named`,
    `a_bucket_that_refuses_the_check_is_not_called_silent`;
  - [`postgres/mod.rs`](../../crates/fleet-server-ha/src/stores/postgres/mod.rs):
    `a_blob_hold_dropped_frees_the_lock_before_its_session_ends`;
  - [`fleet/delivery.rs`](../../crates/fleet-server/src/fleet/delivery.rs):
    `a_package_deletion_sweeps_once_it_lets_the_fleet_lock_go`,
    `an_entry_deletion_sweeps_once_it_lets_the_store_go`;
  - [`tests/instances.rs`](../../crates/fleet-server-ha/tests/instances.rs):
    `a_new_lease_whose_take_removes_a_lapsed_one_runs_the_staging_cleanup`;
  - [`postgres/import.rs`](../../crates/fleet-server-ha/src/stores/postgres/import.rs):
    `blobs_to_s3_uploads_the_referenced_blobs_and_checks_every_entry`,
    `blobs_to_s3_holds_the_blob_lock_alone_and_fails_naming_it_when_held`,
    `an_object_of_the_wrong_size_under_an_artifact_fails_the_check_naming_it`;
  - [`tests/stateless_instance.rs`](../../crates/fleet-server-ha/tests/stateless_instance.rs):
    `blobs_to_s3_names_a_missing_or_wrong_argument`,
    `blobs_to_s3_copies_an_entrys_artifact_into_the_bucket_and_checks_it`.
- PostgreSQL adapters (clauses 2, 3, 4, 9, 10 and 21). One port contract test per port runs
  against both adapters, with the partial-write and undecodable-row tests beside them:
  - [`postgres/agents.rs`](../../crates/fleet-server-ha/src/stores/postgres/agents.rs):
    `the_agent_port_contract_holds_on_the_filesystem`,
    `the_agent_port_contract_holds_on_postgres`,
    `stored_assignments_are_held_to_the_write_rules_on_the_filesystem`,
    `stored_assignments_are_held_to_the_write_rules_on_postgres`,
    `a_rollout_that_fails_leaves_no_assignment_on_the_filesystem`,
    `a_rollout_that_fails_leaves_neither_revisions_nor_assignments_on_postgres`,
    `an_agent_row_that_does_not_decode_fails_the_read_that_meets_it_naming_it`,
    `the_query_reads_the_stored_presence_and_opening_reads_the_assignments_alone`,
    `the_count_of_agents_follows_every_addition_and_removal_and_decides_the_ceiling`,
    `the_count_is_kept_in_its_own_schema_whatever_the_writing_session_names_first`,
    `two_creations_at_once_with_one_place_left_create_one_record`,
    `a_creation_commits_without_its_flush_and_no_other_call_does`,
    `a_read_that_began_before_a_release_does_not_undo_what_it_pins`,
    `a_read_that_ends_first_leaves_what_an_older_read_in_flight_is_decided_by`,
    `two_reads_on_their_own_threads_under_a_commit_keep_what_it_pins`;
  - [`postgres/configs.rs`](../../crates/fleet-server-ha/src/stores/postgres/configs.rs):
    `the_configuration_port_contract_holds_on_the_filesystem`,
    `the_configuration_port_contract_holds_on_postgres`,
    `a_write_that_fails_leaves_nothing_of_itself_on_the_filesystem`,
    `a_write_that_fails_leaves_nothing_of_itself_on_postgres`,
    `a_configuration_row_that_does_not_decode_fails_the_load_naming_it`;
  - [`postgres/deployments.rs`](../../crates/fleet-server-ha/src/stores/postgres/deployments.rs):
    `the_deployment_port_contract_holds_on_the_filesystem`,
    `the_deployment_port_contract_holds_on_postgres`,
    `a_stored_deployment_is_held_to_the_write_rules_on_the_filesystem`,
    `a_second_package_of_one_agent_type_cannot_be_stored_on_postgres`,
    `a_write_that_fails_leaves_the_deployment_as_it_was_on_the_filesystem`,
    `a_write_that_fails_leaves_the_deployment_as_it_was_on_postgres`,
    `a_deployment_row_that_does_not_decode_fails_the_load_naming_it`;
  - [`postgres/packages.rs`](../../crates/fleet-server-ha/src/stores/postgres/packages.rs):
    `the_package_port_contract_holds_on_the_filesystem`,
    `the_package_port_contract_holds_on_postgres`,
    `a_package_put_is_whole_or_nothing_on_the_filesystem`,
    `a_package_put_is_whole_or_nothing_and_a_bad_row_is_named_on_postgres`;
  - [`postgres/bootstrap.rs`](../../crates/fleet-server-ha/src/stores/postgres/bootstrap.rs):
    `the_bootstrap_port_contract_holds_on_the_filesystem`,
    `the_bootstrap_port_contract_holds_on_postgres`, `an_issuance_is_one_row_or_none`,
    `an_issuance_within_the_bound_holds_on_the_filesystem`;
  - [`postgres/enrolment.rs`](../../crates/fleet-server-ha/src/stores/postgres/enrolment.rs):
    `the_enrolment_port_contract_holds_on_the_filesystem`,
    `the_enrolment_port_contract_holds_on_postgres`,
    `the_enrolment_acts_hold_on_the_filesystem`,
    `the_enrolment_approvals_hold_on_the_filesystem`,
    `the_enrolment_approvals_hold_on_postgres`,
    `closing_or_ending_the_window_leaves_nothing_of_itself_when_it_fails`,
    `an_enrolment_take_that_fails_leaves_nothing_of_itself_on_the_filesystem`,
    `an_enrolment_take_that_fails_leaves_nothing_of_itself_on_postgres`,
    `an_enrolment_save_that_fails_part_way_leaves_nothing_of_itself_on_the_filesystem`,
    `an_enrolment_save_that_fails_part_way_leaves_nothing_of_itself_on_postgres`;
  - [`postgres/ledger.rs`](../../crates/fleet-server-ha/src/stores/postgres/ledger.rs):
    `the_ledger_port_contract_holds_on_the_filesystem`,
    `the_ledger_port_contract_holds_on_postgres`,
    `a_save_that_fails_part_way_leaves_nothing_of_itself`,
    `the_list_version_moves_with_each_revocation_and_lift_and_names_only_the_list_held`,
    `one_list_version_never_names_two_gateway_bodies`,
    `a_register_change_moves_the_list_version`,
    `the_prune_keeps_an_entry_a_valid_renewal_in_the_database_descends_from`;
  - [`tests/instances.rs`](../../crates/fleet-server-ha/tests/instances.rs):
    `a_renewal_whose_notification_is_missed_is_refused_once_its_predecessor_is_revoked`.
- The approval and its certificate (clauses 2, 9 and 21):
  - [`postgres/enrolment.rs`](../../crates/fleet-server-ha/src/stores/postgres/enrolment.rs):
    `an_approval_whose_commit_fails_records_nothing_and_a_second_records_one_certificate`,
    `two_instances_approving_one_request_whose_first_commit_fails_sign_it_once_more`,
    `an_approval_whose_register_entry_is_refused_rolls_its_decision_back`,
    `a_commit_the_database_refuses_is_answered_as_a_refusal`,
    `only_an_error_at_the_commit_is_a_certain_rollback`,
    `a_read_back_waits_for_the_transaction_that_holds_the_request`;
  - [`enrolment.rs`](../../crates/fleet-server/src/trust/enrolment.rs):
    `a_commit_that_landed_and_whose_answer_was_lost_is_read_back_as_approved`,
    `a_signature_whose_decision_was_not_written_is_recorded_undecided`,
    `a_read_back_that_finds_another_certificate_rolls_the_signature_back`,
    `a_refusal_the_database_answers_is_rolled_back_without_a_read_back`;
  - [`fleet/approval.rs`](../../crates/fleet-server/src/fleet/approval.rs):
    `an_approval_on_files_whose_register_entry_fails_takes_its_decision_back`,
    `a_decision_found_at_startup_without_its_register_entry_waits_again`,
    `the_audit_record_of_an_approval_that_did_not_commit_verifies_and_names_it_undecided`.
- The connection, the pool, the schema and the lease (clauses 22 to 25):
  - [`postgres/mod.rs`](../../crates/fleet-server-ha/src/stores/postgres/mod.rs):
    `the_connection_requires_tls_unless_the_configuration_waives_it`,
    `the_database_certificate_is_verified_against_its_root_and_its_host_name`,
    `a_password_file_others_may_read_fails_startup_naming_it`,
    `pg_variables_change_neither_the_database_nor_plaintext`,
    `an_unreachable_database_fails_startup_naming_it`,
    `a_database_that_never_answers_fails_startup_within_the_bound`,
    `a_database_that_stops_answering_fails_the_call_within_the_bound`,
    `the_embedded_schema_applies_on_an_empty_database`,
    `the_server_applies_its_schema_and_refuses_a_newer_one`,
    `migration_5_names_a_deployment_it_cannot_split`,
    `a_second_instance_that_must_be_alone_fails_startup_naming_it`,
    `a_server_that_loses_its_lock_logs_it_and_writes_nothing_more`;
  - [`postgres/agents.rs`](../../crates/fleet-server-ha/src/stores/postgres/agents.rs):
    `the_pool_holds_what_pool_size_names_and_half_of_it_creates`,
    `a_creation_waits_for_a_pooled_connection_longer_than_any_other_call`,
    `creations_waiting_for_their_lock_leave_the_pool_to_the_other_calls`;
  - [`config.rs`](../../crates/fleet-server/src/config.rs):
    `the_pool_size_is_checked_and_reaches_the_pool`,
    `the_record_store_is_chosen_and_checked_naming_the_key`,
    `the_record_store_is_configured_from_the_environment_too`;
  - [`postgres/schema.rs`](../../crates/fleet-server-ha/src/stores/postgres/schema.rs):
    `the_migrations_are_numbered_and_this_server_understands_them`, `a_pin_is_counted_by_index`;
  - [`postgres/lease.rs`](../../crates/fleet-server-ha/src/stores/postgres/lease.rs):
    `the_live_leases_are_those_neither_lapsed_nor_released`;
  - [`tests/stateless_instance.rs`](../../crates/fleet-server-ha/tests/stateless_instance.rs):
    `an_instance_takes_its_lease_before_it_opens_a_listener`. It holds the lock its lease is taken
    under elsewhere, and observes that neither plane takes a connection until the instance holds a
    lease.
- The steps of the schema (clause 22):
  - `a_server_of_0_7_1_refuses_the_schema_once_a_migration_of_0_8_0_is_applied` in
    [`postgres/mod.rs`](../../crates/fleet-server-ha/src/stores/postgres/mod.rs). 0.7.1 takes the
    schema of migrations 1 and 2. After each of migrations 3 to 10 it refuses the schema, naming
    0.8.0, and leaves it as it was.
  - `a_shared_instance_migrates_nothing_while_a_server_holds_the_database_alone` in the same file.
    The exclusive lock is held on the schema of migrations 1 and 2, as a running Server of 0.7.1
    holds it. An instance that shares the database fails startup, and the schema is left as it
    was. Once the lock is free the instance migrates and starts.
  - `a_migration_only_adds` in
    [`postgres/schema.rs`](../../crates/fleet-server-ha/src/stores/postgres/schema.rs). It admits
    `ALTER COLUMN … SET DEFAULT` and migration 20's drop of exactly the three columns of the pair.
    It admits no other removal.
  - `only_a_default_passes_for_an_altered_column` in the same file. It refuses every other change
    of a column.
  - `the_contract_pair_is_dropped_and_names_0_8_5` in the same file. On a migrated database it
    finds none of the three columns. It finds migrations 19 and 20 naming 0.8.4 and 0.8.5.
  - `an_instance_of_0_8_6_refuses_to_start_beside_a_live_lease_older_than_0_8_5` in
    [`postgres/mod.rs`](../../crates/fleet-server-ha/src/stores/postgres/mod.rs). The refusal leaves
    the schema of 0.8.5 as it was. Its message names the lease's release, 0.8.5 and its own. Beside
    a lease of 0.8.5 the instance migrates and serves.
- No disk, and the copy into PostgreSQL (clauses 1, 16, 19 and 27):
  - [`fs/mod.rs`](../../crates/fleet-server/src/stores/fs/mod.rs):
    `a_data_dir_beside_the_database_holds_the_blobs_alone`. The Server makes `blobs/` in a
    `data_dir` beside the database with the filesystem blob store. It keeps `audit/` there only as
    the archive an older Server left. Beside it, `a_data_directory_read_in_place_is_not_written`;
  - [`config.rs`](../../crates/fleet-server/src/config.rs):
    `with_postgresql_and_s3_a_named_data_dir_fails_startup_naming_it`. With S3 the Server has no
    `data_dir` and refuses one the configuration names;
  - [`tests/stateless_instance.rs`](../../crates/fleet-server-ha/tests/stateless_instance.rs):
    `a_bucket_that_fails_startup_leaves_no_lease_behind`,
    `a_server_on_postgresql_and_s3_serves_from_a_directory_it_cannot_write`,
    `the_image_read_only_and_without_a_volume_serves_on_postgresql_and_s3`;
  - [`postgres/import.rs`](../../crates/fleet-server-ha/src/stores/postgres/import.rs):
    `migrate_to_postgres_carries_every_record_and_leaves_the_old_data_dir`,
    `a_copy_checks_the_database_before_it_touches_anything`,
    `a_copy_that_fails_leaves_the_database_without_the_servers_tables`,
    `migrate_to_postgres_with_s3_uploads_the_referenced_blobs_and_takes_no_data_dir`;
  - [`tests/both_programs.rs`](../../crates/fleet-server-ha/tests/both_programs.rs):
    `migrate_to_postgres_takes_a_data_dir_with_the_filesystem_blob_store_alone`.
- The commits the Agent adapter keeps (clause 28), in
  [`postgres/agents.rs`](../../crates/fleet-server-ha/src/stores/postgres/agents.rs):
  `the_commits_kept_for_reads_in_flight_do_not_grow_without_one`,
  `under_overlapping_reads_the_commits_kept_follow_the_oldest_read_in_flight` and
  `a_read_that_ends_first_leaves_what_an_older_read_in_flight_is_decided_by`.
- Q-2: these tests carry `Verifies: Q-2` beside this record's marker, in
  [`postgres/agents.rs`](../../crates/fleet-server-ha/src/stores/postgres/agents.rs):
  - `the_count_of_agents_follows_every_addition_and_removal_and_decides_the_ceiling`, which also
    carries the marker of [SRV-fleet-record-agents-hosts](SRV-fleet-record-agents-hosts.md);
  - `the_commits_kept_for_reads_in_flight_do_not_grow_without_one`;
  - `under_overlapping_reads_the_commits_kept_follow_the_oldest_read_in_flight`.
- The tests below carry the marker of
  [SRV-instances-share-one-database](SRV-instances-share-one-database.md) beside this record's.
  They decide that two writers on the database keep both of what they write. They decide that two
  writers count both writes against a bound. They also decide that instances started together
  apply the migrations once:
  - [`tests/instances.rs`](../../crates/fleet-server-ha/tests/instances.rs):
    `two_revocations_committed_at_once_on_two_instances_are_both_kept`,
    `an_instance_with_an_older_floor_in_memory_cannot_lower_the_stored_one`,
    `two_revisions_rolled_out_at_once_on_two_instances_are_both_kept`,
    `two_entries_added_at_once_on_two_instances_are_both_kept`,
    `two_members_added_at_once_on_two_instances_are_both_kept`,
    `this_release_starts_beside_a_live_lease_of_0_8_0_and_migrates_once`,
    `two_versions_serve_side_by_side_and_the_newer_migrates_once`,
    `an_instance_without_a_lease_closes_its_listeners_until_it_holds_a_new_one`, which opens the
    listeners again only once the instance holds a new lease;
  - [`postgres/ledger.rs`](../../crates/fleet-server-ha/src/stores/postgres/ledger.rs):
    `two_binders_of_one_host_bind_both_without_a_deadlock`,
    `a_gateway_mark_finds_a_host_another_instance_wrote`;
  - [`postgres/enrolment.rs`](../../crates/fleet-server-ha/src/stores/postgres/enrolment.rs):
    `two_takers_at_the_queues_bound_take_one_request_between_them`;
  - [`postgres/lease.rs`](../../crates/fleet-server-ha/src/stores/postgres/lease.rs):
    `instances_that_share_the_database_each_hold_a_lease`,
    `an_instance_that_must_be_alone_is_alone`.
- CI runs the S3 and PostgreSQL tests in jobs with a rustfs and a PostgreSQL service. They are
  reported skipped where no store is named.
- `cargo tree` of the Server contains neither `aws-lc-rs` nor `openssl`. `cargo-deny` fails on a
  licence or source outside the allow list.
