# Ticket: The installers take the proxy, so a host behind one enrols in one step

## What to build

`service install` takes `--proxy`, `--no-proxy`, `--proxy-username` and `--proxy-password-file`
and writes `[proxy]` into a file it creates, as it writes `--endpoint`. It copies the password
file into the data root, readable by the Client's account alone, and names the copy. `--interactive`
and `service config` ask for the URL and the list. The `.msi` takes `PROXY`, `NOPROXY`,
`PROXYUSERNAME` and `PROXYPASSWORDFILE`; `install.sh` and `install.ps1` pass the same on. An
enrolment the install runs goes through the proxy. The scripts also fetch the release through the
proxy they are given: `install.sh` with `curl --proxy`, or `wget` with its proxy set, and
`install.ps1` with `Invoke-WebRequest -Proxy`. They send a Basic credential for that fetch only to
a loopback proxy, as the Client does, and never on a command line. Without a proxy option, their
fetch behaves as today. The installation chapters of the manual say how.

## Acceptance criteria

- [ ] Given `service install --endpoint … --proxy … --no-proxy …` on a host without a
      configuration, when it runs, then the file holds `[proxy]` with both, and the enrolment it
      runs goes through the proxy.
- [ ] Given `--proxy-username` and `--proxy-password-file`, when the install runs, then the data
      root holds a copy of the file readable by the Client's account alone, `password_file` names
      it, and no command line or log holds the password.
- [ ] Given an existing configuration, when the install runs with the proxy options, then the file
      is kept untouched, as it is for `--endpoint`.
- [ ] Given `service config` on an installed host, when the operator answers the proxy questions,
      then `[proxy]` is written or edited, each question offering what the file holds.
- [ ] Given `msiexec /qn ENDPOINT=… PROXY=… NOPROXY=… PROXYUSERNAME=… PROXYPASSWORDFILE=…`, when
      the custom action's command is built, then it carries the four options, and the password
      file's content stands nowhere in it.
- [ ] Given `install.sh --endpoint … --proxy …` and `install.ps1 -Endpoint … -Proxy …`, when they
      run `service install` or the `.msi`, then they pass the options on.
- [ ] Given `install.sh --proxy http://<proxy>:<port>`, when it fetches the release, then the
      fetch goes through that proxy, with `curl` and with `wget`; given `install.ps1 -Proxy …`,
      then `Invoke-WebRequest` goes through it.
- [ ] Given a proxy username and password file for a proxy on a loopback IP literal, when a script
      fetches the release, then the fetch carries Basic, and no command line of a process it starts
      holds the password; given the same for a proxy elsewhere, then the script fails before it
      fetches, naming the loopback rule.
- [ ] Given a proxy username and password file and only `wget` on the host, when `install.sh`
      fetches, then it fails, naming `curl`, since `wget` takes the password on its command line.
- [ ] Given a proxy option without the endpoint, when a script runs, then the proxy serves its
      fetch, and the username and password file without the endpoint still serve only that fetch.
- [ ] Given every existing install, `.msi` and questionnaire test, when it runs, then it passes
      unchanged.

## Read first

- Touches: `crates/fleet-agent/src/cli.rs`, `crates/fleet-agent/src/config_init.rs`,
  `crates/fleet-agent/src/service/mod.rs`, `crates/fleet-agent/src/service/enrol.rs`,
  `packaging/windows/supervisor.wxs`, `packaging/install/install.sh`,
  `packaging/install/install.ps1`, `packaging/install/render.sh`,
  `packaging/install/render-ps1.sh`, `crates/fleet-tools/tests/install_script.rs`,
  `crates/fleet-agent/tests/msi_exe_command.rs`,
  `crates/fleet-agent/tests/install_roots.rs`, `docs/manual/client-install.md`,
  `docs/manual/client-install-packages.md`, `CHANGELOG.md`.
- The record: [CLT-proxy-tunnels-by-connect](../../adr/CLT-proxy-tunnels-by-connect.md) clause 10;
  [CLT-msi-enrols-in-one-step](../../adr/CLT-msi-enrols-in-one-step.md);
  [CLT-install-script-and-winget](../../adr/CLT-install-script-and-winget.md);
  [CLT-install-script-holds-its-msi](../../adr/CLT-install-script-holds-its-msi.md);
  [CLT-installed-service-capped-log](../../adr/CLT-installed-service-capped-log.md);
  [CLT-accounts-network-and-sysusers](../../adr/CLT-accounts-network-and-sysusers.md) for the
  copy's access.
- Golden path: `--endpoint`, `--no-self-update` and `--bootstrap-password-file` through
  `service install`, the `.msi` and both scripts.
- Seam: the `.msi` command test, the questionnaire's pure `render` and `edit`, the install tests,
  and the install-script tests, with the recording proxy of ticket 01 in front of the release.

## Blocked by

- docs/plan/http-proxy/03-no-proxy-list.md
- docs/plan/http-proxy/04-proxy-basic-auth.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)).
The `.msi` and `install.ps1` run only on Windows, which the human checks on a real host.
Stop: if the copy of the password file cannot be made readable by the service's account alone on
one platform, the session hands off.
