# Ticket: A host with both keys keeps a floor only when both signatures verify

## What to build

An operator signs a floor with both keys through `opamp-fleetctl package floor` and writes it with
its ML-DSA signature. The Server serves it on the new Agent-plane route
`GET /v1/package-floors/ml-dsa-65` and keeps serving `GET /v1/package-floors` exactly as today. A
Gateway fetches and serves both. A Client with both keys fetches the new route and keeps a floor
only when both verify, writing the kept file in today's format.

## Acceptance criteria

- [ ] Given `package floor` with both keys, when it signs, then it prints both signatures over the
      floor statement.
- [ ] Given `PUT /api/v1/package-floors/{agent_type}` with `signature_ml_dsa`, when it is written,
      then both stores hold it and `GET /api/v1/package-floors` lists it with its state.
- [ ] Given floors with and without an ML-DSA signature, when `GET /v1/package-floors` is asked,
      then the body is byte for byte what it is today.
- [ ] Given the same floors, when `GET /v1/package-floors/ml-dsa-65` is asked, then it maps each
      type with both signatures to `version`, `signature` and `signature_ml_dsa` and leaves the
      others out, behind the same admission.
- [ ] Given a Gateway, when a host behind it asks either route, then it answers what it last
      fetched for that route.
- [ ] Given a Client with both keys, when a fetched floor's pair verifies, then it is kept, and
      when either fails, it is not.
- [ ] Given a kept file written by a Client with both keys, when a Client of the release before
      reads it, then it parses.
- [ ] Given a Client without the ML-DSA key, when it fetches floors, then it asks the old route and
      every existing floor test passes unchanged.

## Read first

- Touches: `crates/fleet-agent/src/floors.rs`, `crates/fleet-agent/src/gateway/floors.rs`,
  `crates/fleet-server/src/floors.rs`, `crates/fleet-server/src/fs/floors.rs`,
  `crates/fleet-server/src/postgres/floors.rs`, `crates/fleet-server/src/postgres/schema.rs`,
  `crates/fleet-server/src/transport.rs`, `crates/fleet-server/src/api.rs`,
  `crates/fleet-tools/src/package.rs`, the OpenAPI description, `docs/manual/rollout.md`,
  `docs/manual/client-gateway.md`, `CHANGELOG.md`.
- The record:
  [PKG-signatures-hybrid-ml-dsa §3](../../adr/PKG-signatures-hybrid-ml-dsa.md),
  [PKG-signatures-hybrid-ml-dsa §9](../../adr/PKG-signatures-hybrid-ml-dsa.md),
  [PKG-signatures-hybrid-ml-dsa §12](../../adr/PKG-signatures-hybrid-ml-dsa.md);
  [PKG-versions-high-water-mark-floor §14](../../adr/PKG-versions-high-water-mark-floor.md) to
  [PKG-versions-high-water-mark-floor §17](../../adr/PKG-versions-high-water-mark-floor.md).
- Golden path: the existing floor route, the Gateway's relay of it, and `FloorFile`'s fetch.
- Seam: the floor tests of the Client, the Gateway and the Server's transport, the shared store
  contract tests.

## Blocked by

- docs/plan/hybrid-package-signatures/01-hybrid-package-offer.md

## Mode

unattended — the pair check, the key and the store pattern exist after ticket 01; this copies them
onto the floors. The criteria above decide it. Stop: if an existing floor test has to change, or
the old route's body would differ by a byte, hand off with a note under `.scratch/` instead of
adapting the test.
