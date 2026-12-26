# CLT-install-uninstall-scripts: One command installs and enrols the Client, and a guarded purge removes it

- **Status:** 🟡 proposed
- **Date:** 2026-12-26
- **Deciders:** Markus Brigl
- **Applies to:** the install scripts in `packaging/install/` (`install.sh`, `install.ps1` and their renderers `render.sh` and `render-ps1.sh`), the winget manifest templates and their renderer in `packaging/winget/`, the properties, dialogs and `service install` command lines of `packaging/windows/supervisor.wxs`, `service install --no-wait` and the bootstrap identity it leaves in the state directory, the enrolment of the running service in `crates/fleet-agent/src/service/enrol.rs`, `crates/fleet-agent/src/platform/storage.rs` and `crates/fleet-agent/src/connection/tls.rs`, the machine `Path` entry of `service install` and `service uninstall` on Windows in `crates/fleet-agent/src/service/manager/` and `crates/fleet-agent/src/service/windows_config.rs`, `service uninstall` and its `--purge` in `crates/fleet-agent/src/cli.rs`, `crates/fleet-agent/src/main.rs`, `crates/fleet-agent/src/service/manager/` and `crates/fleet-agent/src/service/layout.rs`, the tests of all these in `crates/fleet-tools/tests/` and `crates/fleet-agent/`, the release workflow that renders and attaches the scripts and the manifest, the Windows job `client-windows` of `.github/workflows/ci.yml`, and every document that tells an operator how to install, roll out, run on the command line, or remove the Client
- **Supersedes:** [CLT-install-and-uninstall](CLT-install-and-uninstall.md)

## Context

**Why this successor.** OPS-product-checks-in-ci-workflow moves the Windows job `client-windows`
from `checks.yml` to `ci.yml`. This ADR restates CLT-install-and-uninstall with that change, and
changes nothing else it decided. Its *Applies to* and its *Enforcement* name `ci.yml`. It cites
CLT-service-accounts-sysusers-network where it cited the ADR CLT-service-accounts-sysusers-network
supersedes. It splits each sentence that ran past 25 words, with its meaning kept.

The native installers are a `.deb`, an `.rpm` and an `.msi`
([CLT-installed-service-and-layout](CLT-installed-service-and-layout.md)). Each ships the binary
and calls `service install`, the one install path. By hand, an operator takes five steps:

1. Pick the file for the host's package format and architecture.
2. Download it.
3. Check it against `SHA256SUMS`.
4. Install it.
5. Run `service install --endpoint` to configure and enrol the host.

Provisioning scripts repeat these steps, and each repetition is a chance to skip the checksum. An
operator who rolls the Client out on Windows by Intune, Group Policy or `msiexec /qn` needs the
same one step. G-11 asks that the Client installs as a native service on every platform; G-17
asks that each Agent is identified.

**Two conventions shorten the install.**

- **`curl … | sh`.** Tools such as rustup, k3s and the Tailscale client install with one line. The
  common form fetches a script over HTTPS and runs it as root. The trust anchor is the HTTPS origin
  of the script. A script that fetches a checksum from the same origin as the file adds nothing to
  that anchor.
- **winget.** Microsoft's package manager installs from manifests in the community repository
  `microsoft/winget-pkgs`. A manifest is three YAML files: version, installer and default locale.
  Its schema is version 1.28.0 today. A pull request to that repository publishes it. That pull
  request is outward-facing, and the maintainer keeps it.

**Three forces shape the Windows script.**

- **A file swapped after its check.** The `.msi` sits under the user's temporary directory. A
  process of the same user without elevation may write there. Between the hash and the moment
  `msiexec` opens the file, such a process can replace it. A check that ends before the install
  begins promises nothing.
- **An unprompted restart.** `msiexec /qn` without `/norestart` lets Windows Installer restart the
  host when a package asks for it. An operator who bootstraps a host from a remote shell loses the
  session and the host.
- **A property smuggled in by the endpoint.** An `-Endpoint` holding a quote ends `ENDPOINT="…"`,
  and the rest passes as further properties. The script must pass only the properties it was asked
  for.

**An enrolment inside `msiexec` would hold every rollout.** A rollout tool reports an install done
when `msiexec` returns. An enrolment waits for an operator's approval
([SEC-enrolment-bootstrap-or-token §29](SEC-enrolment-bootstrap-or-token.md)).
So the `.msi` registers and starts the service, and the service enrols. The bootstrap identity
that `service install` opens must reach the running service. The install leaves it in the state
directory, which already holds the Client's own key and a pending request's key
([CLT-service-accounts-sysusers-network §15](CLT-service-accounts-sysusers-network.md)).

