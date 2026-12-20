# Ticket: A copy into PostgreSQL refuses a `--data-dir` inside the old `data_dir`

## What to build

`server-ha migrate-to-postgres --from <data_dir> --data-dir <new>` promises to change nothing in the
old `data_dir`, which stays as the backup
([SRV-state-stores-contract-pair §27](../../adr/SRV-state-stores-contract-pair.md)). It does not
check that `<new>` lies outside it.

Since the copy takes its lock first (bfa70dd59), a `<new>` inside the old one, such as
`fleet-data/pg`, makes the copy fail and leaves the old directory changed:

1. `DataDirLock::exclusive` creates `fleet-data/pg/server.lock`.
2. `copy` then checks the layout of `fleet-data`, finds `pg` and stops.
3. The cleanup empties `pg` and keeps `pg/server.lock`.

A temporary test at 3a5dde905, against PostgreSQL, showed it. Each run of the copy ended with this
message, and opening the old `data_dir`, as a Server's start does, failed with the same one:

```text
…/old/pg is not part of the data directory's layout — this Server reads no other; move it aside,
or run this program's command `migrate` for a layout an older Server wrote
```

So the Server on files no longer starts either, until the operator removes `pg`. The message names
the directory, but not that the command made it nor that `--data-dir` has to lie elsewhere. No
record is lost. Before the lock the copy succeeded, as it checked the layout before it created
`<new>`, and left the backup just as unable to start.

After this ticket the copy refuses such a `--data-dir` before it creates anything, and says why.

## Acceptance criteria

- [ ] Given `--data-dir` inside the directory of `--from`, when the copy runs, then it fails naming
      both, says that the new directory has to lie outside the old one, and the old `data_dir` is
      unchanged: no directory, no file, no mode.
- [ ] Given such a `--data-dir` written with `..` or through a symbolic link, when the copy runs,
      then it is refused the same way, though the directory does not exist yet.
- [ ] Given a `--data-dir` beside the old one whose name begins alike, such as `fleet-data-pg`, the
      example of the manual, when the copy runs, then it is taken.
- [ ] `scripts/check-all.sh` is green.

## Read first

- Touches: `crates/fleet-server-ha/src/stores/postgres/import.rs`
- [SRV-state-stores-contract-pair §27](../../adr/SRV-state-stores-contract-pair.md) and
  [SRV-one-server-per-data-dir §5](../../adr/SRV-one-server-per-data-dir.md)
- The seam: `run_in`, before its first `refuse_unless_empty`. The refusal needs no database, as
  `a_copy_checks_the_database_before_it_touches_anything` needs none; its `snapshot` of the old
  directory decides that nothing changed.

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
caps open unattended work at zero.
