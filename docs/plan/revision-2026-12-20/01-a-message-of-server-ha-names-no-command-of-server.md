# Ticket: A message of `server-ha` names no command of `server`

## What to build

`server` and `server-ha` share the code that reads the configuration and the data directory. Seven
of its error messages tell the operator to run a command and write it as `server …`, in `server-ha`
too:

| Where | The message cites |
|---|---|
| `config.rs`, the refusal of `config_dir` and `packages_dir` | `server migrate` |
| `operator_plane/credentials.rs`, three refusals in `check_basic` | `server hash-credential --basic` |
| `stores/fs/agents.rs`, an Agent record of another version | `server migrate` |
| `stores/fs/configs.rs`, a Configuration with a selector | `server migrate` |
| `stores/fs/mod.rs`, a path the layout does not name | `server migrate` |

An operator of `server-ha` may have no program `server`: the image `opamp-fleet-server-ha` holds
`/usr/local/bin/server-ha` alone. `server-ha` of 20c32fa3d, with a password in clear in
`[rest.auth.basic_users]`, stops its start with this message, wrapped here:

```text
server.toml: [rest.auth.basic_users] user "admin": is not an Argon2id hash — a password is never
kept in clear; make the entry with `server hash-credential --basic`
```

The review of ticket 05 of `ha-server-apart` found five such places and left them to the human.

After this ticket, each of these messages names a command the program that prints it has. The
simplest form names the command and no program, such as "this program's command `hash-credential
--basic`". It needs no name handed down to `check_basic` and the filesystem stores.

## Acceptance criteria

- [ ] Given `server-ha` and a configuration with a password in clear in `[rest.auth.basic_users]`,
      when it starts, then it exits with status 1, and its message names `hash-credential --basic`
      and not `server hash-credential`.
- [ ] Given `server-ha` and a configuration with `config_dir`, when it starts, then it exits with
      status 1, and its message names `migrate` with its three arguments and not `server migrate`.
- [ ] Given a data directory with a path its layout does not name, an Agent record of another
      version, or a Configuration with a selector, when it is opened, then the message names
      `migrate` and not `server migrate`.
- [ ] Given `server` in each of these cases, when it refuses, then its message names the same
      command.
- [ ] The messages of the shared stores still cite `server-ha`, whose commands they are.
- [ ] `scripts/check-all.sh` is green.

## Read first

- Touches: `crates/fleet-server/src/config.rs`,
  `crates/fleet-server/src/operator_plane/credentials.rs`, `crates/fleet-server/src/stores/fs/`,
  `crates/fleet-server-ha/tests/both_programs.rs`
- [SRV-ha-server-own-crate §4](../../adr/SRV-ha-server-own-crate.md): both programs have the same
  commands.
- The seam: `both_programs.rs` runs both programs and compares what they print. The tests that
  assert the old wording stand beside the messages in `config.rs` and `stores/fs/mod.rs`.

## Blocked by

- None (can start immediately)

## Mode

with the human.
[DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)
caps open unattended work at zero.