Two values of the `.msi`'s command line need care. Windows Installer formats `[FLEETFILES]` into
the custom action's command line as it stands. A directory that ends in a backslash, quoted, ends
in `\"`, and the C runtime reads that as an escaped quote. The bootstrap password never stands on
a command line, in a property, or in a log: a verbose `msiexec` log records every property and
every command line.

**The command on the path.** On Linux the command on `PATH` is a symlink through `current`, so the
operator's first diagnostic command answers for the binary the service runs
([CLT-service-accounts-sysusers-network §5](CLT-service-accounts-sysusers-network.md)). On Windows
the `.msi` puts `supervisor.exe` into `INSTALLFOLDER`, which the `.msi` does not add to `Path`. An
operator who types the full path often picks the `.msi`'s copy. After a self-update that copy is the
old version, while the service runs the new one from `current`. `current` on Windows is a junction
to the running version's directory
([CLT-service-accounts-sysusers-network §6](CLT-service-accounts-sysusers-network.md)). A directory
entry in `Path` through the junction follows each switch, as the Linux symlink does.

**Removing an install for good.** `service uninstall` deregisters the service and deletes nothing
([CLT-installed-service-and-layout §17](CLT-installed-service-and-layout.md)). The state directory
survives it, so a log that explains a failed start is still there
([CLT-installed-service-and-layout §19](CLT-installed-service-and-layout.md)). A package removal
takes the layout, and a dpkg purge also the data root
([CLT-service-accounts-sysusers-network §5](CLT-service-accounts-sysusers-network.md)). An install
from the archive, the install script or by hand has no package to purge. Without a purge of its own,
removing it for good means finding and deleting the layout root, the configuration, the state and
the log by hand. The default stays right: a reinstall picks up the identity and the configuration.
The human chose an opt-in flag without a prompt, so a script can use it. Two forces shape the purge:

