# DEV-tested-behaviour-into-record: Behaviour a test decides is stated in the record that governs it

- **Status:** 🟢 accepted
- **Date:** 2026-12-03
- **Deciders:** Markus Brigl
- **Applies to:** the clauses this decision hands to CLT-accounts-network-and-sysusers, CLT-server-manages-set-and-logging, CLT-panic-reported-after-restart, CLT-uninstall-purges-guarded-roots, CLT-plugins-act-through-the-core, PKG-signed-packages-and-delivery, SEC-writes-held-to-pace-floor, SRV-state-stores-contract-pair and SEC-append-only-audit-record, and the tests its Enforcement names
- **Supersedes:** [CLT-accounts-network-and-sysusers](CLT-accounts-network-and-sysusers.md),
  [CLT-server-manages-set-and-logging](CLT-server-manages-set-and-logging.md),
  [CLT-panic-reported-after-restart](CLT-panic-reported-after-restart.md),
  [CLT-uninstall-purges-guarded-roots](CLT-uninstall-purges-guarded-roots.md),
  [CLT-plugins-act-through-the-core](CLT-plugins-act-through-the-core.md),
  [PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md),
  [SEC-writes-held-to-pace-floor](SEC-writes-held-to-pace-floor.md),
  [SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md),
  [SEC-append-only-audit-record](SEC-append-only-audit-record.md)

## Context

The normalization of 2026-12-02 compared each test with the clauses it cites. It found tests that
decide a behaviour no clause states. A reader of the record so misses a bound the code holds, and
a change that drops the bound breaks a test that cites a record without the rule. One test cites
`Q-2` alone, and no record names its cap.

On 2026-12-03 the human chose to state each such behaviour in the record. This ADR is the vehicle
of the normalization's supersession step. Once a human accepts it, the record step moves each
clause below into the record its `Home` names and deletes this ADR. The code does not change. Each
clause states what the code and its test do today.

## Decision

We will state in the record each behaviour a test already decides and no clause states, each in
the record that governs it.

1. **A link on the way to a root is followed only where it is trusted.** The Client follows a
   link above a root only where root or the Client's account owns the link and its directory. That
   directory grants no write to its group or to others. A walk follows at most 40 links. Beneath
   the root no link is followed.
   Home: CLT-accounts-network-and-sysusers.
2. **A privileged enrolment reads each `[tls]` file bounded and only where no account placed it.**
   - The enrolment reads a regular file of at most 1 MiB.
   - It refuses a device or a larger file unread, naming the path.
   - It refuses a path that goes on beneath a root or the state directory without lying directly
     in it, naming the path.
   - Elsewhere the path is the administrator's, and the enrolment follows at most 40 links on it.

   Home: CLT-accounts-network-and-sysusers.
3. **The channel to the second service bounds its handshake and the output it carries.**
   - The second service refuses at once a first message that claims more than 4 KiB.
   - It tells a refused peer so and closes the connection without reading its handshake.
   - It logs a refused connection at most once a minute, with the count of refusals since.
   - A start larger than one message of 1 MiB fails alone, and the connection carries on.
   - The second service relays a line of output in pieces of at most 16 KiB.
   - A Client slow to read the output holds up only that program, never another request.
   - The Client keeps the last 64 KiB per stream of a program run to its end.
   - The Client quotes at most 120 characters of what a peer says, and escapes all but printable
     ASCII.

   Home: CLT-accounts-network-and-sysusers.
4. **No log directory takes from the process account's group.** Where a process account is
   registered, the Client refuses a log directory whose narrowing would take from that group:
   - the state directory;
   - the Supervisors' root, or a directory above it;
   - a Supervisor's directory, or one beneath it;
   - a path that reaches any of them through `..`.

   The Client narrows a real subdirectory of the state directory to `0700`, its log files to
   `0600`. It leaves a log directory elsewhere, or one on a host without a process account, as it
   is.
   Home: CLT-accounts-network-and-sysusers.
