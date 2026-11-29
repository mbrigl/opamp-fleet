# Ticket: The unit waits for the network, and the packages declare the account

## What to build

The Client's systemd unit holds `Wants=` and `After=network-online.target`. The `.deb` and the
`.rpm` ship `/usr/lib/sysusers.d/<PRODUCT_NAME>.conf`, and the post-install runs `systemd-sysusers`
on it where present, else `useradd` as today.

## Acceptance criteria

- [ ] Given a system install, when the unit is rendered, then the Client's unit waits for
      `network-online.target` and the second service's does not.
- [ ] Given a host with `systemd-sysusers`, when the post-install runs, then it applies the
      packaged entry before the `getent` check.
- [ ] Given a host without it, when the post-install runs, then `useradd` creates the account.
- [ ] Given the package tables, when the packages are built, then both carry the entry.
- [ ] Given the successor is accepted, when the ticket lands, then every `Verifies:` marker and
      every citation of the superseded record moves to the successor, and the old record's status
      line and index row say superseded.

## Read first

- Touches: `crates/fleet-agent/src/service/manager.rs`, `packaging/linux/`,
  `crates/fleet-agent/Cargo.toml`, `docs/manual/client.md`
- ADRs: CLT-accounts-network-and-sysusers (supersedes CLT-accounts-service-runs-under).
- Seam: the unit's text tests and the post-install suite.

## Blocked by

- docs/plan/client-bounds/09-windows-layout-root-held.md
- docs/plan/client-bounds/19-uninstall-purges-on-request.md

## Mode

with the human: the tickets of this spec are worked in sequence on the one branch
`feat/client-bounds`, after the human has accepted the commit of ADRs, and land in one pull
request (the human's choice). Stop: two failed attempts at a criterion hand off with the state
written here.
