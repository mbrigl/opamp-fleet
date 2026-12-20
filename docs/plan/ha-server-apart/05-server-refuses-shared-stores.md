# Ticket: `server` refuses a shared store and names `server-ha`

## What to build

The one change an operator sees. `server` stops at once on PostgreSQL or S3 and names the key and
`server-ha`. The manual, the configuration's comments and the changelog say who changes the program
and how.

## Acceptance criteria

- [ ] Given `[database] store = "postgres"`, any `[database.postgres]`, `[blobs] store = "s3"` or
      any `[blobs.s3]`, from the file or the environment, complete or not, when `server` starts,
      then it exits non-zero, and the message names the key and `server-ha`.
- [ ] Given such a configuration, when `server` fails, then it has created no data directory, read
      no key file and opened no listener.
- [ ] Given `lease_renew_secs`, `lease_secs`, `presence_interval_secs`, `pool_size`, `[audit]
      retain_days`, or a `planes` with one plane beside the filesystem store, when `server` starts,
      then it refuses as today, and the message also names `server-ha`.
- [ ] Given `migrate-to-postgres`, `blobs-to-s3` or `audit-verify --config` on a shared store, when
      `server` runs it, then it fails and names `server-ha`.
- [ ] Given the same configurations and commands, when `server-ha` runs, then it does what `server`
      did before, and its messages name no other program.
- [ ] Given the suites that run the real program on PostgreSQL or S3, the one of the image and the
      one of G-20 among them, when they run, then they run `server-ha` with their assertions
      unchanged.
- [ ] Given an operator on PostgreSQL or S3, when they read the changelog and the upgrade manual,
      then they find the new image, that data and configuration stay, and the error they see
      otherwise.
- [ ] Given the section "In a container" of `docs/manual/server.md`, when an operator reads it, then
      it names both images, each with its entrypoint and its SBOM, and which one PostgreSQL or S3
      takes.

## Read first

- Touches: `crates/fleet-server/src/config.rs`, `crates/fleet-server/src/main.rs`,
  `crates/fleet-server/tests/stateless_instance.rs`, `crates/fleet-server/tests/g20.rs`,
  `crates/fleet-server/tests/migrate_cli.rs`, `crates/fleet-server/tests/data_dir_lock.rs`,
  `crates/fleet-server-ha/`, `scripts/check-store.sh`, `scripts/check-g20.sh`,
  `.github/workflows/checks.yml`, `.github/workflows/g20.yml`, `config/server.toml`,
  `docs/manual/server.md`, `docs/manual/upgrade.md`, `docs/manual/tools.md`, `README.md`,
  `observability/README.md`, `docs/GLOSSARY.md`, `CHANGELOG.md`.
- SRV-ha-server-own-crate §5 and §8; SRV-configuration-toml-and-environment;
  SEC-audit-records-chained §8; SRV-one-server-per-data-dir §5 and its *Enforcement*.
- The refusal comes before the configuration is read into its sections, but `program::load_config`
  does not know its program, and `Program::open` runs after the TLS files are read and the data
  directory is locked. So `load_config` and its callers have to be handed what a program refuses.
  A `Command` that only refuses must not appear in the usage.
- The golden path: how `config_dir` and `packages_dir` are refused today, by name.
- The seam: the real programs, as in `crates/fleet-server/tests/data_dir_lock.rs`.

## Blocked by

- docs/plan/ha-server-apart/02-server-ha-ships.md

## Mode

with the human: the messages and the upgrade text are what operators read.
