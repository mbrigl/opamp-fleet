# SEC-client-secrets-kept-close: Secrets are wiped when dropped, and the Client keeps its own out of swap and core dumps

- **Status:** 🟢 accepted
- **Date:** 2026-12-10
- **Deciders:** Markus Brigl
- **Applies to:** the `zeroize` crate in `Cargo.toml` and in the manifests of `crates/fleet-core/`, `crates/hivevm-nofollow/`, `crates/hivevm-tls/`, `crates/hivevm-pki/`, `crates/hivevm-transport/`, `crates/hivevm-opamp-connect/`, `crates/fleet-agent/`, `crates/fleet-server/`, `crates/fleet-server-ha/` and `crates/fleet-tools/`, every value of those crates that holds a private key, a password, the S3 secret access key, a `bootstrap.p12` being read or the Supervisor Endpoint token (among them the key of `hivevm_tls::Identity` in `crates/hivevm-tls/src/lib.rs`, the key of `hivevm_pki::ml_dsa::MlDsaKey` in `crates/hivevm-pki/src/ml_dsa.rs`, `BootstrapIdentity` in `crates/fleet-protocol/src/identity.rs`, `pem_block` in `crates/hivevm-pki/src/pkcs12.rs`, `open` in `crates/fleet-protocol/src/identity/pkcs12.rs`, `crates/fleet-agent/src/connection/tls.rs`, `crates/fleet-agent/src/connection/csr.rs`, `read_password_file` in `crates/hivevm-nofollow/src/password.rs`, the questionnaire in `crates/fleet-agent/src/config/init.rs`, the token in `crates/fleet-agent/src/supervisor/`, `crates/fleet-protocol/src/pkcs12/file.rs`, `crates/fleet-server/src/trust/ca.rs`, `Password` in `crates/fleet-server/src/trust/bootstrap.rs`, the Basic password in `crates/fleet-server/src/operator_plane/credentials.rs`, the Server's own TLS key, `read_secret_file` in `crates/fleet-server/src/trust/sections.rs`, the contents of `[database.postgres] password_file` in `crates/fleet-server-ha/src/stores/postgres/mod.rs` and of `[blobs.s3] secret_access_key_file` in `crates/fleet-server-ha/src/stores/s3.rs`, the PIN of `[pkcs11] pin_file` in `crates/fleet-server/src/trust/pkcs11.rs`, `[packages] archive_key` in `crates/fleet-agent/src/config/mod.rs` and `crates/fleet-agent/src/config/file.rs`, the text of `supervisor.toml` where `crates/fleet-agent/src/reconfigure.rs` and `crates/fleet-agent/src/config/init.rs` rewrite it, the Gateway's listener key, and the password and key handling of `crates/fleet-tools/src/pki.rs` and `crates/fleet-tools/src/package.rs` with `package pack --archive-key`), the locked buffer of the Client's long-lived secrets in `crates/fleet-agent/src/platform/locked.rs` with the core modules' leave to name it in `crates/fleet-protocol/tests/dependency_direction.rs`, the start of every process of the `opamp-fleet-agent` program in `crates/fleet-agent/src/main.rs`, the marks and the restored core limit in `crates/fleet-agent/src/platform/process_marks.rs`, the starts of a Managed Process in `crates/fleet-agent/src/supervisor/process.rs` and `crates/fleet-agent/src/supervisor/channel.rs`, and every document that tells an operator how to debug or collect a crash of the Client

## Context

The [specification](../SPECIFICATION.md) puts security before convenience and holds that no
vulnerability can be ruled out (Strategy *Security before convenience*). Both ends hold secrets in
memory:

- the Client's private key as PEM, read from `client_key_file` or from the pending and issued key
  files under `state_dir`, and the key `csr.rs` reads to sign a renewal or a bootstrap proof;
- the bootstrap identity a `bootstrap.p12` opens to, held in `ClientConfig` until the Client is
  enrolled
  ([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md)),
  the file's bytes while the Client reads it, and its password from the questionnaire or a
  password file;
- the archive key of `[packages] archive_key`, and offered headers;
- the Server's client-CA and bootstrap-CA keys as PEM while it loads them, the DER of every key it
  seals into a PKCS#12 file, the bootstrap password of an issuing request, and the password of an
  Operator plane Basic login before it is verified;