5. **A delivered value naming a path under the Supervisors' root is refused like the
   placeholders.**
   - The Client refuses a new or changed `env` value that names the Supervisors' root or a path
     under it.
   - It finds the path in a path list, after an option, and with `.` and `..` resolved.
   - It matches the root as configured and as an absolute path.
   - On Windows it compares without regard to case, and `/` and `\` are one separator.
   - A sibling of the root, the same names further down another path, and a value the running
     block carries stand.

   Home: CLT-server-manages-set-and-logging.
6. **An offered set whose entries cannot all be stored is refused before anything stops.** The
   Client refuses the offer, naming the entry, where an entry's file name is a Windows device name
   or ends in a dot. It refuses it, naming both, where two entries map to one file name without
   regard to case.
   Home: CLT-server-manages-set-and-logging.
7. **An unreadable panic record is removed.** A run removes a `last-panic.json` that does not
   parse as a record or holds more than 1 MiB. It counts and reports no panic from that file.
   Home: CLT-panic-reported-after-restart.
8. **A purge waits for each stopped service, and moves its own program out on Windows.**
   - After each stop, the purge waits up to 60 s for the service to end.
   - Where one still runs, the purge deregisters nothing, removes nothing, and fails naming it.
   - On Windows a purge run from inside the layout root moves its running program out of the root.
   - The program goes into `%TEMP%`, or beside the root where `%TEMP%` lies on another volume.
   - The purge marks the program for deletion at the next restart and removes the root.

   Home: CLT-uninstall-purges-guarded-roots.
9. **The reported effective configuration carries no secret.**
   - The Client reports its `supervisor.toml` with every `bearer_token`, `password` and
     `archive_key` value replaced by `***`.
   - It replaces every value of an `[auth]` section, whatever its key.
   - It finds a secret key in every TOML spelling: a table, a dotted or quoted key, an inline
     table, an array of tables.
   - It keeps comments, order and layout.
   - It reports a text that does not parse as one placeholder line.

   Home: CLT-plugins-act-through-the-core.
10. **Uploads count while they arrive, and a download waits on no thread.**
    - The Server counts an upload still arriving against `max_total_package_bytes`.
    - It removes the staged file of an upload cut off mid-body.
    - The Gateway reads each chunk of a downstream download from the held file only when the
      response asks for it.
    - A download whose peer reads nothing so holds no thread of the blocking pool.

    Home: PKG-signed-packages-and-delivery.
11. **After its close frame, the endpoint reads on for a bounded time.** The endpoint ends its
    side and discards what the peer still sends. It drops the socket once the peer ends its side,
    after 4 MiB, or after 1 s. A cut that ended the session does not shorten this drain.
    Home: SEC-writes-held-to-pace-floor.
12. **The Agent adapter keeps its commits only for the reads in flight.** The PostgreSQL Agent
    adapter notes a commit of this instance only while a read is in flight. It drops each note at
    or below where the oldest read in flight began. With no read in flight, it keeps none.
    Home: SRV-state-stores-contract-pair.
13. **The plain-HTTP peers remembered as recorded are bounded.** The Server remembers at most
    100,000 plain-HTTP peers whose admission it recorded. At the bound it forgets those recorded
    over an hour ago, and all of them where it is still at the bound. A forgotten peer is recorded
    again at its next admission.
    Home: SEC-append-only-audit-record.

**Out of scope:**

- any change to code, the tests included;
- a bound on the Gateway's upstream send, which the normalization states as deliberately open.

## Latitude

None.

## Alternatives considered

- **Leave the behaviour to the tests.** A reader finds a bound only by reading the test. A change
  that drops it then meets a test that cites a record without the rule.
- **Drop the tests.** The behaviour each decides is a bound on input, memory or time that the
  code holds on purpose. Dropping the test leaves the bound undecided.

## Sources / Prior art

- RFC 6455, section 7.1.1, has a server close the TCP connection only after the closing
  handshake, or after a time (clause 11):
  [rfc6455#section-7.1.1](https://www.rfc-editor.org/rfc/rfc6455#section-7.1.1).
- Otherwise none: each clause states what the code already holds.

## Consequences

- Positive: each bound a test decides stands in the record that governs it, with its value.
- Positive: the record step moves thirteen clauses and deletes this ADR, so the set of ADRs does
  not grow.
- Negative / trade-offs: a bound stated in a record changes only by a new decision, where a test
  alone changed with the code.
- Follow-ups: CLT-accounts-network-and-sysusers leaves the operator's `[tls]` files and
  `[logging] dir` out of scope. Its restatement narrows those lines to what clauses 2 and 4 leave
  open. Two tests of clause 3, `a_long_line_is_split_not_lost` and
  `refusals_are_logged_sparingly`, carry no `Verifies:` marker yet.

## Enforcement

The tests below already exist. Each decides the clause named before it.

1. `a_link_above_a_root_is_followed_only_where_it_is_trusted` in
   `crates/fleet-agent/src/storage.rs`.
2. `a_device_a_tls_path_names_is_refused_unread`, `a_tls_file_over_the_bound_is_refused` and
   `a_tls_path_deeper_in_the_account_s_directory_is_refused` in
   `crates/fleet-agent/src/service/enrol.rs`.
3. In `crates/fleet-agent/src/supervisor/channel.rs`:
   `a_handshake_larger_than_a_handshake_is_refused_at_once`,
   `a_refused_peer_is_dropped_at_once`, `refusals_are_logged_sparingly`,
   `a_start_too_large_for_a_message_fails_alone`, `a_long_line_is_split_not_lost`,
   `output_the_client_has_not_read_holds_up_no_request`,
   `what_a_program_run_to_its_end_writes_is_kept_to_its_tail`,
   `a_refusal_is_no_outage_and_quotes_the_peer_bounded_and_escaped` and
   `what_a_peer_says_of_a_program_is_quoted_bounded_and_escaped`.
4. In `crates/fleet-agent/src/logging.rs`:
   `a_log_directory_the_process_accounts_group_passes_through_is_refused`,
   `the_log_directory_and_its_files_are_the_clients_alone`,
   `the_default_log_directory_is_kept_where_the_supervisors_root_is_the_state_directory` and
   `a_log_directory_elsewhere_or_without_a_process_account_is_left_as_it_is`.
5. `a_delivered_value_may_not_name_a_path_under_the_supervisors_root` in
   `crates/fleet-agent/src/reconfigure.rs`;
   `a_windows_path_under_the_root_is_found_without_regard_to_case_or_slash` and
   `a_path_is_under_the_root_only_when_it_starts_there` in
   `crates/fleet-agent/src/supervisor/delivered.rs`.
6. `an_offer_whose_entries_cannot_all_be_stored_is_refused` in
   `crates/fleet-agent/src/reconfigure.rs`.
7. `an_unreadable_record_of_a_panic_is_removed` in `crates/fleet-agent/src/logging.rs`.
8. `a_purge_waits_for_the_stopped_client_and_fails_where_it_still_runs` in
   `crates/fleet-agent/src/service/manager.rs`; on Windows,
   `a_purge_moves_the_running_program_out_of_the_layout_root` in
   `crates/fleet-agent/src/service/layout.rs`.
9. `redaction_masks_credential_values_and_keeps_everything_else`,
   `redaction_masks_every_spelling_of_a_secret_value` and
   `redaction_replaces_text_that_does_not_parse_whole` in `crates/fleet-agent/src/config_file.rs`.
10. `an_upload_in_progress_counts_against_the_ceiling_and_a_cancelled_one_leaves_nothing` in
    `crates/fleet-server/tests/packages.rs`;
    `a_download_its_peer_does_not_read_holds_no_blocking_thread` in
    `crates/fleet-agent/src/gateway/cache.rs`.
11. `a_peer_that_trickles_after_the_close_is_dropped_within_the_drain_time`,
    `a_peer_that_floods_after_the_close_is_dropped_after_the_drain_bytes` and
    `a_session_ended_by_a_revocation_reads_on_after_its_1008_close` in
    `crates/opamp/src/server.rs`.
12. `the_commits_kept_for_reads_in_flight_do_not_grow_without_one`,
    `under_overlapping_reads_the_commits_kept_follow_the_oldest_read_in_flight` and
    `a_read_that_ends_first_leaves_what_an_older_read_in_flight_is_decided_by` in
    `crates/fleet-server/src/postgres/agents.rs`.
13. `the_plain_http_peers_remembered_as_recorded_are_bounded` in
    `crates/fleet-server/src/agent_cases.rs`.

The record step moves each test's `Verifies:` marker with its clause. No test cites this ADR,
which the record step deletes.
