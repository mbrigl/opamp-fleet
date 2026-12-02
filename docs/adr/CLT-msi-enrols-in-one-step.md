# CLT-msi-enrols-in-one-step: The `.msi` and `install.ps1` take the fleet files, and the service enrols with a bootstrap identity the install left it

- **Status:** 🟡 proposed
- **Date:** 2026-12-02
- **Deciders:** Markus Brigl
- **Applies to:** the properties and the `service install` command lines of `packaging/windows/supervisor.wxs`, the parameters of `packaging/install/install.ps1`, `service install --no-wait` and the bootstrap identity it leaves in the state directory, the enrolment of the running service in `crates/fleet-agent/src/service/enrol.rs`, `crates/fleet-agent/src/storage.rs` and `crates/fleet-agent/src/tls.rs`, their tests in `crates/fleet-agent/tests/msi_exe_command.rs` and `crates/fleet-tools/tests/install_script_windows.rs`, the Windows job of `.github/workflows/checks.yml`, the `--custom` the winget manifest documents, and every document that tells an operator how to roll the Client out on Windows
- **Supersedes:** [CLT-install-script-holds-its-msi](CLT-install-script-holds-its-msi.md), [CLT-install-script-and-winget](CLT-install-script-and-winget.md), [CLT-accounts-network-and-sysusers](CLT-accounts-network-and-sysusers.md), [SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md)

## Context

On Linux, `install.sh --endpoint <URL> --fleet-files <dir> --bootstrap-password-file <file>`
installs the package and enrols the host in one step
([CLT-install-script-and-winget §5](CLT-install-script-and-winget.md)). Windows has no such step.
The `.msi` takes `INSTALLFOLDER`, `ENDPOINT` and `SELFUPDATE` alone
([CLT-accounts-network-and-sysusers §10](CLT-accounts-network-and-sysusers.md)), and `install.ps1`
passes only `ENDPOINT` and `SELFUPDATE`
([CLT-install-script-holds-its-msi §4](CLT-install-script-holds-its-msi.md)). An operator who
rolls out by Intune, Group Policy or `msiexec /qn` enrols each host afterwards, by hand. G-11 asks
that the Client installs as a native service on every platform; G-17 asks that each Agent is
identified.

A rollout tool reports an install done when `msiexec` returns. An enrolment waits for an operator's
approval
([SEC-bootstrap-certificates-and-enrolment §18](SEC-bootstrap-certificates-and-enrolment.md)).
An `.msi` that enrols inside `msiexec` therefore holds every rollout until someone approves. The
human decided on 2026-12-02 that the `.msi` does not wait: it registers and starts the service,
and the service enrols.

Until now the running service never enrols. The bootstrap identity lives only in the memory of
`service install`, and a `bootstrap.p12` named in `supervisor.toml` is out of scope
([SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md)). The human
chose on 2026-12-02 that the install leaves the opened identity in the state directory. That
directory already holds the Client's own key and a pending request's key
([CLT-accounts-network-and-sysusers §15](CLT-accounts-network-and-sysusers.md)).

Two values of the command line need care. Windows Installer formats `[FLEETFILES]` into the custom
action's command line as it stands. A directory that ends in a backslash, quoted, ends in `\"`, and
the C runtime reads that as an escaped quote. The bootstrap password never stands on a command
line, in a property, or in a log: a verbose `msiexec` log records every property and every command
line.

This record decides only what changes. It supersedes four records, and the normalization of
2026-12-02 restates each of them without the clauses this record replaces.

## Decision

We will let the Windows installers take the fleet files, and let the service enrol with the
bootstrap identity the install left it.

