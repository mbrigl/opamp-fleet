# CLT-msi-enrols-in-one-step: The `.msi` and `install.ps1` take the fleet files, and the service enrols with a bootstrap identity the install left it

- **Status:** 🟢 accepted
- **Date:** 2026-12-02
- **Deciders:** Markus Brigl
- **Applies to:** the properties and the `service install` command lines of `packaging/windows/supervisor.wxs`, the parameters of `packaging/install/install.ps1`, `service install --no-wait` and the bootstrap identity it leaves in the state directory, the enrolment of the running service in `crates/fleet-agent/src/service/enrol.rs`, `crates/fleet-agent/src/platform/storage.rs` and `crates/fleet-agent/src/connection/tls.rs`, their tests in `crates/fleet-agent/tests/msi_exe_command.rs` and `crates/fleet-tools/tests/install_script_windows.rs`, the Windows job of `.github/workflows/checks.yml`, the `--custom` the winget manifest documents, and every document that tells an operator how to roll the Client out on Windows

## Context

On Linux, `install.sh --endpoint <URL> --fleet-files <dir> --bootstrap-password-file <file>`
installs the package and enrols the host in one step
([CLT-install-script-and-winget §5](CLT-install-script-and-winget.md)). An operator who rolls the
Client out on Windows by Intune, Group Policy or `msiexec /qn` needs the same one step. G-11 asks
that the Client installs as a native service on every platform; G-17 asks that each Agent is
identified.

A rollout tool reports an install done when `msiexec` returns. An enrolment waits for an operator's
approval
([SEC-bootstrap-certificates-and-enrolment §18](SEC-bootstrap-certificates-and-enrolment.md)).
An `.msi` that enrols inside `msiexec` would hold every rollout until someone approves. So the
`.msi` registers and starts the service, and the service enrols.

The bootstrap identity that `service install` opens must reach the running service. The install
leaves it in the state directory, which already holds the Client's own key and a pending request's
key ([CLT-accounts-network-and-sysusers §15](CLT-accounts-network-and-sysusers.md)).

Two values of the command line need care. Windows Installer formats `[FLEETFILES]` into the custom
action's command line as it stands. A directory that ends in a backslash, quoted, ends in `\"`, and
the C runtime reads that as an escaped quote. The bootstrap password never stands on a command
line, in a property, or in a log: a verbose `msiexec` log records every property and every command
line.

This record holds what the Windows installers take and pass on. Four records decide the rest of
the install and the enrolment, and each points here for the clauses this record carries:

- [CLT-install-script-holds-its-msi §4](CLT-install-script-holds-its-msi.md): the properties
  `install.ps1` passes, and that it asks nothing (clause 5);
- [CLT-install-script-and-winget §9](CLT-install-script-and-winget.md): what the winget manifest
  sets, and what the operator passes with `--custom` (clause 6);
- [CLT-accounts-network-and-sysusers §4](CLT-accounts-network-and-sysusers.md): what the `.msi`
  delivers and runs; and
  [CLT-accounts-network-and-sysusers §10](CLT-accounts-network-and-sysusers.md): the `.msi`'s
  properties and that it asks for no client identity (clause 1);
- [SEC-bootstrap-certificates-and-enrolment §19](SEC-bootstrap-certificates-and-enrolment.md):
  how a host installed from the `.msi` enrols, by the service when it starts (clauses 3 and 4).

## Decision

We will let the Windows installers take the fleet files, and let the service enrol with the
bootstrap identity the install left it.

