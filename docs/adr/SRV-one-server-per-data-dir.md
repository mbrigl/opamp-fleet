# SRV-one-server-per-data-dir: A Server locks its data directory and refuses one that another Server holds

- **Status:** 🟢 accepted
- **Date:** 2026-12-19
- **Deciders:** Markus Brigl
- **Applies to:** the opening of `data_dir` in `crates/fleet-server/src/program.rs` and `crates/fleet-server/src/stores/fs/`, the layout of `data_dir` that `crates/fleet-server/src/stores/fs/mod.rs` checks, the offline commands that write or copy a `data_dir` (`server migrate`, `server-ha migrate-to-postgres`, `server-ha blobs-to-s3`) in `crates/fleet-server/src/migrate.rs` and `crates/fleet-server-ha/src/stores/postgres/import.rs`, `docs/manual/server.md`, and the documents that tell an operator how to run, back up or replace a Server on files

## Context

With `[database] store = "fs"` there is one Server. It loads every record at startup and answers
from memory
([SRV-state-stores-contract-pair §3](SRV-state-stores-contract-pair.md)). The filesystem adapter
may write a whole file for each call, as one Server is its only writer
([SRV-state-stores-contract-pair §2](SRV-state-stores-contract-pair.md)).

Without a lock nothing holds that, and the code before 2026-12-20 took none. Two Servers on one
directory would each keep their own copy in memory and write over the other's files. What that
costs:

- A revocation one of them wrote is lost when the other writes the list from its own memory. The
  revoked certificate is then admitted again.
- Both append to one audit chain from the same last line. `server audit-verify` then finds the
  record broken, as if someone had changed it
  ([SEC-audit-records-chained](SEC-audit-records-chained.md)).
- Assignments, the enrolment queue and the register diverge in the same way.

The ports catch a second Server only on the same host with the same addresses. They do not catch
it with another configuration, in a second container on one volume, or on a second host that
mounts the directory. An operator who runs an active and a standby Server over shared storage
meets exactly this case when the old one still runs.

On PostgreSQL the question is answered. An instance that must be alone takes an exclusive lock
and fails startup beside another
([SRV-state-stores-contract-pair §23](SRV-state-stores-contract-pair.md)). The files have no
counterpart.

The human chose on 2026-12-19 that the Server refuses the second one, as a decision of its own.

## Decision

We will lock a data directory before any process writes it or copies from it, and fail when the
lock is refused.

1. **The lock.**
   - It is the operating system's lock on the file `data_dir/server.lock`, taken with the standard
     library's `File::try_lock`.
   - The Server takes it before it reads or repairs any other file of `data_dir`, and before it
     opens a listener.
   - It holds the lock until the process ends. The operating system releases it then, after a
     crash too.
   - The file stays. Its presence means nothing, only the lock does.
   - It has mode `0600`, as every file of `data_dir`, and holds nothing.
   - It is created in place
     ([SRV-state-stores-contract-pair §1](SRV-state-stores-contract-pair.md)). A temporary file and
     a rename would lock a file that another process replaces.

2. **`server.lock` joins the layout of `data_dir`.**
   - The table of [PKG-versions-high-water-mark-floor §23](PKG-versions-high-water-mark-floor.md)
     names it, as a file that is no record. Every entry the layout does not name fails startup.
   - With `[database] store = "postgres"` and the filesystem blob store it stands beside `blobs/`.
     It must not count there as a record of the filesystem store.
   - A `data_dir` that holds nothing but `server.lock` counts as empty, where
     [SRV-state-stores-contract-pair §26](SRV-state-stores-contract-pair.md) and
     [SRV-state-stores-contract-pair §27](SRV-state-stores-contract-pair.md) ask for an empty one.

3. **A second Server fails startup.**
   - It does not wait and does not retry. The service manager or the orchestrator starts it again.
   - The message names the directory, and says that another process holds it.
   - It changes no file of the directory before it fails.

4. **A lock that cannot be taken fails as well.** A filesystem without locks answers with an
   error. The message then names the directory and that error. Neither the Server nor a command
   goes on without the lock, and no key turns the lock off.

5. **The offline commands take the lock too.**
   - A command that writes into a `data_dir` takes the lock of clause 1 on it. These are `server
     migrate` and `server-ha migrate-to-postgres --data-dir`.
     - It checks that the directory is empty once it holds the lock.
     - When `server-ha migrate-to-postgres` fails, it removes what it copied, as today, and leaves
       `server.lock`.
     - `server migrate` removes nothing when it fails, as today. The operator empties the
       directory. `server.lock` may stay.
   - A command that only reads a `data_dir` takes a shared lock on `server.lock`, through a file
     opened for reading. These are `server-ha migrate-to-postgres --from` and
     `server-ha blobs-to-s3`.
     - It fails beside a running Server. Two such commands do not exclude each other.
     - Where the directory has no `server.lock`, it creates none and goes on. So it changes nothing
       in the directory
       ([SRV-state-stores-contract-pair §19](SRV-state-stores-contract-pair.md),
       [SRV-state-stores-contract-pair §27](SRV-state-stores-contract-pair.md)).
   - `server audit-verify` takes no lock, since it reads the record of a running Server.
   - The old `config_dir` and `packages_dir` that `server migrate` reads are no `data_dir`, and get
     no lock.