- **A wrong root must not be emptied without a question.** `--root` given alone is the data root
  too. `--root /opt`, `--root /`, `C:\`, `$HOME`, or a root that is a link to one of these would
  empty the whole tree. Clause 27 asks nothing, so a typo would cost the host. The human chose a
  guard before anything is deleted.
- **The roots must not be removed under a live Client.** On Linux the systemd deregistration
  disables the unit and removes its file, and it does not stop the unit. A Client left running
  keeps its identity and writes state into an emptied data root. launchd's removal and the Windows
  path stop the Client on their own. The human decided the stop on every platform.

**Constraints from other decisions.**

- Every install path can withdraw the self-update consent, and none asks for a name
  ([CLT-self-update-one-lifecycle §3](CLT-self-update-one-lifecycle.md)).
- No installer starts the service it registers, and no package ships a unit file
  ([CLT-service-accounts-sysusers-network §4](CLT-service-accounts-sysusers-network.md),
  [CLT-service-accounts-sysusers-network §9](CLT-service-accounts-sysusers-network.md)). Clause 13
  holds the one exception.
- [OPS-releases-glibc-floor-installers](OPS-releases-glibc-floor-installers.md) decides which
  files a release holds and how they are attested. This record decides what the install scripts
  and the winget manifest do.
- The `.msi` takes its settings as public properties (clause 11). So a silent install can
  configure the endpoint and withdraw the consent.
- [CLT-service-accounts-sysusers-network §4](CLT-service-accounts-sysusers-network.md) decides what
  the `.msi` delivers and runs, and
  [CLT-service-accounts-sysusers-network §10](CLT-service-accounts-sysusers-network.md) its
  properties and that it asks for no client identity. Both point here for clause 11.
- [SEC-enrolment-bootstrap-or-token §30](SEC-enrolment-bootstrap-or-token.md)
  decides how a host installed from the `.msi` enrols, and points here for clauses 13 and 14.
- [CLT-proxy-tunnel-in-fleet-transport §10](CLT-proxy-tunnel-in-fleet-transport.md) adds the
  proxy options to both scripts and the proxy properties to the `.msi`, beside the options and
  properties this record names.

The tests of the scripts and the manifest live in `crates/fleet-tools/tests/`, beside the other
tests of rendered release files.

## Decision

We will install and enrol the Client with one command from a checked native package, and remove it
with a guarded `service uninstall --purge`. On Windows, `current` names it on the `Path`.

### The Linux install script

1. **One script per release, named `install.sh`, rendered by the release run.**
   - The release run writes the release's version and the SHA-256 of its four Linux packages into
     a template in the repository.
   - The script downloads from that release's URL, and from no other release.
   - The environment variable `OPAMP_FLEET_DOWNLOAD_BASE` may replace the base URL, for a mirror.
     The written checksums still decide.
2. **It runs on Linux on `amd64` and `arm64`, as root, and refuses everything else.**
   - It reads the architecture from `uname -m`.
   - On another system or architecture it exits non-zero and names the release's archives.
   - Run by another user, it exits non-zero and says to run it as root.
3. **It installs the `.deb` where `dpkg` exists, else the `.rpm` where `rpm` exists.**
   - It installs a `.deb` with `apt-get install`, which resolves the package's dependencies, and
     with `dpkg -i` where `apt-get` is missing.
   - It installs an `.rpm` with `rpm -U`.
   - Without either tool it exits non-zero and names the `.tar.gz`.
4. **Nothing is installed that does not match its written checksum.**
   - It downloads with `curl`, or with `wget` where `curl` is missing, over HTTPS.
   - It compares the file's SHA-256 with the written one before the package manager sees the file.
   - A mismatch removes the file and exits non-zero.
5. **It configures the host only when asked, through `service install`.**
   - `--endpoint <URL>` runs `opamp-fleet service install --endpoint <URL>` after the package.
   - `--fleet-files <dir>`, `--bootstrap-password-file <file>` and `--no-self-update` pass on to
     that command. Each needs `--endpoint`. Without it, the script refuses them before it
     downloads anything.
   - It asks nothing. It starts no service.

### The Windows install script

6. **One script per release, named `install.ps1`, rendered by the release run.**
   - The release run writes the release's version and the SHA-256 of its `.msi` into a template in
     the repository.
   - The script downloads from that release's URL, and from no other release.
   - The environment variable `OPAMP_FLEET_DOWNLOAD_BASE` may replace the base URL, for a mirror.
     The written checksum still decides.
7. **It runs on 64-bit Windows, elevated, and refuses everything else.**
   - On another architecture it exits non-zero and names the release's archives.
   - Run without elevation, it exits non-zero and says to run it as an administrator.
8. **Nothing is installed that does not match its written checksum.**
   - The script downloads over HTTPS into a new directory under the user's temporary directory.
   - It opens the file so that no other process may write or delete it.
   - It hashes the file through that handle and compares the SHA-256 with the written one.
   - It holds the handle until `msiexec` returns.
   - A mismatch removes the file and exits non-zero.
9. **It installs silently and never restarts the host.**
   - It runs `msiexec /i <file> /qn /norestart`, waits, and exits with `msiexec`'s exit code.
   - It refuses an `-Endpoint` with a character that a URL does not hold, before it downloads.
     A quote, a space, and a control character are such characters, at any place.
   - The properties the script passes, and that it asks nothing, are clause 15.

### Both scripts

10. **A truncated script runs nothing.** The body of `install.sh` and of `install.ps1` is one
    function, called on the last line.

### The `.msi` and the enrolment by the service

11. **The `.msi` takes five public properties, delivers one program, and runs `service install`.**
    - Each property is public and listed `Secure`
      ([CLT-service-accounts-sysusers-network §10](CLT-service-accounts-sysusers-network.md) says
      why).
    - The proxy properties of
      [CLT-proxy-tunnel-in-fleet-transport §10](CLT-proxy-tunnel-in-fleet-transport.md) stand
      beside these five.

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
      of [CLT-service-accounts-sysusers-network §10](CLT-service-accounts-sysusers-network.md).
    - The `.` after `[FLEETFILES]` keeps a backslash from standing before the closing quote.
      `C:\dir\.` names the same directory as `C:\dir\`.
    - With `FLEETFILES` set, the command line also carries `--no-wait` (clause 13).
    - `FLEETFILES` without `ENDPOINT` fails the install before any file is installed, with a
      message that names both properties.
    - `BOOTSTRAPPASSWORDFILE` without `FLEETFILES` fails the install the same way.
    - Without `FLEETFILES`, the command line carries neither `--fleet-files` nor `--no-wait`.
    - **The `.msi` asks for no client identity.** The certificate and its key are files the
      operator puts on the host. `EndpointDlg` says that they are added to `supervisor.toml`
      afterwards, or through `service install --interactive` from an elevated prompt. It mentions
      no credential, because the Client reads none
      ([SEC-admission-bootstrap-ca-optional §3](SEC-admission-bootstrap-ca-optional.md)).
12. **The bootstrap password stands on no command line and in no property.** It always comes as a
    file, and `BOOTSTRAPPASSWORDFILE` and `-BootstrapPasswordFile` name only that file. A bootstrap
    identity is never built into the binary; it lies in the directory `FLEETFILES` names.
13. **`service install --no-wait` leaves the enrolment to the service.**
    - Where
      [SEC-enrolment-bootstrap-or-token §29](SEC-enrolment-bootstrap-or-token.md)
      would enrol, the install opens the bootstrap identity as that clause states, the password
      file included.
    - It writes the opened certificate and key into the state directory, through the adapter of
      [CLT-service-accounts-sysusers-network §15](CLT-service-accounts-sysusers-network.md), with
      the access of the Client's own key. It never writes the password.
    - It starts the service, which enrols (clause 14), prints that the service enrols, and returns
      without waiting. A service that already runs is left running. This is the one exception to
      [CLT-service-accounts-sysusers-network §9](CLT-service-accounts-sysusers-network.md): an
      install that left a bootstrap identity starts the service it registered.
    - Where the install would not enrol, `--no-wait` changes nothing.
    - Without `--no-wait`, the install waits as
      [SEC-enrolment-bootstrap-or-token §29](SEC-enrolment-bootstrap-or-token.md)
      states.
14. **A service that is not enrolled enrols with the identity the install left.**
    - At start it reads that identity once into memory, bounded as
      [SEC-enrolment-bootstrap-or-token §26](SEC-enrolment-bootstrap-or-token.md)
      bounds a `bootstrap.p12`.
    - It requests and waits as the install's enrolment does, and logs the key fingerprint.
    - It starts no Supervisor until the issued certificate is stored.
    - Once the certificate is stored, it deletes the identity it was left. The files under
      `FLEETFILES` stay where they are.
    - A service that is enrolled ignores and deletes a left identity.
15. **`install.ps1` takes `-FleetFiles <dir>` and `-BootstrapPasswordFile <file>`.**
    - It passes the properties it was asked for, and no other:
      - `-Endpoint <URL>` passes `ENDPOINT=<URL>`;
      - `-NoSelfUpdate` passes `SELFUPDATE=0`;
      - `-FleetFiles <dir>` passes `FLEETFILES=<dir>`;
      - `-BootstrapPasswordFile <file>` passes `BOOTSTRAPPASSWORDFILE=<file>`.
    - The proxy parameters of
      [CLT-proxy-tunnel-in-fleet-transport §10](CLT-proxy-tunnel-in-fleet-transport.md) stand
      beside these.
    - It asks nothing.
    - `-FleetFiles` and `-BootstrapPasswordFile` each need `-Endpoint`. Without it, the script
      refuses them before it downloads.
    - It refuses a value of either with a quote, a control character or a line break, as it
      refuses such an `-Endpoint` (clause 9).
    - Each of their values names an absolute path that exists: a directory for `-FleetFiles`, a
      file for `-BootstrapPasswordFile`. Otherwise the script refuses it before it downloads.

### The winget manifest

16. **One manifest per release, three files, rendered by the release run.**
    - The files are `OpAMPFleet.Agent.yaml`, `OpAMPFleet.Agent.installer.yaml` and
      `OpAMPFleet.Agent.locale.en-US.yaml`, under the package identifier `OpAMPFleet.Agent`.
    - Their `ManifestVersion` is `1.28.0`.
    - The release run writes the version, the `.msi`'s URL and its SHA-256 into templates in the
      repository.
17. **The manifest states what the `.msi` is.**
    - `InstallerType: wix`, `Scope: machine`, `ElevationRequirement: elevationRequired`, and the
      architecture `x64`.
    - `Publisher` and `PackageName` are the `.msi`'s `Manufacturer` and `Name`.
    - `AppsAndFeaturesEntries` names the `.msi`'s `UpgradeCode`. It names no `ProductCode`, because
      the `.msi` gets a new one with every build.
    - `License` is `Apache-2.0`.
18. **The winget manifest sets no property, and the operator passes them with `--custom`.**
    - The manifest sets no endpoint and no other property of clause 11.
    - The operator passes the `.msi`'s properties with `winget install --custom`. The documentation
      says so, and shows all three of an enrolment:

    ```console
    winget install OpAMPFleet.Agent --custom "ENDPOINT=<URL> FLEETFILES=<dir> BOOTSTRAPPASSWORDFILE=<file>"
    ```

    - The documentation also shows `SELFUPDATE=0` passed the same way.
19. **The maintainer submits it.**
    - The release run submits nothing to `microsoft/winget-pkgs`.
    - The maintainer copies the three files to
      `manifests/o/OpAMPFleet/Agent/<version>/`, runs `winget validate` on that directory and
      opens the pull request.

### The command on the Windows `Path`

20. **A system-scope `service install` on Windows adds the entry once.**
    - It appends `<layout root>\current` to the machine `Path`, as an absolute path.
    - An entry already present, compared without regard to case, is not added again.
    - The install then tells running programs that the environment changed.
21. **`service uninstall` on Windows removes exactly that entry.**
    - It removes every entry equal to `<layout root>\current`, compared without regard to case.
    - It leaves every other entry as it found it.
22. **A failed change of `Path` is a warning.** The service is registered or deregistered all the
    same, and the warning names the entry.

### The uninstall and its purge

23. **Without `--purge`, nothing changes.** `service uninstall` deregisters only.
24. **`--purge` stops the services, then removes the roots.**
    - The Client must stop the service and the second service before it deregisters them, on every
      platform.
    - Where a stop fails, the Client must deregister nothing and remove nothing. It names the
      service that failed to stop and exits with a failure code.
    - After the service and the second service are deregistered, the Client removes the layout
      root, with every staged version and `current`.
    - It then removes the data root, with the configuration, the identity, the state directory and
      the log in it.
    - It removes the Supervisors' root where it lies beneath one of the roots.
25. **`--purge` removes nothing outside the roots.**
    - A configuration, a state directory or a Supervisors' root outside the roots is left in place.
      The Client names each in its output.
    - The removal never follows a link out of a root
      ([CLT-service-accounts-sysusers-network §11](CLT-service-accounts-sysusers-network.md)).
    - It never removes the account or its group.
26. **A failed removal is named, not hidden.**
    - The Client removes what it can and names each path it failed to remove.
    - It then exits with a failure code.
27. **No prompt.** `--purge` asks nothing, on a terminal or without one.
28. **A guard checks the roots before the purge acts.** The Client must refuse the purge when any
    of these holds:
    - a root is a filesystem root or a drive root, such as `/`, `C:\` or a network share's root;
    - a root is the home directory of the account that runs the command;
    - the layout root holds neither `current` nor `versions/`;
    - the data root holds neither `supervisor.toml` nor `state/`;
    - a registration of the service exists, and its program is not `current/supervisor` beneath the
      layout root.

    The guard judges each root with its links resolved, so a link to `/` counts as `/`. A root
    that does not exist passes the checks of its contents, and the purge has nothing to remove
    there.
29. **A refused purge changes nothing and says why.**
    - The guard runs before the stop of clause 24. A refused purge stops, deregisters and removes
      nothing.
    - The refusal names the root and the reason.
    - The Client then exits with a failure code.
30. **A purge waits for each stopped service, and moves its own program out on Windows.**
    - After each stop, the purge waits up to 60 s for the service to end.
    - Where one still runs, the purge deregisters nothing, removes nothing, and fails naming it.
    - On Windows a purge run from inside the layout root moves its running program out of the root.
    - The program goes into `%TEMP%`, or beside the root where `%TEMP%` lies on another volume.
    - The purge marks the program for deletion at the next restart and removes the root.

**Out of scope:**

- apt and yum repositories, Homebrew, Scoop and Chocolatey;
- installing the `.tar.gz` on a Linux host without `dpkg` or `rpm`;
- macOS in the install script;
- submitting the winget manifest from the release run, and the token it would need;
- Windows on `arm64`, for which no `.msi` is built;
- signing the scripts;
- a restart that the operator wants after an install, which the operator starts;
- `--no-wait` in `install.sh` and in the post-install of the Linux packages, which keep waiting;
- a dialog for the fleet files or the password file;
- removing the files under `FLEETFILES` after the enrolment, which stays the operator's;
- a user-scope install on Windows, which Windows does not have
  ([CLT-installed-service-and-layout §17](CLT-installed-service-and-layout.md));
- two variant builds on one Windows host, where `supervisor` names the one whose entry comes first;
- the `.msi`'s own copy in `INSTALLFOLDER`;
- the package removal, which calls `service uninstall` without `--purge`;
- removing the Client's certificate at the Server;
- a stop by `service uninstall` without `--purge`.

## Latitude

None.

## Alternatives considered

- **The script fetches `SHA256SUMS` and checks against it.** It needs no rendering. But the file
  comes from the same origin as the package, so it adds nothing to the HTTPS anchor. Written into
  the script, the checksums are attested with it.
- **The script verifies the attestation with `gh attestation verify`.** It is the stronger check.
  It needs `gh` and a GitHub token on every host, which a provisioning run rarely has. The release
  notes keep that path for an operator who wants it.
- **One script for every release, reading the version from the GitHub API.** The API is rate
  limited for anonymous callers, and the checksums cannot be written in. A script per release pins
  what it installs.
- **The script installs the `.tar.gz` everywhere.** It works without a package manager. It bypasses
  the account creation and the `/usr/bin` link of the post-install
  ([CLT-service-accounts-sysusers-network §3](CLT-service-accounts-sysusers-network.md),
  [CLT-service-accounts-sysusers-network §5](CLT-service-accounts-sysusers-network.md)), and `dpkg`
  and `rpm` would not know the host has the Client.
- **Submitting to winget from the release run with `wingetcreate`.** It needs a personal access
  token with write access to a fork, held by the release workflow. The maintainer chose to keep the
  submission by hand.
- **Validating the manifest with `winget validate` in the release run.** The GitHub Windows runner
  images do not list winget, and its presence there is not documented. A test checks the required
  fields instead, and the maintainer validates before the submission.
- **Hash the file with `Get-FileHash`, then hand its path to `msiexec`.** One call, and no handle
  to hold. A process of the same user may replace the file between the hash and the install.
- **Keep `/qn` alone.** A package that asks for a restart then restarts the host unprompted. The
  Client's `.msi` asks for none today, so the flag costs nothing and guards a later package.
- **A private directory with an integrity label instead of a held handle.** It needs an ACL edit
  and a label that Windows PowerShell 5.1 sets only through `icacls`. A handle with
  `FileShare.Read` closes the same window with one call, and `msiexec` still reads the file.
- **Escaping a quote in `-Endpoint`.** Windows Installer has no escape inside a quoted property
  value. A refusal is the one safe answer.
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
- **`INSTALLFOLDER` in `Path`, from the `.msi`.** It names the delivered copy, which drifts from
  the running one after the first self-update.
- **A `.cmd` shim named after the product.** It avoids the variant clash. `cmd.exe` re-parses its
  arguments, and quoting through it has had injection flaws. Not taken.
- **Leaving the Windows `Path` alone.** The operator keeps typing a full path and may diagnose the
  wrong binary.
- **Taking the roots named with `--root` or `--data-root` as given, and only documenting the
  risk.** It keeps the command simple. The damage of a typo is the whole host, and a guard costs a
  few checks. The human rejected it.
- **Asking on a terminal before a purge.** A script would get the old behaviour, a person a
  question. Two behaviours of one command for the same flags. The human chose the flag.
- **Refusing `--purge` while the service runs.** The operator would stop the service by hand first.
  The command can stop it itself, and the Windows and launchd paths already do.
- **Removing everything always on uninstall.** A reinstall would enrol anew and lose the
  operator's configuration. The default keeps them on purpose.
- **No purge at all.** Removing an archive install for good stays a hunt for directories.

## Sources / Prior art

- winget manifest schema 1.28.0, its required fields and the multi-file form:
  <https://github.com/microsoft/winget-cli/tree/master/schemas/JSON/manifests/v1.28.0>,
  <https://github.com/microsoft/winget-pkgs/blob/master/doc/manifest/schema/1.28.0/installer.md>.
- winget-pkgs authoring, the manifest path, and validation:
  <https://github.com/microsoft/winget-pkgs/blob/master/doc/Authoring.md>,
  <https://github.com/microsoft/winget-pkgs/blob/master/doc/Validation.md>,
  <https://github.com/microsoft/winget-pkgs/blob/master/.github/PULL_REQUEST_TEMPLATE.md>.
- `winget install --custom` and `--override`:
  <https://github.com/microsoft/winget-cli/blob/master/doc/windows/package-manager/winget/install.md>.
- GitHub runner image software lists, which name no winget:
  <https://github.com/actions/runner-images/blob/main/images/windows/Windows2025-Readme.md>.
- Microsoft, `msiexec` command-line options, `/norestart`:
  <https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/msiexec>.
- Microsoft, `FileShare` enumeration:
  <https://learn.microsoft.com/en-us/dotnet/api/system.io.fileshare>.
- Microsoft, regular expression anchors, `$` against `\z`:
  <https://learn.microsoft.com/en-us/dotnet/standard/base-types/anchors-in-regular-expressions>.
- Windows Installer: formatted text and the `Secure` property list; `msiexec` logging with `/l*v`.
- Microsoft C runtime: parsing of command-line arguments, backslashes before a quote.
- `packaging/install/install.sh`, its `--fleet-files` and `--bootstrap-password-file`.
- Ticket 21 of the design revision of 2026-11-30, "A zero-touch install on Windows enrols the
  host in one step", and the human's answers of 2026-12-02.
- Microsoft, `WM_SETTINGCHANGE` with `Environment` after a change of the machine environment:
  <https://learn.microsoft.com/en-us/windows/win32/winmsg/wm-settingchange>.
- Rust security advisory CVE-2024-24576, on argument quoting through `cmd.exe`:
  <https://blog.rust-lang.org/2024/04/09/cve-2024-24576.html>.
- [CLT-installed-service-and-layout §17](CLT-installed-service-and-layout.md),
  [CLT-installed-service-and-layout §19](CLT-installed-service-and-layout.md).
- [CLT-service-accounts-sysusers-network §5](CLT-service-accounts-sysusers-network.md), the
  package's remove and purge and the Linux command through `current`, and
  [CLT-service-accounts-sysusers-network §6](CLT-service-accounts-sysusers-network.md), the
  junction.
- Debian Policy, `purge` versus `remove`:
  <https://www.debian.org/doc/debian-policy/ch-maintainerscripts.html>.
- `service-manager` 0.11.0, `src/systemd.rs`: `uninstall` runs `systemctl disable` and removes the
  unit file, and stops nothing.
- GNU coreutils, `rm --preserve-root`, which refuses `/` by default:
  <https://www.gnu.org/software/coreutils/manual/html_node/rm-invocation.html>.

## Consequences

- Positive: a Linux host installs the Client with one line, and the line checks what it installs.
  A Windows administrator installs it with `install.ps1` or `winget`. Each ends in the native
  package and in `service install`, the one install path.
- Positive: on Windows the check holds until the install, the host stays up, and no property
  passes that the operator did not name.
- Positive: an Intune, Group Policy or `/qn` rollout enrols each host in one step and reports
  success at once (G-11, G-17). The bootstrap password reaches no log, no property and no command
  line.
- Positive: `supervisor --version` on a Windows host answers for the binary the service runs.
- Positive: one command removes an archive or script install for good. A mistyped root is refused
  before anything is touched. No Client runs on after its roots are gone.
- Negative / trade-offs: `curl … | sh` asks the operator to trust a script run as root. The script
  is short, attested, and readable before it runs.
- Negative / trade-offs: winget's validation scans an unsigned installer that registers a service.
  It may hold the submission for manual review.
- Negative / trade-offs: a package that needs a restart leaves the host pending one, with
  `msiexec`'s exit code `3010`. The operator restarts. An endpoint written with a character no URL
  holds must be percent-encoded first.
- Negative / trade-offs: an opened bootstrap key lies in the state directory until the approval.
  It has the access of the Client's own key, which lies beside it. A host whose request is
  rejected keeps the left identity until it is uninstalled or enrolled again.
- Negative / trade-offs: the machine `Path` entry is seen only by a new session. Two variants on
  one host share the program name, so only the first entry answers to `supervisor`.
- Negative / trade-offs: `--purge` removes the identity. A later install enrols anew, and the
  Server sees a new Agent. The audit record and the log go with the state directory.
- Negative / trade-offs: a purge that failed half-way can leave a root without its markers. A
  second run then refuses that root, and the operator removes the rest by hand.
- Follow-ups: reading the `.msi`'s `ProductCode` into the winget manifest; submitting the manifest
  from the release run once the maintainer wants it.

## Enforcement

These tests carry `Verifies: CLT-install-uninstall-scripts`.

- In [`install_script.rs`](../../crates/fleet-tools/tests/install_script.rs):
  - `the_script_installs_the_deb_where_dpkg_exists_else_the_rpm` (clause 3);
  - `a_package_that_does_not_match_its_checksum_is_not_installed` (clause 4);
  - `the_script_refuses_another_architecture_and_a_user_other_than_root` (clause 2);
  - `endpoint_and_its_companions_pass_on_to_service_install` (clause 5);
  - `companions_without_an_endpoint_are_refused_before_any_download` (clause 5);
  - `the_rendered_script_names_its_release_and_runs_only_on_its_last_line` (clauses 1 and 10);
  - `the_winget_manifest_carries_every_required_field_and_the_msi_identity` (clauses 16 to 18):
    the manifest's fields set no property of the `.msi`, and the manual shows `--custom`.
- In [`install_script_windows.rs`](../../crates/fleet-tools/tests/install_script_windows.rs):
  - `the_rendered_script_names_the_release_and_its_checksum` (clause 6);
  - `the_body_is_one_function_called_on_the_last_line` (clause 10);
  - `the_rendered_script_declares_the_fleet_files_and_the_password_file` (clauses 12 and 15).
- The Windows job `client-windows` of [`ci.yml`](../../.github/workflows/ci.yml), step "install.ps1
  refuses a mismatching .msi and hands a matching one to msiexec" (clauses 7 to 9, 12 and 15).
  - It runs the rendered script under Windows PowerShell 5.1 against a dummy `.msi`.
  - It asserts the refusal of a mismatch and the arguments `msiexec` gets, `/norestart` among
    them.
  - It asserts the refusal of an `-Endpoint` with a quote or a trailing line break.
  - It asserts that `install.ps1` hands `ENDPOINT`, `FLEETFILES` and `BOOTSTRAPPASSWORDFILE` to
    `msiexec`, and no other property.
  - It asserts the refusal, before the download, of a quote, a control character and a line break.
    It asserts the same of a relative path, a missing path and a path of the other kind. It asserts
    it of either value without `-Endpoint`, and of `-BootstrapPasswordFile` without `-FleetFiles`.
    Each case asserts the message of the check that refuses it.
- In [`msi_exe_command.rs`](../../crates/fleet-agent/tests/msi_exe_command.rs) (clause 11):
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
- In `crates/fleet-agent` (clauses 13 and 14):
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
- In
  [`crates/fleet-agent/src/service/manager/scm.rs`](../../crates/fleet-agent/src/service/manager/scm.rs),
  on the `Path` value as a string:
  - `the_path_gains_current_once` (clause 20);
  - `the_uninstall_removes_only_its_own_path_entry` (clause 21);
  - `a_failed_path_change_is_a_warning` (clause 22).
- In [`service_smoke.rs`](../../crates/fleet-agent/tests/service_smoke.rs),
  `the_installed_service_starts_comes_back_from_a_crash_and_stays_down_after_a_stop`
  (clauses 20 and 21). The Windows job of the service smoke runs one install and uninstall against
  the machine environment.
- In
  [`crates/fleet-agent/src/service/manager/mod.rs`](../../crates/fleet-agent/src/service/manager/mod.rs),
  with a fake manager that records its calls where a test stops or deregisters:
  - `an_uninstall_without_purge_deletes_nothing` (clause 23);
  - `a_purge_removes_both_roots_after_deregistering` (clause 24);
  - `a_purge_stops_both_services_before_it_deregisters` (clause 24);
  - `a_purge_whose_stop_fails_deregisters_and_removes_nothing` (clause 24);
  - `a_purge_waits_for_the_stopped_client_and_fails_where_it_still_runs` (clauses 24 and 30);
  - `a_purge_leaves_a_configuration_outside_the_roots_and_names_it` (clause 25);
  - `a_purge_does_not_follow_a_link_out_of_a_root` (clause 25);
  - `a_purge_names_what_a_removed_link_led_to` (clause 25);
  - `a_path_the_purge_cannot_remove_is_named_and_fails_the_command` (clause 26);
  - `a_purge_refuses_a_filesystem_root` (clause 28), with a drive root on Windows;
  - `a_purge_refuses_a_root_that_links_to_a_filesystem_root` (clause 28);
  - `a_purge_refuses_the_home_directory` (clause 28);
  - `a_purge_refuses_a_layout_root_without_current_or_versions` (clause 28);
  - `a_purge_refuses_a_data_root_without_a_configuration_or_state` (clause 28);
  - `a_purge_refuses_a_layout_root_the_registration_does_not_name` (clause 28);
  - `a_refused_purge_stops_nothing_and_names_its_reason` (clause 29).
- In the same file, without a manager: `a_purge_asks_nothing` (clause 27). Neither the program's
  entry, nor a service manager, nor the layout reads standard input or prompts.
- In [`crates/fleet-agent/src/service/layout.rs`](../../crates/fleet-agent/src/service/layout.rs),
  on Windows: `a_purge_moves_the_running_program_out_of_the_layout_root` (clauses 24, 26 and 30).

**Not mechanically decidable:** three claims, each for its reason below.

- Clause 19, the maintainer's submission, is a step outside the repository.
- That no `msiexec` log holds the password follows from clause 12, since only paths are passed.
  The review checks that no property, command line or log line takes the file's content.
- That `service install --no-wait` starts the service (clause 13) needs a real service manager. No
  test of the suite registers a service. CI runs no service manager it may change, and the service
  smoke test runs only on a throwaway machine. The review checks the start.
