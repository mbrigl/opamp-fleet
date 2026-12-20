# A copy into PostgreSQL whose commit answer is lost says that nothing was written

**Kind:** defect.

**Observed.** `copy` in `crates/fleet-server-ha/src/stores/postgres/import.rs` adds "nothing was
written into the database" to every error of its transaction, that of `commit()` included. Where
the connection ends after the database has committed and before its answer arrives, the records
are there and the message denies it. `run_in` then removes the copied `blobs/`, and a second run
is refused, since the tables exist. Read in the code by the design revision of 2026-12-20, not
reproduced. The old `data_dir` is intact, so nothing is lost.

**Idea.** An error of the commit says that the outcome is unknown and how to tell: where the
tables exist, drop them and run the copy again. The copied `blobs/` can go as they do now.