1. **The `.msi` takes two more public properties.** They are `Secure`, as the others of
   [CLT-accounts-network-and-sysusers §10](CLT-accounts-network-and-sysusers.md) are, and no dialog
   asks for them.

    | property | effect |
    |---|---|
    | `FLEETFILES` | `service install --fleet-files "[FLEETFILES]."`; empty means none |
    | `BOOTSTRAPPASSWORDFILE` | `service install --bootstrap-password-file "[BOOTSTRAPPASSWORDFILE]"`; empty means none |

   - The `.` after `[FLEETFILES]` keeps a backslash from standing before the closing quote.
     `C:\dir\.` names the same directory as `C:\dir\`.
   - With `FLEETFILES` set, the command line also carries `--no-wait` (clause 3).
   - `FLEETFILES` without `ENDPOINT` fails the install before any file is installed, with a message
     that names both properties.
   - `BOOTSTRAPPASSWORDFILE` without `FLEETFILES` fails the install the same way.
   - Without `FLEETFILES`, the `.msi` runs the command line it runs today.
   - The `.msi` asks for no client identity in a dialog. `EndpointDlg` keeps its text.
2. **The bootstrap password stands on no command line and in no property.** It always comes as a
   file, and `BOOTSTRAPPASSWORDFILE` and `-BootstrapPasswordFile` name only that file. A bootstrap
   identity is never built into the binary; it lies in the directory `FLEETFILES` names.
3. **`service install --no-wait` leaves the enrolment to the service.**
   - Where
     [SEC-bootstrap-certificates-and-enrolment §18](SEC-bootstrap-certificates-and-enrolment.md)
     would enrol, the install opens the bootstrap identity as it does now, the password file
     included.
   - It writes the opened certificate and key into the state directory, through the adapter of
     [CLT-accounts-network-and-sysusers §15](CLT-accounts-network-and-sysusers.md), with the access
     of the Client's own key. It never writes the password.
   - It prints that the service enrols, and returns without waiting.
   - Where the install would not enrol, `--no-wait` changes nothing.
   - Without `--no-wait`, the install waits as before.
4. **A service that is not enrolled enrols with the identity the install left.**
   - At start it reads that identity once into memory, bounded as
     [SEC-bootstrap-certificates-and-enrolment §15](SEC-bootstrap-certificates-and-enrolment.md)
     bounds a `bootstrap.p12`.
   - It requests and waits as the install's enrolment does, and logs the key fingerprint.
   - It starts no Supervisor until the issued certificate is stored.
   - Once the certificate is stored, it deletes the identity it was left. The files under
     `FLEETFILES` stay where they are.
   - A service that is enrolled ignores and deletes a left identity.
5. **`install.ps1` takes `-FleetFiles <dir>` and `-BootstrapPasswordFile <file>`.**
   - It passes them as `FLEETFILES` and `BOOTSTRAPPASSWORDFILE`, and no other new property.
   - Each needs `-Endpoint`; without it the script refuses them before it downloads.
   - It refuses a value with a quote, a control character or a line break, as it refuses such an
     `-Endpoint`.
   - Each value names an absolute path that exists: a directory for `-FleetFiles`, a file for
     `-BootstrapPasswordFile`. Otherwise the script refuses it before it downloads.
6. **winget passes the same properties.** The documentation shows `--custom` with all three:

   ```console
   winget install OpAMPFleet.Agent --custom "ENDPOINT=<URL> FLEETFILES=<dir> BOOTSTRAPPASSWORDFILE=<file>"
   ```

   The manifest still sets no property.

This record replaces these clauses:

- [CLT-install-script-holds-its-msi §4](CLT-install-script-holds-its-msi.md), its second and last
  bullets, and its *Out of scope* on the bootstrap files: clause 5;
- [CLT-install-script-and-winget §9](CLT-install-script-and-winget.md): clause 6;
- [CLT-accounts-network-and-sysusers §4](CLT-accounts-network-and-sysusers.md), the `.msi` row of
  its table, and [CLT-accounts-network-and-sysusers §10](CLT-accounts-network-and-sysusers.md), its
  table and its bullet on the client identity: clause 1;
- [SEC-bootstrap-certificates-and-enrolment §19](SEC-bootstrap-certificates-and-enrolment.md) for
  the `.msi`, and its *Out of scope* on a service that enrols when it starts: clauses 3 and 4.

The other clauses of the four records stand as written.

**Out of scope:**

- `--no-wait` in `install.sh` and in the post-install of the Linux packages, which keep waiting;
- a dialog for the fleet files or the password file;
- removing the files under `FLEETFILES` after the enrolment, which stays the operator's;
- Windows on `arm64`, for which no `.msi` is built.

## Latitude

None.

## Alternatives considered

- **The `.msi` waits for the approval inside `msiexec`.** No new state is needed. Every rollout
  waits until an operator approves, and Intune or Group Policy may time the install out. The human
  rejected it on 2026-12-02.
- **The service reads `bootstrap.p12` and the password file from `FLEETFILES` at each start.** The
  password file would have to stay readable for the service. The configuration would name a
  directory outside the state the Client owns.
- **`service install` starts a detached process that enrols.** A process outliving a deferred
  custom action is not tracked by Windows Installer or the service manager. Its failure goes
  unseen.
- **`--no-wait` on every platform.** Same behaviour everywhere, but it changes the Linux install
  that works today. The human kept Linux as it is.
- **Pass the password as a property.** It would stand in the verbose log and in the registry of
  the installed product.
- **Four successors, each a full restatement.** Two of the four records hold 1844 and 839 lines.
  The normalization restates them anyway, so the human chose one record of the change.

## Sources / Prior art

- Windows Installer: formatted text and the `Secure` property list; `msiexec` logging with `/l*v`.
- Microsoft C runtime: parsing of command-line arguments, backslashes before a quote.
- `packaging/install/install.sh`, its `--fleet-files` and `--bootstrap-password-file`.
- Ticket `docs/plan/revision-2026-11-30/21-zero-touch-install-on-windows.md` and the human's answers
  of 2026-12-02.

## Consequences

- Positive: an Intune, Group Policy or `/qn` rollout enrols each host in one step and reports
  success at once (G-11, G-17).
- Positive: the password reaches no log, no property and no command line.
- Negative: an opened bootstrap key lies in the state directory until the approval. It has the
  access of the Client's own key, which lies beside it.
- Negative: a host whose request is rejected keeps the left identity until it is uninstalled or
  enrolled again.
- Follow-ups: the normalization of 2026-12-02 restates the four superseded records without the
  replaced clauses.

## Enforcement

These tests will carry `Verifies: CLT-msi-enrols-in-one-step`:

- In [`msi_exe_command.rs`](../../crates/fleet-agent/tests/msi_exe_command.rs), a test that
  splits each `service install` command line of `supervisor.wxs` as the C runtime does. It holds
  `FLEETFILES` values with a trailing backslash and a space, and expects `--fleet-files` whole,
  with `--no-wait` (clause 1).
- In [`install_script_windows.rs`](../../crates/fleet-tools/tests/install_script_windows.rs), a test
  that the rendered script declares `-FleetFiles` and `-BootstrapPasswordFile` (clause 5).
- The Windows job of [`checks.yml`](../../.github/workflows/checks.yml): `install.ps1` hands
  `ENDPOINT`, `FLEETFILES` and `BOOTSTRAPPASSWORDFILE` to `msiexec` and no other new property. It
  refuses a quote, a line break, a relative path, a missing path, and either value without
  `-Endpoint`, before the download (clauses 2 and 5).
- In `crates/fleet-agent`, tests that `service install --no-wait` leaves the opened identity and
  no password in the state directory, and returns. A further test starts a service that is not
  enrolled. It enrols with that identity against a test Server and deletes it once the
  certificate is stored (clauses 3 and 4).

**Not mechanically decidable:** that no `msiexec` log holds the password follows from clause 2,
since only paths are passed. The review checks that no property, command line or log line takes
the file's content.
