# SEC-client-out-of-core-dumps: Every process of the Client keeps itself out of core dumps and out of reach of its account's processes

- **Status:** 🟢 accepted
- **Date:** 2026-11-29
- **Deciders:** Markus Brigl
- **Applies to:** the start of every process of the `opamp-fleet-agent` program in `crates/fleet-agent/src/main.rs`, the marks and the restored core limit in `crates/fleet-agent/src/platform/process_marks.rs`, the starts of a Managed Process in `crates/fleet-agent/src/supervisor/process.rs` and `crates/fleet-agent/src/supervisor/channel.rs`, and every document that tells an operator how to debug or collect a crash of the Client

## Context

The Client's main process holds secrets: its private key, the archive key, the tokens of its
Supervisor Endpoints, and offered headers.
[SEC-secrets-wiped-client-copies-locked](SEC-secrets-wiped-client-copies-locked.md) wipes them
when they are dropped and keeps the long-lived ones out of swap. It leaves core dumps to this
record. While a secret lives, two ways read it:

- **A core dump.** A crash, or a signal such as `SIGQUIT`, writes the process's memory to a file.
  systemd-coredump, apport and abrt keep such files under `/var`, readable by administrators and
  often shipped off the host for analysis.
- **A process of the same account.** On Linux, a process of the same uid may attach with
  `ptrace` and read the memory, unless `kernel.yama.ptrace_scope` forbids it. Its default differs
  by distribution. The standard install runs the Client and its Managed Processes under one
  account ([CLT-accounts-network-and-sysusers](CLT-accounts-network-and-sysusers.md)). A
  compromised Managed Process could thus read the Client's private key.

The second service closes itself this way
([CLT-accounts-network-and-sysusers §19](CLT-accounts-network-and-sysusers.md)). It marks itself
not dumpable with `prctl(PR_SET_DUMPABLE, 0)` before anything else. `execve` resets the mark, so
the programs it starts are dumpable as usual.

Linux ties both ways to one flag: a process that is not dumpable writes no core dump, and no
process of its account without `CAP_SYS_PTRACE` attaches to it or reads its memory under `/proc`.
A core limit of zero stops the dump on every Unix the Client supports. macOS already refuses
`task_for_pid` to unprivileged processes, so a core limit of zero closes the dump there. Windows
writes no dump of a service unless an administrator turns on Windows Error Reporting's local
dumps.

## Decision

We will mark every process of the Client not dumpable and set its core limit to zero before it
reads a secret.

1. **The marks come first.**
   - `main` must set them right after the panic hook and before it parses the command line.
   - The marks hold for every subcommand: the service, the second service and the CLI alike.
2. **On Linux, the process is not dumpable.**
   - The Client must call `prctl(PR_SET_DUMPABLE, 0)`.
   - The second service keeps the check of
     [CLT-accounts-network-and-sysusers §19](CLT-accounts-network-and-sysusers.md) that it is
     marked.
3. **On Linux and macOS, the core limit is zero.**
   - The Client must set the soft `RLIMIT_CORE` to zero.
   - The Client must leave the hard limit as it found it. An unprivileged process cannot raise a
     hard limit again, and clause 5 restores the soft one.
4. **A failed mark is logged, not fatal.**
   - When a call fails, the Client must log a warning that names the call once the log is open.
   - The Client then runs on.
5. **Programs the Client starts keep their own settings.**
   - The Client must not carry the marks into a Managed Process.
   - The Client must restore the soft core limit it found in each Managed Process before that
     process executes its program.
   - `execve` resets the dumpable mark by itself.

**Out of scope:**

- locking secret pages against swap, which
  [SEC-secrets-wiped-client-copies-locked](SEC-secrets-wiped-client-copies-locked.md) decides;
- Windows Error Reporting's local dumps, which an administrator turns on;
- `PT_DENY_ATTACH` on macOS, and debugging by root, which the marks do not stop;
- the Server and the operator tool.

## Latitude

None.

## Alternatives considered

- **Marking the main process only.** The CLI handles a bootstrap password and a pending key too.
  The same two calls at one place cover every subcommand.
- **`LimitCORE=0` in the systemd unit, and the plist's limit on launchd.** It keeps the dump out
  under the service manager alone, not for a process started by hand. It does nothing against
  `ptrace`.
- **`MADV_DONTDUMP` on the pages that hold secrets.** It keeps the rest of a dump useful. The
  secrets live in buffers of several libraries, which this project does not allocate. It does
  nothing against `ptrace`.
- **Relying on `kernel.yama.ptrace_scope`.** It is a host setting the Client does not own, and
  its default is 0 on some distributions.
- **A process account per Managed Process.** It separates them from the Client by account. The
  human rejected an account per agent as the standard for now.
- **Doing nothing.** A crash dump or a compromised Managed Process can carry the Client's private
  key off the host.

## Sources / Prior art

- `prctl(2)`, `PR_SET_DUMPABLE`, and `proc(5)`, the ownership of `/proc/<pid>` for a process that
  is not dumpable: <https://man7.org/linux/man-pages/man2/prctl.2.html>,
  <https://man7.org/linux/man-pages/man5/proc.5.html>.
- `ptrace(2)`, the access mode check and Yama:
  <https://man7.org/linux/man-pages/man2/ptrace.2.html>.
- `getrlimit(2)`, `RLIMIT_CORE`: <https://man7.org/linux/man-pages/man2/getrlimit.2.html>.
- OpenSSH's `sshd` and `ssh-agent` mark themselves not dumpable for the same reason
  (`platform_disable_tracing`).
- Microsoft, collecting user-mode dumps with WER `LocalDumps`:
  <https://learn.microsoft.com/en-us/windows/win32/wer/collecting-user-mode-dumps>.
- [CLT-accounts-network-and-sysusers §19](CLT-accounts-network-and-sysusers.md), the same mark on
  the second service.

## Consequences

- Positive: a crash leaves no dump of the Client's memory, and a Managed Process of the same
  account cannot read it.
- Negative / trade-offs: a crash of the Client yields no core file to debug. The panic hook's log
  line is what remains
  ([CLT-panic-ends-the-client](CLT-panic-ends-the-client.md)). An administrator who debugs the
  Client attaches as root. Under `/proc/<pid>`, the files of the Client belong to root, so a
  monitoring agent of the same account reads less about the Client.
- Follow-ups: none.

## Enforcement

These tests carry `Verifies: SEC-client-out-of-core-dumps`:

- `crates/fleet-agent/tests/process_marks.rs`:
  - `the_client_process_is_not_dumpable_and_has_no_core_limit` (clauses 1 to 3), on Linux. The
    test starts the program's `run` path against an endpoint that answers nothing. It reads whom
    `/proc/<pid>/status` belongs to, root for a process that is not dumpable. It reads the core
    limits in `/proc/<pid>/limits`.
  - `the_client_has_no_core_limit` (clauses 1, 3), on macOS. macOS offers no way to read the
    limits of another process. A child of the test sets the marks as `main` does and reads its own
    core limit.
- The process start of
  [`crates/fleet-agent/src/supervisor/process.rs`](../../crates/fleet-agent/src/supervisor/process.rs):
  `a_managed_process_starts_with_the_soft_core_limit_the_client_found` (clause 5), on Linux and
  macOS.
- The process start of the second service in
  [`crates/fleet-agent/src/supervisor/channel.rs`](../../crates/fleet-agent/src/supervisor/channel.rs):
  `a_program_starts_with_the_soft_core_limit_the_service_found` (clause 5), on Linux and macOS.

**Not mechanically decidable:** clause 4's warning on a platform where the calls do not fail in a
test. Review checks the error path.