- the PostgreSQL password and the S3 secret access key that `read_secret_file` reads from
  `[database.postgres] password_file` and `[blobs.s3] secret_access_key_file`
  ([SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md)), and the PIN it reads
  from `[pkcs11] pin_file`
  ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md));
- the Supervisor Endpoint token ([CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md));
- the passwords and keys `opamp-fleetctl` reads and writes.

Four ways read a secret this project's code holds:

- **Freed memory.** Freed memory keeps its bytes until it is reused. A heap read past a buffer, or
  a later allocation handed out uninitialised, can reveal them.
- **Swap.** A page the kernel swapped out lies on disk until the swap is overwritten. A wipe does
  not reach it.
- **A core dump.** A crash, or a signal such as `SIGQUIT`, writes the process's memory to a file.
  systemd-coredump, apport and abrt keep such files under `/var`, readable by administrators and
  often shipped off the host for analysis.
- **A process of the same account.** On Linux, a process of the same uid may attach with
  `ptrace` and read the memory, unless `kernel.yama.ptrace_scope` forbids it. Its default differs
  by distribution. The standard install runs the Client and its Managed Processes under one
  account ([CLT-service-accounts-sysusers-network](CLT-service-accounts-sysusers-network.md)). A
  compromised Managed Process could thus read the Client's private key.

Overwriting a buffer by hand does not hold against freed memory: the compiler may remove a write
to memory that is freed right after. `zeroize` is the established crate for this. It writes
through volatile operations behind a compiler fence. The tree already builds it at 1.9.1 through
`dialoguer`'s `password` feature, `der`, `pkcs8`, `pkcs12`, `rustls` and `rustls-pki-types`, so
naming it costs no new crate and no new licence.

What the crates around the secrets do, read in the locked sources:

- `rustls` 0.23.46 wipes its own traffic keys (`AeadKey`, `Tag`, the HPKE key) on drop. Its `ring`
  provider wraps the `PrivateKeyDer` it is handed in `Zeroizing` while it loads it. What it keeps
  after loading is a `ring` key.
- `rustls-pki-types` 1.15.1 implements `Zeroize` for `PrivateKeyDer` and its three forms, but not
  `Drop`: a key is wiped only when the code that holds it calls `zeroize` or wraps it.
- `ring` 0.17.14 wipes no key it holds; its sources say so.
- `rcgen` 0.14.10 implements `Zeroize` for `KeyPair` only behind its `zeroize` feature, which is
  off here, and never on drop. The `ring` key inside it stays unwiped either way.
- `p12-keystore` 0.4.1 wipes nothing. `pkcs12` 0.2.0-pre.0 wipes its derived keys and its copy of
  the password.
- `dialoguer` 0.12.0 holds the typed password in `Zeroizing` and returns a plain `String` clone.
- `tokio-postgres` 0.7.18 copies the password `Config::password` is handed into a `Vec<u8>` of its
  own. `object_store` 0.14.2 keeps the key `AmazonS3Builder::with_secret_access_key` is handed as
  a `String`. Neither names `zeroize`.

`hivevm_tls::Identity` carries the key as PEM into every connection
([DEV-shared-communication-libraries §3](DEV-shared-communication-libraries.md)). There the
key is a `Zeroizing` buffer, wiped on drop but not locked.

The human chose to lock the buffers of the Client's long-lived secrets, and to warn when the lock
fails. Two facts shape where the lock lives:

- The Client's own code holds its private key for one call. It hands the key to
  `hivevm_tls::Identity`, which keeps the long-lived copy. `hivevm-tls` is out of scope, so no
  buffer of the Client's own holds that key long enough to lock.
- The locked buffer has no place in `fleet-core`.
  [DEV-crates-cut-by-concern §3](DEV-crates-cut-by-concern.md) puts in `fleet-core` only
  what two of the Server, the Client and the operator tool share, and the Server and the tool lock
  nothing (clause 7).

The second service already keeps itself out of dumps and out of reach
([CLT-service-accounts-sysusers-network §19](CLT-service-accounts-sysusers-network.md)). It marks
itself
not dumpable with `prctl(PR_SET_DUMPABLE, 0)` before anything else. `execve` resets the mark, so
the programs it starts are dumpable as usual.

