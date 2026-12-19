# SRV-one-server-per-data-dir: A Server locks its data directory and refuses one that another Server holds

- **Status:** 🟡 proposed
- **Date:** 2026-12-19
- **Deciders:** Markus Brigl
- **Applies to:** the opening of `data_dir` in `crates/fleet-server/src/main.rs` and `crates/fleet-server/src/stores/fs/`, the offline commands that write or copy a `data_dir` (`server migrate`, `server migrate-to-postgres`, `server blobs-to-s3`), and the documents that tell an operator how to run, back up or replace a Server on files

## Context

With `[database] store = "fs"` there is one Server. It loads every record at startup and answers
from memory
([SRV-state-stores-contract-pair §3](SRV-state-stores-contract-pair.md)). The filesystem adapter
may write a whole file for each call, as one Server is its only writer
([SRV-state-stores-contract-pair §2](SRV-state-stores-contract-pair.md)).

Nothing holds that. The code at `main` 553482290 takes no lock on `data_dir`. Two Servers on one
directory each keep their own copy in memory and write over the other's files. What that costs:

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

We will have every process that writes a data directory hold an exclusive lock on it, and fail
when another process holds it.

1. **The lock.**
   - It is the operating system's lock on the file `data_dir/server.lock`, taken with the standard
     library's `File::try_lock`.
   - The Server takes it before it reads or repairs any other file of `data_dir`, and before it
     opens a listener.
   - It holds the lock until the process ends. The operating system releases it then, after a
     crash too.
   - The file stays. Its presence means nothing, only the lock does. Nobody has to delete it.
   - It has mode `0600`, as every file of `data_dir`, and holds nothing.

2. **A second Server fails startup.**
   - It does not wait and does not retry. The service manager or the orchestrator starts it again.
   - The message names the directory, and says that another process holds it.
   - It changes no file of the directory before it fails.

3. **A lock that cannot be taken fails startup as well.** A filesystem without locks answers with
   an error. The message then names the directory and that error. The Server never goes on
   without the lock, and no key turns the lock off.

4. **The offline commands take the same lock.**
   - A command that copies from a `data_dir` or writes into one takes it first. It fails beside a
     running Server.
   - `server migrate-to-postgres` changes nothing in the directory it reads
     ([SRV-state-stores-contract-pair §27](SRV-state-stores-contract-pair.md)). So it locks a
     `server.lock` that exists, and creates none where none does.
   - `server audit-verify` takes no lock, since it reads the record of a running Server.

5. **It holds wherever a Server has a `data_dir`.** That includes a Server on PostgreSQL that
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
- Negative / trade-offs: a filesystem without locks no longer serves as a `data_dir`.
- Negative / trade-offs: on NFS mounted with `local_lock` two hosts do not see each other's lock.
  The manual names it.
- Follow-ups: a standby that takes over, if one is wanted.

## Enforcement

Tests that start the real Server will carry `Verifies: SRV-one-server-per-data-dir`:

- a second Server on one `data_dir`, with other ports, exits with an error that names the
  directory (clause 2);
- that second Server changes no file there, and the first one serves on (clauses 1 and 2);
- a Server starts on the `data_dir` of one that was killed, with `server.lock` still there
  (clause 1);
- an offline command fails beside a running Server, and `server audit-verify` does not (clause 4).

**Not mechanically decidable:** the answer of a filesystem without locks (clause 3). CI mounts no
such filesystem. Review checks that the error ends the start.