6. **It holds wherever a Server has a `data_dir`.** That includes a Server on PostgreSQL that
   keeps its blobs there. The lock on the database stands beside it.

**Out of scope:**

- a standby that waits for the lock and takes over;
- fencing a host that lost its mount while its Server still runs;
- the Client's data directory.

## Latitude

- Where in the code the lock is taken and what type holds it: no ADR.
- The wording of the messages: no ADR.

## Alternatives considered

- **A file with the process id.** It survives a crash, and the next start must guess whether the
  process still lives. Ids are used again, and mean nothing in another container or on another
  host.
- **A file created only when it does not exist.** It too survives a crash. The Server would not
  start again before someone deleted it.
- **The second Server waits for the lock.** It would give a standby for free. But a start by
  mistake would look like a hang, and a takeover needs more than a lock. It stays out of scope.
- **A key that turns the lock off.** It would serve a filesystem without locks. It would be set
  once and forgotten, and the damage comes later.
- **Leave it to the operator.** The manual can ask for one Server. The damage, a revoked
  certificate admitted again, is too large for a sentence in a manual.

## Sources / Prior art

- The standard library's `std::fs::File::try_lock`, read in the source of Rust 1.99.0: `flock`
  with `LOCK_EX` and `LOCK_NB` on Unix, `LockFileEx` on Windows, released when the file is closed.
- `flock(2)`, <https://man7.org/linux/man-pages/man2/flock.2.html>: released when every descriptor
  of the open file is closed. Since Linux 2.6.12 an NFS client carries it out as a byte-range lock
  on the whole file. The mount option `local_lock` makes it local to the host again.
- [SRV-state-stores-contract-pair §23](SRV-state-stores-contract-pair.md), the same rule on
  PostgreSQL.
- A search of `crates/` at `main` 553482290 for a lock on a file: only tests take one.

## Consequences

- Positive: two Servers can no longer undo each other's revocations or break the audit chain by
  accident.
- Positive: an operator who runs a cold standby over shared storage gets a refusal instead of
  damage, where the storage carries locks between hosts.
- Negative / trade-offs: an update that starts the new Server before the old one ended fails. On
  files it was never safe. The manual says to stop the old one first.
- Negative / trade-offs: an earlier release knows no `server.lock` and refuses it as a file outside
  the layout. Who goes back to one deletes the file first, with the Server stopped. The manual and
  the changelog say so.
- Negative / trade-offs: an earlier release takes no lock. During the first update the new Server
  does not notice an old one that still runs.
- Negative / trade-offs: a filesystem without locks no longer serves as a `data_dir`. A start that
  failed there leaves `server.lock`, which a command that copies from the directory cannot lock
  either. The manual says to delete the file, with no Server running.
- Negative / trade-offs: on NFS mounted with `local_lock` two hosts do not see each other's lock.
  The manual names it.
- Follow-ups: a standby that takes over, if one is wanted.

## Enforcement

These tests carry `Verifies: SRV-one-server-per-data-dir`:

- `crates/fleet-server/tests/data_dir_lock.rs`: `a_second_server_on_one_data_dir_fails_its_start`,
  `a_lock_that_cannot_be_taken_fails_the_start` and
  `the_offline_commands_fail_beside_a_running_server`;
- `crates/fleet-server-ha/tests/both_programs.rs`:
  `the_copies_into_a_shared_store_fail_beside_a_running_server`;
- `crates/fleet-server-ha/tests/stateless_instance.rs`:
  `a_server_on_postgresql_locks_the_data_dir_of_its_blobs`;
- `crates/fleet-server-ha/src/stores/postgres/import.rs`:
  `a_copy_that_fails_leaves_the_database_without_the_servers_tables`;
- `crates/fleet-server/src/stores/fs/lock.rs`: `a_writer_is_alone_and_readers_share`,
  `a_reader_creates_no_lock_file` and `the_lock_file_is_owner_only_and_empty`;
- `crates/fleet-server/src/stores/fs/mod.rs`:
  `the_locks_file_is_part_of_the_layout_and_no_record`;
- `crates/fleet-server/src/migrate.rs`: `a_migration_takes_the_lock_of_an_empty_data_dir`.

Together, most of them on the real Server, they decide:

- a second Server on one `data_dir`, with other ports, exits with an error that names the
  directory (clause 3);
- that second Server changes no file there, and the first one serves on (clauses 1 and 3);
- a Server starts on the `data_dir` of one that was killed, with `server.lock` still there
  (clauses 1 and 2);
- a Server whose `server.lock` cannot be opened, as a directory stands in its place, fails startup
  (clause 4);
- each command that writes fails beside a running Server (clause 5);
- `server-ha migrate-to-postgres` runs again after a copy that failed, and `server migrate` on a
  directory that holds `server.lock` alone (clauses 2 and 5);
- a command that reads fails beside a running Server, and creates no file in a directory without
  `server.lock` (clause 5);
- `server audit-verify` runs beside a running Server (clause 5);
- a Server on PostgreSQL with filesystem blobs starts twice in a row on one `data_dir`, and a
  second one beside it fails (clauses 2 and 6).

**Not mechanically decidable:** the answer of a filesystem without locks (clause 4). CI mounts no
such filesystem. Review checks that the error ends the start.
