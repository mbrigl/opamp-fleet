# Installing from a native package

[← The Client](client.md) · [Installing and removing](client-install.md) · [User Manual](README.md)

## At a glance

| Way | Platform | Starts the service | Enrols the host |
|---|---|---|---|
| [`.deb`, `.rpm`](#the-deb-and-the-rpm) | Linux, glibc 2.28 or newer | no; an upgrade restarts a running one | no |
| [`install.sh`](#installsh-one-line-on-linux) | Linux on amd64 and arm64 | no | with `--endpoint` and a bootstrap identity |
| [`.msi`, `install.ps1`, winget](#on-windows-the-msi-installps1-and-winget) | Windows; `install.ps1` on x64 | with `FLEETFILES` and a bootstrap identity | with `ENDPOINT`, `FLEETFILES` and a bootstrap identity, in the background |

Each registers the service through the same `service install` as an install by hand
([Installing and removing](client-install.md)). macOS has no package: unpack the archive and run
`service install`.

The `.deb` and `.rpm` deliver the binary to `/usr/libexec/opamp-fleet`; the `.msi` delivers it to
the folder you choose. Each then runs `service install`. `/usr/bin/opamp-fleet` is a link through
`current`, so the command is always the binary the service runs.

## The `.deb` and the `.rpm`

```console
$ sudo apt install ./supervisor_1.2.3_linux_amd64.deb
$ sudo dnf install ./supervisor_1.2.3_linux_amd64.rpm
$ sudo opamp-fleet service install --interactive
$ sudo systemctl start opamp-fleet
```

- **glibc 2.28 or newer.** The Client and `opamp-fleetctl` run on RHEL 8, Debian 10, Ubuntu 20.04,
  SLES 15 SP4 and newer. They do not run without glibc, such as on Alpine.
- **The `.deb`** names the glibc it needs and depends on `passwd`.
- **The service is registered and left stopped.** Without a configuration it holds no
  certificate and refuses to start. An upgrade restarts a service that was running.
- **The account `opamp-fleet`.** The packages declare it in `/usr/lib/sysusers.d/opamp-fleet.conf`.
  The post-install applies the file with `systemd-sysusers`, else, or on its failure, runs
  `useradd`. The account has no password, `/usr/sbin/nologin` and the data root as home.
- **`--run-as opamp-fleet`** is passed only when no unit is registered yet. An upgrade keeps the
  account the unit names. A host that ran as root before the packages made the account stays root.
  Move it with `sudo opamp-fleet service install --run-as opamp-fleet` and a restart.
- No removal deletes the account, not even a purge.

**Without a terminal**, as configuration management installs a host, enrol in a step after the
package. The package's own install never enrols, so `apt` and `dnf` never wait:

```console
$ sudo dnf install -y ./supervisor_1.2.3_linux_amd64.rpm
$ sudo opamp-fleet service install --endpoint wss://fleet.example.com:4320/v1/opamp \
    --fleet-files /root/fleet --bootstrap-password-file /root/fleet/bootstrap.pass
$ sudo systemctl start opamp-fleet
```

The second step waits for approval. Run it as a task that may wait, such as an asynchronous task
in Ansible, while the window is open. Remove the directory afterwards. Leave out the password file
for a PEM pair.

## `install.sh`: one line on Linux

```console
$ curl -fsSL https://github.com/mbrigl/opamp-fleet/releases/latest/download/install.sh | sudo sh
$ curl -fsSL https://github.com/mbrigl/opamp-fleet/releases/latest/download/install.sh \
    | sudo sh -s -- --endpoint wss://fleet.example.com:4320/v1/opamp --fleet-files /root/fleet
```

- It picks the release's `.deb` or `.rpm` for the package manager and architecture.
- It checks the file against the SHA-256 the release wrote into the script. Nothing that differs
  is installed.
- With `--endpoint` it runs `service install` with `--fleet-files`, `--bootstrap-password-file`,
  `--no-self-update` and the proxy options as given.
- It runs as root, on amd64 and arm64, and starts no service.
- `latest` installs the newest release. `…/releases/download/version/<version>/install.sh` pins one.
- The script is a release file like the others: in `SHA256SUMS` and attested. Read or check it
  before you pipe it into a root shell.
- `OPAMP_FLEET_DOWNLOAD_BASE` points it at a mirror. The checksums in the script still decide.

**Behind a proxy**, `--proxy` fetches the package through it, and with `--endpoint` the
install writes it and enrols through it ([Behind a proxy](client-install.md#behind-a-proxy)):

```console
$ curl -fsSL --proxy http://127.0.0.1:3128 \
    https://github.com/mbrigl/opamp-fleet/releases/latest/download/install.sh \
    | sudo sh -s -- --endpoint wss://fleet.example.com:4320/v1/opamp --fleet-files /root/fleet \
      --proxy http://127.0.0.1:3128 --no-proxy fleet.lan \
      --proxy-username fleet --proxy-password-file /root/fleet/proxy.pass
```

- The script fetches with `curl --proxy`, or with `wget` and its proxy set, by `CONNECT`. It
  names the proxy to either tool itself.
- Without `--endpoint`, `--proxy` and its credential serve the fetch alone.
- `--no-proxy` is passed on and does not change the fetch.
- With `--proxy-username` and `--proxy-password-file`, the fetch carries Basic, only to a proxy on
  a loopback IP literal. The script hands the credential to `curl` on its standard input, never on
  a command line. It refuses a proxy elsewhere, and a host with `wget` alone, before it fetches.
- Without `--proxy`, the fetch is the one above.

## On Windows: the `.msi`, `install.ps1` and winget

**The `.msi`** asks for the installation folder, the endpoint and the self-update consent. The
endpoint is prefilled with `wss://127.0.0.1:4320/v1/opamp` in the interactive install only. The
same file installs unattended, as Intune, Group Policy and SCCM install it:

```console
C:\> msiexec /i supervisor_1.2.3_windows_amd64.msi /qn ^
       INSTALLFOLDER="C:\Program Files\opamp-fleet" ^
       ENDPOINT="wss://fleet.example.com/v1/opamp"
```

| Property | Effect |
|---|---|
| `INSTALLFOLDER` | holds the delivered program only; layout, configuration and state go to `%ProgramData%\opamp-fleet` |
| `ENDPOINT` | written into `supervisor.toml`; a silent install without it writes no configuration |
| `SELFUPDATE=0` | writes `self_update = false`, as the cleared checkbox does |
| `FLEETFILES` | the directory of the fleet's files: `server-ca.pem`, `package-signing-key.pub`, `package-signing-key-ml-dsa.pub` where the fleet requires both signatures, and the bootstrap identity; needs `ENDPOINT` |
| `BOOTSTRAPPASSWORDFILE` | the file whose first line is the password of a `bootstrap.p12`; needs `FLEETFILES` |
| `PROXY` | the HTTP proxy, `http://<host>:<port>`, written as `[proxy] url` and enrolled through; needs `ENDPOINT` |
| `NOPROXY` | the hosts and networks reached directly, comma-separated, as `[proxy] no_proxy`; needs `PROXY` |
| `PROXYUSERNAME`, `PROXYPASSWORDFILE` | Basic to a proxy on a loopback IP literal: the username, and the file whose first line is the password, copied into the data root; together, and need `PROXY` |

- Without `FLEETFILES` the MSI asks for no client identity and starts no service. Name the
  certificate and key as `[tls] cert_file` and `key_file` in
  `%ProgramData%\opamp-fleet\supervisor.toml`, then start it.
- Its `service install` adds `<layout-root>\current` to the machine `Path`, so `supervisor`
  answers for the running version
  ([What the packages add](client-config-reference.md#what-the-packages-add)).
- It passes no `--process-account`. Register one after it; later upgrades keep it.

**One step to an enrolled host.** Put the fleet's files in a directory on the host: `server-ca.pem`,
`package-signing-key.pub`, and the bootstrap identity, `bootstrap.p12` or `bootstrap.pem` with
`bootstrap-key.pem`. Add `package-signing-key-ml-dsa.pub` where the host is to require [both
signatures](client-packages.md#both-signatures): the install writes it as `[packages]
verification_key_ml_dsa`, and fails without `package-signing-key.pub` beside it. For a
`bootstrap.p12`, put its password in a file of its own. Then name both beside the endpoint:

```console
C:\> msiexec /i supervisor_1.2.3_windows_amd64.msi /qn ^
       ENDPOINT="wss://fleet.example.com/v1/opamp" ^
       FLEETFILES="C:\fleet" BOOTSTRAPPASSWORDFILE="C:\fleet\bootstrap.pass"
```

- The MSI writes the configuration, leaves the bootstrap identity it opened in the state
  directory, starts the service and returns. It does not wait for an approval, so Intune, Group
  Policy and SCCM report the install done at once.
- The service enrols in the background. It logs the request's key fingerprint to its log under
  `%ProgramData%\opamp-fleet\state\logs`. Approve the request by that fingerprint in the
  Enrolments tab, or through the REST API ([Setting up](setup.md)).
- Once the issued certificate is stored, the service deletes the identity it was left and starts
  its Supervisors. The files in `FLEETFILES` stay; removing them is yours.
- With the bootstrap pair, leave `BOOTSTRAPPASSWORDFILE` out.
- The password never stands on a command line, in a property or in a log. Only the path of its
  file is passed.
- `FLEETFILES` without `ENDPOINT`, or `BOOTSTRAPPASSWORDFILE` without `FLEETFILES`, fails the
  install before anything is installed.
- Behind a proxy, add `PROXY`, and `NOPROXY`, `PROXYUSERNAME` and `PROXYPASSWORDFILE` where they
  apply. `service install` writes them as `[proxy]`, and the service enrols through the proxy.
  `PROXY` without `ENDPOINT`, or a property without the one it needs, fails `service install`,
  and the install rolls back.
- A rejected request leaves the identity in the state directory until the host is enrolled again
  or the Client is uninstalled.

**`install.ps1`** is the one-step install for a host without winget, such as Windows Server
before 2025:

```console
PS C:\> Invoke-WebRequest -UseBasicParsing -OutFile install.ps1 `
          https://github.com/mbrigl/opamp-fleet/releases/latest/download/install.ps1
PS C:\> powershell -ExecutionPolicy Bypass -File .\install.ps1 `
          -Endpoint wss://fleet.example.com:4320/v1/opamp `
          -FleetFiles C:\fleet -BootstrapPasswordFile C:\fleet\bootstrap.pass
```

- It downloads the release's `.msi` and checks its SHA-256. A file that differs is removed, and
  nothing is installed.
- It holds the file open from the check until `msiexec /qn /norestart` returns, and exits with
  `msiexec`'s code.
- `-Endpoint <URL>` passes `ENDPOINT`; `-NoSelfUpdate` passes `SELFUPDATE=0`.
  `-FleetFiles <dir>` passes `FLEETFILES` and `-BootstrapPasswordFile <file>` passes
  `BOOTSTRAPPASSWORDFILE`, for the one step above. Nothing else is passed or asked, but the
  proxy below.
- An `-Endpoint` with a character no URL holds, such as a quote or a space, is refused before the
  download.
- `-FleetFiles` and `-BootstrapPasswordFile` each need `-Endpoint`. Each must name an absolute path
  that exists, a directory and a file, without a quote or a control character. Otherwise the
  script refuses it before the download.
- `-Proxy <URL>` downloads the `.msi` through that HTTP proxy, with `Invoke-WebRequest -Proxy`.
  With `-Endpoint` it passes `PROXY`, and `-NoProxy`, `-ProxyUsername` and `-ProxyPasswordFile`
  pass `NOPROXY`, `PROXYUSERNAME` and `PROXYPASSWORDFILE`. Each needs `-Proxy`; without
  `-Endpoint` they serve the download alone.
- `-ProxyUsername` and `-ProxyPasswordFile` go together. The script reads the password from the
  file's first line into its own process and sends it for the download, only to a proxy on a
  loopback IP literal. It refuses a proxy elsewhere before the download.
- Run it from an elevated PowerShell. It needs Windows PowerShell 5.1. It is not signed, so
  `-ExecutionPolicy Bypass` runs it once.
- `OPAMP_FLEET_DOWNLOAD_BASE` points it at a mirror.

**winget** installs the `.msi` as `OpAMPFleet.Agent` once the release's manifest is in the
community repository. Properties pass with `--custom`:

```console
C:\> winget install OpAMPFleet.Agent --custom "ENDPOINT=wss://fleet.example.com/v1/opamp"
C:\> winget install OpAMPFleet.Agent --custom "ENDPOINT=<URL> FLEETFILES=<dir> BOOTSTRAPPASSWORDFILE=<file>"
C:\> winget install OpAMPFleet.Agent --custom "ENDPOINT=<URL> SELFUPDATE=0"
```

The second enrols the host in one step, as the `msiexec` line above does. The manifest sets no
property itself.

## Living with a packaged install

- **`dpkg -l` reports the version it delivered, not the one running.** After a self-update the
  service runs a binary under `current`, which no package manager owns. So the next `apt upgrade`
  does not revert the Server's decision. `opamp-fleet --version` and the fleet view tell the truth.
- **Removing the package** stops and deregisters the service and removes every staged version.
  The state directory and `supervisor.toml` stay. A reinstall keeps the host's identity.
- **`apt purge`** deletes those too. See
  [What an uninstall leaves](client-install.md#what-an-uninstall-leaves-behind).