1. **The `.msi` takes five public properties, delivers one program, and runs `service install`.**
   - Each property is public and listed `Secure`
     ([CLT-accounts-network-and-sysusers §10](CLT-accounts-network-and-sysusers.md) says why).

    | property | dialog | effect |
    |---|---|---|
    | `INSTALLFOLDER` | `InstallDirDlg`, via `WIXUI_INSTALLDIR` | where the payload goes; default `C:\Program Files\<PRODUCT_NAME>` |
    | `ENDPOINT` | `EndpointDlg`, an `Edit` control | `service install --endpoint`; empty means none |
    | `SELFUPDATE` | `EndpointDlg`, a checkbox, default `1` | the self-update consent of [CLT-self-update-one-lifecycle §3](CLT-self-update-one-lifecycle.md) |
    | `FLEETFILES` | none | `service install --fleet-files "[FLEETFILES]."`; empty means none |
    | `BOOTSTRAPPASSWORDFILE` | none | `service install --bootstrap-password-file "[BOOTSTRAPPASSWORDFILE]"`; empty means none |

   - The `.msi` delivers `INSTALLFOLDER\supervisor.exe`.
   - After the install it runs `service install` with the flags of the table, each only where its
     property is set. `SELFUPDATE` empty or `0` passes `--no-self-update`.
   - Before a real removal it runs `service stop`, then `service uninstall`, under the condition
     of [CLT-accounts-network-and-sysusers §10](CLT-accounts-network-and-sysusers.md).
   - The `.` after `[FLEETFILES]` keeps a backslash from standing before the closing quote.
     `C:\dir\.` names the same directory as `C:\dir\`.
   - With `FLEETFILES` set, the command line also carries `--no-wait` (clause 3).
   - `FLEETFILES` without `ENDPOINT` fails the install before any file is installed, with a message
     that names both properties.
   - `BOOTSTRAPPASSWORDFILE` without `FLEETFILES` fails the install the same way.
   - Without `FLEETFILES`, the command line carries neither `--fleet-files` nor `--no-wait`.
   - **The `.msi` asks for no client identity.** The certificate and its key are files the operator
     puts on the host. `EndpointDlg` says that they are added to `supervisor.toml` afterwards, or
     through `service install --interactive` from an elevated prompt. It mentions no credential,
     because the Client reads none
     ([SEC-admission-bootstrap-ca-optional §3](SEC-admission-bootstrap-ca-optional.md)).
2. **The bootstrap password stands on no command line and in no property.** It always comes as a
   file, and `BOOTSTRAPPASSWORDFILE` and `-BootstrapPasswordFile` name only that file. A bootstrap
   identity is never built into the binary; it lies in the directory `FLEETFILES` names.
3. **`service install --no-wait` leaves the enrolment to the service.**
   - Where
     [SEC-bootstrap-certificates-and-enrolment §18](SEC-bootstrap-certificates-and-enrolment.md)
     would enrol, the install opens the bootstrap identity as that clause states, the password
     file included.
   - It writes the opened certificate and key into the state directory, through the adapter of
     [CLT-accounts-network-and-sysusers §15](CLT-accounts-network-and-sysusers.md), with the access
     of the Client's own key. It never writes the password.
   - It starts the service, which enrols (clause 4), prints that the service enrols, and returns
     without waiting. A service that already runs is left running. This is the one exception to
     [CLT-accounts-network-and-sysusers §9](CLT-accounts-network-and-sysusers.md): an install that
     left a bootstrap identity starts the service it registered.
   - Where the install would not enrol, `--no-wait` changes nothing.
   - Without `--no-wait`, the install waits as
     [SEC-bootstrap-certificates-and-enrolment §18](SEC-bootstrap-certificates-and-enrolment.md)
     states.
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
   - It passes the properties it was asked for, and no other:
     - `-Endpoint <URL>` passes `ENDPOINT=<URL>`;
     - `-NoSelfUpdate` passes `SELFUPDATE=0`;
     - `-FleetFiles <dir>` passes `FLEETFILES=<dir>`;
     - `-BootstrapPasswordFile <file>` passes `BOOTSTRAPPASSWORDFILE=<file>`.
   - It asks nothing.
   - `-FleetFiles` and `-BootstrapPasswordFile` each need `-Endpoint`. Without it, the script
     refuses them before it downloads.
   - It refuses a value of either with a quote, a control character or a line break, as it refuses
     such an `-Endpoint`.
   - Each of their values names an absolute path that exists: a directory for `-FleetFiles`, a
     file for `-BootstrapPasswordFile`. Otherwise the script refuses it before it downloads.
6. **The winget manifest sets no property, and the operator passes them with `--custom`.**
   - The manifest sets no endpoint and no other property of clause 1.
   - The operator passes the `.msi`'s properties with `winget install --custom`. The documentation
     says so, and shows all three of an enrolment:

   ```console
   winget install OpAMPFleet.Agent --custom "ENDPOINT=<URL> FLEETFILES=<dir> BOOTSTRAPPASSWORDFILE=<file>"
   ```

   - The documentation also shows `SELFUPDATE=0` passed the same way.

**Out of scope:**

- `--no-wait` in `install.sh` and in the post-install of the Linux packages, which keep waiting;
- a dialog for the fleet files or the password file;
- removing the files under `FLEETFILES` after the enrolment, which stays the operator's;
- Windows on `arm64`, for which no `.msi` is built.

## Latitude

None.

## Alternatives considered

- **The `.msi` waits for the approval inside `msiexec`.** No new state is needed. Every rollout
  waits until an operator approves, and Intune or Group Policy may time the install out.
- **The service reads `bootstrap.p12` and the password file from `FLEETFILES` at each start.** The
  password file would have to stay readable for the service. The configuration would name a
  directory outside the state the Client owns.
- **`service install` starts a detached process that enrols.** A process outliving a deferred
  custom action is not tracked by Windows Installer or the service manager. Its failure goes
  unseen.
- **`--no-wait` on every platform.** Same behaviour everywhere. The Linux install and the
  post-install of the Linux packages would no longer wait, and the human kept them waiting.
- **Pass the password as a property.** It would stand in the verbose log and in the registry of
  the installed product.

## Sources / Prior art

- Windows Installer: formatted text and the `Secure` property list; `msiexec` logging with `/l*v`.
- Microsoft C runtime: parsing of command-line arguments, backslashes before a quote.
- `packaging/install/install.sh`, its `--fleet-files` and `--bootstrap-password-file`.
- Ticket 21 of the design revision of 2026-11-30, "A zero-touch install on Windows enrols the
  host in one step", and the human's answers of 2026-12-02.

## Consequences

- Positive: an Intune, Group Policy or `/qn` rollout enrols each host in one step and reports
  success at once (G-11, G-17).
- Positive: the password reaches no log, no property and no command line.
- Negative: an opened bootstrap key lies in the state directory until the approval. It has the
  access of the Client's own key, which lies beside it.
- Negative: a host whose request is rejected keeps the left identity until it is uninstalled or
  enrolled again.
- Follow-ups: none.

## Enforcement

These tests carry `Verifies: CLT-msi-enrols-in-one-step`:

- In [`msi_exe_command.rs`](../../crates/fleet-agent/tests/msi_exe_command.rs) (clause 1):
  - `each_install_runs_one_service_install_with_the_flags_its_properties_ask_for` evaluates the
    launch conditions and the condition of each `service install` for every set of `ENDPOINT`,
    `FLEETFILES` and `BOOTSTRAPPASSWORDFILE`. It splits each command line as the C runtime does,
    with a `FLEETFILES` that ends in a backslash and holds a space. It expects `--fleet-files`
    whole, with `--no-wait`, and each flag only where its property is set;
  - `the_fleet_files_properties_are_secure_and_empty_by_default`;
  - `register_service_with_endpoint_survives_the_crt` and `register_service_survives_the_crt`
    split each registering command line as the C runtime does. Each finds `--endpoint` only where
    its property is set;
  - `stop_and_unregister_survive_the_crt` parses the stop and the deregistration as
    `service stop` and `service uninstall`;
  - `the_endpoint_dialog_names_the_identity_and_no_credential` reads `EndpointDlg.wxs`. It finds
    the client certificate, `cert_file`, `key_file` and `%ProgramData%` named, and no credential;
  - on Windows, `the_appended_dot_resolves_to_the_directory_itself` resolves `C:\dir\.` to
    `C:\dir`.
- In [`install_script_windows.rs`](../../crates/fleet-tools/tests/install_script_windows.rs),
  `the_rendered_script_declares_the_fleet_files_and_the_password_file` (clauses 2 and 5).
- The Windows job of [`checks.yml`](../../.github/workflows/checks.yml), step "install.ps1
  refuses a mismatching .msi and hands a matching one to msiexec" (clauses 2 and 5).
  - It asserts that `install.ps1` hands `ENDPOINT`, `FLEETFILES` and `BOOTSTRAPPASSWORDFILE` to
    `msiexec`, and no other property.
  - It asserts the refusal of a quote, a control character, a line break, a relative path, a
    missing path, a path of the other kind, either value without `-Endpoint`, and
    `-BootstrapPasswordFile` without `-FleetFiles`, before the download. Each case asserts the
    message of the check that refuses it.
- In `crates/fleet-agent` (clauses 3 and 4):
  - `install_leaves_the_enrolment_to_the_service_only_when_told`, in
    [`cli.rs`](../../crates/fleet-agent/src/cli.rs);
  - `leaving_writes_the_opened_identity_and_no_password_and_returns`,
    `a_run_with_no_bootstrap_identity_leaves_nothing`,
    `a_left_identity_is_taken_up_until_enrolled_and_then_deleted`,
    `a_left_identity_over_the_bound_is_refused` and
    `an_uninstall_deletes_the_left_identity_and_keeps_the_rest`, in
    [`enrol.rs`](../../crates/fleet-agent/src/service/enrol.rs);
  - `a_service_left_a_bootstrap_identity_enrols_with_it_and_deletes_it`, in
    [`enrolment_e2e.rs`](../../crates/fleet-agent/tests/enrolment_e2e.rs). It starts the Client
    with a left identity, no client certificate and one Supervisor. The Client enrols against a
    test Server and logs the key fingerprint. Its Supervisor has not run while the request waits.
    The Client deletes the identity once the certificate is stored, and then its Supervisor runs.

**Not mechanically decidable:** two claims, each for its reason below.

- That no `msiexec` log holds the password follows from clause 2, since only paths are passed.
  The review checks that no property, command line or log line takes the file's content.
- That `service install --no-wait` starts the service (clause 3) needs a real service manager.
  No test of the suite registers a service: CI runs no service manager it may change, and the
  service smoke test runs only on a throwaway machine. The review checks the start.