Linux ties the last two ways to one flag: a process that is not dumpable writes no core dump, and
no process of its account without `CAP_SYS_PTRACE` attaches to it or reads its memory under
`/proc`. A core limit of zero stops the dump on every Unix the Client supports. macOS already
refuses `task_for_pid` to unprivileged processes, so a core limit of zero closes the dump there.
Windows writes no dump of a service unless an administrator turns on Windows Error Reporting's
local dumps.

## Decision

We will wipe every secret the application crates hold on drop, lock the Client's long-lived
secrets against swap, and keep every Client process out of core dumps and `ptrace`.

A secret here is any of these:

- a private key in any encoding;
- a password;
- the S3 secret access key;
- the bytes of a `bootstrap.p12` while the Client reads it;
- the Supervisor Endpoint token.

1. **One dependency, default features.**
   - `[workspace.dependencies]` must pin `zeroize` once
     ([DEV-crates-cut-by-concern §2](DEV-crates-cut-by-concern.md)), with its default
     `alloc` feature and no derive.
   - `fleet-core`, `fleet-agent`, `fleet-server`, `fleet-server-ha` and `fleet-tools` must name it
     where they hold a secret. `fleet-server-ha` holds the database's password and the object
     store's secret key.
   - The library crates `hivevm-tls`, `hivevm-pki`, `hivevm-transport`, `hivevm-opamp-connect` and
     `hivevm-nofollow` must name it too, for the keys, tokens and proxy credentials they hold and
     the files they read.
   - It pulls no TLS or crypto backend, so the rule of
     [SEC-tls13-transports-bounded §5](SEC-tls13-transports-bounded.md) on the TLS
     and crypto backend holds.
2. **`Zeroizing` is the whole mechanism of the wipe.**
   - A secret must be a `Zeroizing<Vec<u8>>` or a `Zeroizing<String>`, or a struct field of that
     type.
   - No type of this project's own may wrap it, except the locked buffer of clause 5.
   - A function that hands a secret on must return it in that type.
   - A borrow (`&[u8]`, `&str`) passes it to a function that only reads it.
   - The buffer must hold the secret from the moment it is read or made until it is dropped.
3. **A copy is made only where a library takes ownership.**
   - Where a crate demands an owned `String` or `Vec<u8>` of a secret, the code must make the copy
     at that call and nowhere earlier.
   - While this project's code holds a crate's own type that implements `Zeroize`, such as
     `PrivateKeyDer`, it must wrap that value in `Zeroizing`.
   - The credentials this project's transport crates hold for a connection,
     `hivevm_opamp_connect::client::Connection::authorization` and
     `hivevm_transport::proxy::Proxy`'s `Proxy-Authorization`, are such copies: wiped when
     dropped, and not locked.
4. **What a library keeps is not wiped.** The following lie outside the reach of this project's
   code, and this decision makes no claim about them:
   - the keys `ring` holds inside `rcgen::KeyPair` and inside a rustls configuration;
   - the copies `reqwest`, `http`'s `HeaderValue` and `p12-keystore` make;
   - the PostgreSQL password `tokio_postgres::Config::password` copies;
   - the S3 secret access key `AmazonS3Builder::with_secret_access_key` keeps;
   - the token the Managed Process receives.
5. **The Client locks the pages of the secrets it keeps.**
   - The Client process must hold a secret it keeps beyond one call in one locked buffer type. The
     type holds the `Zeroizing` buffer of clause 2.
   - Such secrets are:
     - the key of the bootstrap identity;
     - `[packages] archive_key`;
     - the Supervisor Endpoint token;
     - the proxy's Basic password of `[proxy] password_file`
       ([CLT-proxy-tunnel-in-fleet-transport §7](CLT-proxy-tunnel-in-fleet-transport.md));
     - the enrolment token of `[enrolment] token_file`
       ([SEC-enrolment-bootstrap-or-token §31](SEC-enrolment-bootstrap-or-token.md)).
   - The Client's private key is not among them. Its code holds the key for one call and hands it
     to `hivevm_tls::Identity`, whose copy is out of scope.
   - The type lives in `fleet-agent`. The Client's core modules may name it as they name
     `zeroize`.
   - The type must lock the buffer's pages when the secret moves in. At drop it must wipe the bytes
     first and unlock the pages after.
   - Buffers that share a page must keep it locked until the last of them drops.
   - The type must lock with `mlock` on Linux and macOS, and with `VirtualLock` on Windows.
