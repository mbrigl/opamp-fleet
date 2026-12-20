# Spec: The Server on files and the HA Server are two programs

## Problem

An operator who wants one simple Server gets a program that also carries a PostgreSQL client, an S3
client, leases, notifications between instances and a schema with its migrations. An advisory
against any of them concerns that operator, though their Server calls none of it. A developer who
changes the simple Server reads all of it on the way.

## Solution

The project releases two programs. `server` keeps its state under its data directory and nowhere
else. `server-ha` does everything `server` does, and adds PostgreSQL, S3 and several instances.
Both read the same configuration and serve the same API and UI.

An operator on files changes nothing. An operator on PostgreSQL or S3 exchanges the program or the
image and keeps data and configuration. An operator who starts `server` on a shared store gets an
error that names the key and `server-ha`.

## Existing behaviour

- One program serves every store, and the configuration chooses. The suites of the Server pin it:
  those on files run everywhere, those on PostgreSQL and S3 where a store is named, in CI always.
- The REST API, the OpAMP exchange, the audit entries, the files of the data directory, the schema
  and the objects in the bucket stay as they are.
- Today's refusals of keys beside the filesystem store stay. Their messages gain the name of the
  other program.
- Nothing is migrated. Each program starts on the data the one program of today wrote.
- The support for shared stores leaves `server` in one step, after `server-ha` ships and before the
  code moves. A removal store by store would leave a program that half supports them. So the two
  moves of the adapters change no behaviour, and a failure in them is a mistake of the move.

## Goals served

- G-19, G-20

## User stories

1. As an operator of a small fleet, I want a Server without a database or an object store client,
   so that an advisory against one does not concern me.
2. As an operator on files, I want to update without a change, so that the split costs me nothing.
3. As an operator on PostgreSQL or S3, I want to exchange the program alone, so that my data and my
   configuration stay.
4. As an operator who starts the wrong program, I want an error that names the key and the right
   program, so that I never serve a fleet with an empty revocation list.
5. As an operator of `server-ha`, I want an image, an SBOM and an attestation of its own, so that I
   check it as I check the Server's today.
6. As an operator who grows, I want `server-ha` to start on my data directory, so that I can change
   the program first and the store later.
7. As a developer, I want the compiler to keep the planes and the core from PostgreSQL and S3, so
   that the boundary needs no reviewer.

## Implementation decisions

- The start of the Server, from the parsed configuration to the last plane's end, becomes code of
  the Server's library. Each program is a thin entry that hands it the stores it can open. What an
  instance under a lease adds to the start goes through the same hand-over: the lease itself, what
  follows it, and the order of the shutdown.
- The HA crate depends on the Server's crate, and no crate depends on the HA crate.
- The one parse of the configuration and its checks stay in the Server's crate. The simple program
  searches the merged document for the shared stores before it is read into sections.
- The branches on a shared store inside the fleet stay where they are.
- What every Server uses of the module that holds the lease stays in the Server's crate: serving
  the planes, retrying a restart.
- Items become public where the second crate needs them. Test helpers and invariants of the fleet
  are exposed by a feature that only tests turn on.
- Modules move whole and keep their names, so that the history follows them.
- The tickets land on one branch and reach `main` in one pull request. Each ticket is green on its
  own.

## Testing decisions

- The structural test of the workspace is the seam for the boundary: who depends on whom, which
  drivers the simple Server reaches, the roles of the modules, the programs with the post-quantum
  feature.
- The real programs are the seam for what an operator sees: the refusals, the start on one data
  directory in turn, the commands. The test of one Server per data directory is the prior art.
- The suites against PostgreSQL and S3 move and keep their assertions. Each ticket that moves tests
  compares the list of test names and the number of assertions before and after, and puts the
  comparison into the hand-off.
- The tests of the fleet on PostgreSQL move before the adapters do, while both still compile on
  either side. So a lost test shows apart from the move of the code.
- A moved suite runs against the real stores before its ticket closes: PostgreSQL locally, S3 in CI
  or locally where one is named.

## Out of scope

- A port for the ownership of Agents that takes the shared store out of the fleet.
- A standby for a Server on files.
- Another database or object store.
- A change to the schema, the API, the UI or a key of the configuration.
- The OpAMP baseline 0.21.0, which follows this work.

## ADR impact

SRV-ha-server-own-crate decides all of this, and its clause 10 lists the clauses of the other ADRs
it narrows or extends. No new ADR is needed. The latitude of that ADR covers the modules of the new
crate, the form of the hand-over and the number of changes.

The other ADRs that bind the paths: SRV-stores-only-behind-ports, SRV-state-stores-contract-pair,
SRV-server-grouped-and-ranked, SRV-one-server-per-data-dir, SRV-peer-is-host-or-certificate,
SRV-configuration-toml-and-environment, SEC-audit-records-chained, SEC-post-quantum-hybrid,
SEC-client-secrets-kept-close, DEV-ten-crates-drivers-apart, DEV-tests-nextest-events-chromium,
OPS-releases-glibc-floor-installers, OPS-actions-pinned-by-sha and NUC-checks-are-bash. The next
normalization takes the moved paths into them.
