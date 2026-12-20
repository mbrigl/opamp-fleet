# Ticket: The manual's systemd unit keeps starting a Server whose start is refused

## What to build

Since 0.8.15 a second Server on one `data_dir` fails its start. The manual says of it, in
[One Server per data directory](../../manual/server.md#one-server-per-data-directory): "The second
Server does not wait for the lock; the service manager starts it again." With the unit the manual
gives in [the setup](../../manual/setup.md#2-configure-and-start-the-server), systemd soon stops
doing so.

- The unit says `Restart=on-failure` and no more. systemd's `RestartSec` defaults to 100 ms, and its
  default start limit is five starts in ten seconds.
- A Server refused by the lock ends at once. The debug build of 3a5dde905, started five times beside
  a running one, ended with status 1 after 8 to 12 ms each time.
- So the limit is reached in less than a second. systemd then leaves the unit `failed`, and no
  Server serves once the first one ends, until someone starts it by hand. A drain alone takes up to
  20 seconds.

The manual knows this for the standby on PostgreSQL, in
[A CA key in a file means a standby](../../manual/server.md#a-ca-key-in-a-file-means-a-standby), and
asks for `StartLimitIntervalSec=0` and `RestartSec=5` in its unit alone. The cold standby over
shared storage, which [SRV-one-server-per-data-dir](../../adr/SRV-one-server-per-data-dir.md) names
among its consequences, needs the same. So does a `server-ha` whose host starts before its database
answers.

After this ticket the unit in the setup carries both settings, and the two sections of `server.md`
rely on it. The setup says in a sentence why they stand there. The settings cost one thing: a Server
whose configuration is wrong is tried every five seconds rather than left `failed`, and its message
stands in the journal each time.

## Acceptance criteria

- [ ] Given the unit in `docs/manual/setup.md`, when it is read, then `[Unit]` holds
      `StartLimitIntervalSec=0` and `[Service]` holds `RestartSec=5` beside `Restart=on-failure`.
- [ ] Given *One Server per data directory*, when an operator reads that the service manager starts
      the second Server again, then the section links the unit and names the two settings for a unit
      of the operator's own.
- [ ] Given *A CA key in a file means a standby*, when it is read, then it no longer asks for an
      addition the unit already holds.
- [ ] `CHANGELOG.md` tells an operator who copied the unit to add the two settings.
- [ ] `scripts/check-all.sh` is green.

## Read first

- Touches: `docs/manual/setup.md`, `docs/manual/server.md`, `CHANGELOG.md`
- [SRV-one-server-per-data-dir §3](../../adr/SRV-one-server-per-data-dir.md): the Server does not
  wait and does not retry; the service manager or the orchestrator starts it again.
- The seam: none. No test reads the unit; `systemd-analyze verify` on the copied unit shows that
  systemd takes both keys in their sections.

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
caps open unattended work at zero.