6. **A failed lock is a warning.**
   - When a lock fails, the Client must keep the secret unlocked and run on.
   - The Client must log one warning per process. The warning names the secret's kind and, on
     Linux and macOS, the `RLIMIT_MEMLOCK` limit.
7. **The Server and the operator tool lock nothing.** Their secrets follow clauses 1 to 4.
8. **The marks come first.**
   - `main` must set the marks of clauses 9 and 10 right after the panic hook and before it parses
     the command line.
   - The marks hold for every subcommand: the service, the second service and the CLI alike.
9. **On Linux, every process of the Client is not dumpable.**
   - The Client must call `prctl(PR_SET_DUMPABLE, 0)`.
   - The second service keeps the check of
     [CLT-service-accounts-sysusers-network §19](CLT-service-accounts-sysusers-network.md) that it
     is
     marked.
10. **On Linux and macOS, the core limit is zero.**
    - The Client must set the soft `RLIMIT_CORE` to zero.
    - The Client must leave the hard limit as it found it. An unprivileged process cannot raise a
      hard limit again, and clause 12 restores the soft one.
11. **A failed mark is logged, not fatal.**
    - When a call of clause 9 or 10 fails, the Client must log a warning that names the call once
      the log is open.
    - The Client then runs on.
12. **Programs the Client starts keep their own settings.**
    - The Client must not carry the marks into a Managed Process.
    - The Client must restore the soft core limit it found in each Managed Process before that
      process executes its program.
    - `execve` resets the dumpable mark by itself.

**Out of scope:**

- `hivevm-tls`. [DEV-shared-communication-libraries §3](DEV-shared-communication-libraries.md)
  wipes the key `hivevm_tls::Identity` carries. Locking it changes the publishable crate's interface
  again and is its own decision.
- Locking the whole process (`mlockall`), and the copies a library keeps (clause 4).
- The ciphertext the Server keeps of a bootstrap certificate, which lies at rest in the Server's
  store anyway: under `data_dir` with the filesystem store, in the database with PostgreSQL.
- Windows Error Reporting's local dumps, which an administrator turns on.
- `PT_DENY_ATTACH` on macOS, and debugging by root, which the marks do not stop.
- The marks of clauses 8 to 12 on the Server and the operator tool.

## Latitude

None.

## Alternatives considered

- **Leave memory as it is.** No dependency, but a secret outlives its use for as long as the
  allocator leaves the page alone. Rejected under *Security before convenience*.
- **Overwrite buffers by hand.** No dependency, but the compiler may remove a plain write to
  memory about to be freed. The volatile writes and the fence that prevent it are what `zeroize`
  already is. Rejected.
- **A `Secret` type of this project's own, or the `secrecy` crate.** It would also redact `Debug`
  and gate access behind `expose_secret`. It costs a second crate and a wrapper every call site
  unwraps, where `Zeroizing` dereferences to the buffer and the `Debug` redactions exist already
  (`Identity`, `BootstrapIdentity`, `Password`). Not chosen.
- **Turn on `rcgen`'s `zeroize` feature.** Its `Zeroize` wipes only the serialised DER and runs
  only when called; the `ring` key stays. Not chosen.
- **Include `hivevm-tls`.** It covers the copy that lives longest, but changes a clause of an
  accepted ADR in the publishable crate's interface, which supersedes that ADR. Left to its own
  decision.
- **Locking the private key in a buffer of the Client's own beside the `hivevm-tls` copy.** A
  second long-lived copy only to lock it. The unlocked `hivevm-tls` copy stays all the same.
- **Locking the whole process with `mlockall`.** It covers the copies of libraries too. It needs
  a memory-lock limit as large as the process, Supervisor buffers included, and costs that RAM.
  The human chose the buffers.
