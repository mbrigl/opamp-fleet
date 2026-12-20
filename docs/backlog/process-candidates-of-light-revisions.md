# Process candidates of light design revisions

**Kind:** process.

**Observed.** A light design revision files a ticket only for a finding that prevents a defect of
the product
([DEV-design-revision-light-by-default §1](../adr/DEV-design-revision-light-by-default.md)).
Each finding about a check, a convention, a script, CI, or the record goes here as one line, with
its evidence and the date of the revision that found it.

The deep revision of 2026-12-13 took up each line before it. Open since:

- 2026-12-20, checks: four checks that read sources by a path written into them did not read
  `fleet-server-ha`, and passed without the code that had moved there: the crates that forbid unsafe
  code in `scripts/check-build-hardening.sh`, `the_stores_declare_no_port`, the one reader of
  a certificate request in `trust/ca.rs`, and the shared lookups in `attribute_reads.rs`. Only a
  review saw it (c1dc3debd, fixed in a4a11685f). Such a check could fail on a crate of the workspace
  that it neither reads nor exempts.
- 2026-12-20, check: `scripts/check-traceability.sh` reads the file of a test only in "`name` in
  `path`", not in a list that stands under its path. So `SRV-state-stores-contract-pair` still
  places `migrate_to_postgres_takes_a_data_dir_with_the_filesystem_blob_store_alone` in
  `tests/migrate_cli.rs` of `fleet-server`, which lost it, and the check passes. The hand-offs of
  tickets 03 to 05 of `ha-server-apart` found others by hand; #333 lists the ADRs.
- 2026-12-20, checks: a test that needs S3 returns early without a bucket, and nextest counts it as
  passed. A log target in `stateless_instance.rs` that the move had changed was still wrong after
  the last review (fixed in 20c32fa3d), and criteria 3 and 5 of ticket 07 of `ha-server-apart`
  (#333) rested on CI. `scripts/check-store.sh` fails on a skipped test once a store is named; a run
  by nextest alone does not say how many it skipped.
- 2026-12-20, convention: two commits that move files alone do not compile (3a2b3979f, db002a456),
  so that Git follows the files as renames, and a bisect has to skip them.
  [`docs/CONVENTIONS.md`](../CONVENTIONS.md) asks that no commit between be red alone. It could say
  whether a move apart from its edits is an exception.
- 2026-12-20, test: `an_enrolment_and_a_renewal_each_issue_one_certificate_over_websocket` failed
  once on a Windows runner (#335, job 156195193183). Its Client has a heartbeat of one second, so a
  Server silent for one second loses the connection. The reconnect waited 16 seconds, and the
  certificate, which lives 20 seconds in this test, was refused with 401 from then on.

**Idea.** The human decides later which lines become tickets. The next deep revision takes this
entry up
([DEV-design-revision-light-by-default §2](../adr/DEV-design-revision-light-by-default.md)): each
line the human keeps becomes a ticket, and the lines filed or dropped leave the entry. A line
marked `Drafted:` is a template finding: it stays for the human to send as an issue of the
template or not.
