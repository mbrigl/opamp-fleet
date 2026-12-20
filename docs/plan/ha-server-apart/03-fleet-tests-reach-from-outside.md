# Ticket: The fleet's tests on PostgreSQL run from the HA crate, the smaller contexts first

## What to build

The tests of `session`, `placement`, `rollout`, `views` and `delivery` that open a database move to
`fleet-server-ha`, while the adapters still stand in `fleet-server`. This builds the seam the other
moves use: a feature of `fleet-server` that only tests turn on, which exposes the fixtures of the
fleet, the test database and the cases both halves of a contract pair share.

## Acceptance criteria

- [ ] Given the five contexts, when their test modules in `fleet-server` are read, then none opens
      a database, and each test that did stands in `fleet-server-ha` under its name.
- [ ] Given the list of test names and the number of assertions of these modules before and after,
      when they are compared, then none is missing, and the hand-off shows the comparison.
- [ ] Given a PostgreSQL the environment names, when the moved tests run, then each passes and none
      skips.
- [ ] Given the workspace, when the structural test reads the manifests, then the feature is named
      by dev-dependencies alone. A case of the test shows that it fails otherwise.
- [ ] Given the release build of either program, when its features are resolved, then the feature
      is not among them.
- [ ] Given a private item a moved test needs, when it is public by need without a hazard, then it
      is public; when it would expose an invariant of the fleet, then the feature exposes it.

## Read first

- Touches: `crates/fleet-server/src/fleet/`, `crates/fleet-server/src/test_support.rs`,
  `crates/fleet-server/src/domain/agent_store.rs`, `crates/fleet-server/src/trust/enrolment.rs`,
  `crates/fleet-server/src/trust/enrolment_token.rs`, `crates/fleet-server/src/stores/fs/mod.rs`,
  `crates/fleet-server/src/stores/postgres/mod.rs`,
  `crates/fleet-server/src/agent_plane/agent_cases.rs`, `crates/fleet-server-ha/`,
  `crates/fleet-core/tests/dependency_direction.rs`, `scripts/check-store.sh`,
  `scripts/test-check-store.sh`.
- SRV-ha-server-own-crate §9; DEV-ten-crates-drivers-apart §20; SRV-state-stores-contract-pair, its
  *Enforcement* on the contract pair; DEV-tests-nextest-events-chromium.
- `docs/CONVENTIONS.md`, on tests.
- The seam: `crates/fleet-server/src/fleet/fixtures.rs`, which holds what the tests share today.

## Blocked by

- docs/plan/ha-server-apart/01-server-ha-starts.md

## Mode

with the human: what becomes public and what the feature hides is a judgement.