- **Locking on Linux only.** macOS and Windows have the same calls. One type covers all three.
- **Refusing to start when a lock fails.** A host with a small `RLIMIT_MEMLOCK` would lose its
  Client over a defence in depth.
- **The locked buffer in a crate the operator tool builds, such as `fleet-core`.** The operator
  tool would build a type it must not use.
- **Core types holding plain `Zeroizing` buffers, locked only at the edge.** The secret would lie
  unlocked for as long as it sits in a core type.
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
- **Doing nothing against dumps and `ptrace`.** A crash dump or a compromised Managed Process can
  carry the Client's private key off the host.

## Sources / Prior art

- The locked sources under the Cargo registry, read 2026-10-20: `zeroize` 1.9.1; `rustls` 0.23.46
  `crypto/cipher.rs`, `crypto/hmac.rs`, `crypto/hpke.rs`, `crypto/ring/mod.rs`;
  `rustls-pki-types` 1.15.1 `lib.rs`; `ring` 0.17.14 `agreement.rs` and `ec/suite_b/ecdh.rs`;
  `rcgen` 0.14.10 `lib.rs`; `p12-keystore` 0.4.1; `pkcs12` 0.2.0-pre.0 `kdf.rs`; `pkcs8` 0.11.0
  `traits.rs`; `dialoguer` 0.12.0 `prompts/password.rs`. Read 2026-10-23: `tokio-postgres` 0.7.18
  `src/config.rs`; `object_store` 0.14.2 `src/aws/builder.rs` and `src/aws/credential.rs`.
- [`zeroize` 1.9.1](https://docs.rs/zeroize/1.9.1/zeroize/), its crate documentation read in the
  locked source: volatile writes and a compiler fence, and that a buffer reallocated or a value
  moved on the stack leaves copies it cannot reach.
- RustCrypto, `rustls` and `pkcs8` use `zeroize` for their own secrets, as the sources above show.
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
- [CLT-service-accounts-sysusers-network §19](CLT-service-accounts-sysusers-network.md), the same
  mark on
  the second service.

## Consequences

- Positive: a key, password or token this project's code dropped does not stay readable in freed
  memory. The dependency is one the tree already builds.
- Positive: a crash leaves no dump of the Client's memory, and a Managed Process of the same
  account cannot read it.
- Negative / trade-offs: the protection of the wipe is partial.
  - `ring`, `reqwest` and `p12-keystore` keep copies that live as long as a connection or a parse.
  - `tokio-postgres` and `object_store` keep theirs as long as the Server's record and blob stores.
  - `hivevm-tls`'s `Identity` keeps the Client's key wiped on drop but unlocked.
  - A `Vec` that grows reallocates and leaves the old buffer behind, so a secret buffer is read at
    its final size.
- Negative / trade-offs: the signatures that carry a secret inside the application crates take and
  return `Zeroizing` types.
- Negative / trade-offs: a locked page counts against `RLIMIT_MEMLOCK`, often 64 KiB for a
  service account (V). The Client's locked secrets fit in a few pages. The key `ring` holds inside
  a rustls configuration stays unlocked (clause 4), so swap can still hold the Client's key.
- Negative / trade-offs: the count of buffers per page takes a lock shared by the process.
- Negative / trade-offs: a crash of the Client yields no core file to debug. The panic hook's log
  line is what remains ([CLT-panic-logged-ended-reported](CLT-panic-logged-ended-reported.md)). An
  administrator who debugs the Client attaches as root. Under `/proc/<pid>`, the files of the
  Client belong to root, so a monitoring agent of the same account reads less about the Client.
- Follow-ups: locking the key of `hivevm_tls::Identity`.

## Enforcement

Tests carrying `Verifies: SEC-client-secrets-kept-close` pin the types of the secrets
the Applies-to line names at compile time. Each binds a secret to a `Zeroizing` type, so a change
back to a plain buffer stops compiling (clauses 2 and 3):

- `crates/fleet-agent/src/connection/tls.rs` `the_clients_secrets_are_held_in_zeroizing_buffers`:
  the key of `BootstrapIdentity`, the key `key_file` reads and the password `read_password_file`
  reads;
- `crates/fleet-protocol/src/pkcs12/file.rs`
  `the_key_a_file_opens_to_is_held_in_a_zeroizing_buffer`;
- `crates/hivevm-pki/src/pkcs12.rs` `a_pem_block_frames_its_der_in_lines_of_64`: the PEM block
  `pem_block` frames a key in;
- `crates/fleet-server/src/trust/bootstrap.rs` `a_bootstrap_password_is_held_in_a_zeroizing_buffer`;
- `crates/fleet-server/src/config.rs` `a_secret_file_is_read_into_a_zeroizing_buffer`;
- `crates/fleet-tools/src/pki.rs` `the_tools_hold_passwords_and_keys_in_zeroizing_buffers`.

Tests with the same marker also hold that a secret buffer is read at its final size, so no
outgrown copy is left unwiped (clause 2):

- `crates/fleet-agent/src/supervisor/channel.rs` `a_frame_never_outgrows_its_buffer`: a frame that
  carries a start's token is written into a buffer of its final size;
- `crates/fleet-agent/src/config/init.rs`
  `a_bootstrap_p12_or_a_password_file_over_its_bound_is_refused`: a bootstrap PKCS#12 file or a
  password file over its bound is refused before it is read;
- `crates/fleet-agent/src/config/file.rs`
  `a_privileged_load_refuses_a_configuration_over_the_bound`: a `supervisor.toml` over its bound is
  refused before it is read into a buffer that would grow.

A test with the same marker holds the `Debug` redaction this record relies on in place of a
`Secret` type (see *Alternatives considered*):

- `crates/fleet-agent/src/config/mod.rs` `the_archive_key_is_redacted_in_debug`: the configuration's
  `Debug` never shows `[packages] archive_key`, and still shows whether a key is set.

That `zeroize` overwrites the bytes on drop is the crate's own tested behaviour. A test must not
read freed memory, since that is undefined behaviour.

Tests with the same marker hold the lock (clauses 5, 6):

- `crates/fleet-agent/src/platform/locked.rs`:
  - `a_locked_buffer_is_locked_while_held_and_unlocked_after_the_wipe`;
  - `a_failed_lock_keeps_the_secret_and_reports_it`;
  - `a_shared_page_is_unlocked_with_its_last_buffer`;
- `crates/fleet-agent/tests/locked_pages.rs` `a_dropped_buffer_leaves_its_page_unlocked`, in a test
  binary of its own, so no other test's buffer shares the page;
- `crates/fleet-agent/src/connection/tls.rs` `the_clients_long_lived_secrets_are_held_locked`, which
  pins the types of the bootstrap identity's key, `[packages] archive_key` and the token at compile
  time.

These tests carry `Verifies: SEC-client-secrets-kept-close`:

- `crates/fleet-agent/tests/process_marks.rs`:
  - `the_client_process_is_not_dumpable_and_has_no_core_limit` (clauses 8 to 10), on Linux. The
    test starts the program's `run` path against an endpoint that answers nothing. It reads whom
    `/proc/<pid>/status` belongs to, root for a process that is not dumpable. It reads the core
    limits in `/proc/<pid>/limits`.
  - `the_client_has_no_core_limit` (clauses 8, 10), on macOS. macOS offers no way to read the
    limits of another process. A child of the test sets the marks as `main` does and reads its own
    core limit.
- The process start of
  [`crates/fleet-agent/src/supervisor/process.rs`](../../crates/fleet-agent/src/supervisor/process.rs):
  `a_managed_process_starts_with_the_soft_core_limit_the_client_found` (clause 12), on Linux and
  macOS.
- The process start of the second service in
  [`crates/fleet-agent/src/supervisor/channel.rs`](../../crates/fleet-agent/src/supervisor/channel.rs):
  `a_program_starts_with_the_soft_core_limit_the_service_found` (clause 12), on Linux and macOS.

**Not mechanically decidable:** whether a new secret is held in `Zeroizing` (clause 2), and whether
a copy is made earlier than clause 3 allows. No check can tell a secret from other bytes; review
decides it. Clauses 1, 4 and 7 are held by review of the manifests, of the claims made about
libraries, and of the Server's and the tool's code. Clause 11's warning on a platform where the
calls do not fail in a test is checked by review of the error path.
