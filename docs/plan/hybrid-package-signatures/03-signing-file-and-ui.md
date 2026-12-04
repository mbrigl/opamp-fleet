# Ticket: The operator signs a whole release with both keys and sees both states

## What to build

The operator's release workflow with two keys. `opamp-fleetctl package sign --key … --ml-dsa-key …
--signing-info …` reads a signing file, fills both signatures of every entry and writes
`opamp-fleet-signing-v2`. The Packages tab imports v1 and v2 files and shows each entry's
`signature_state` and `signature_ml_dsa_state`. A Server with `[packages] verification_key_ml_dsa`
checks each ML-DSA signature when it is written and when the store loads, and reports, never
refuses. The fleet view shows which Agents carry the attribute.

## Acceptance criteria

- [ ] Given a v1 signing file and both keys, when `sign --signing-info` runs, then it writes v2 with
      both signatures per entry, each verifying.
- [ ] Given a v1 file and the Ed25519 key alone, when it signs, then it writes v1 exactly as today.
- [ ] Given a v2 file with a malformed `signature_ml_dsa`, when it is read, then nothing is signed
      and the entry is named.
- [ ] Given `server.toml` with a malformed `verification_key_ml_dsa`, when the Server starts, then
      it fails naming the key.
- [ ] Given the key on the Server, when an ML-DSA signature is written or loaded, then the entry
      reports `signature_ml_dsa_state` `valid` or `invalid`, an invalid one stored with a warning;
      without the key, `unchecked`; without a signature, `missing`.
- [ ] Given the Packages tab, when a v2 file is imported, then both signatures are written per entry
      and both states are shown.
- [ ] Given an Agent with the attribute, when the fleet view shows it, then the attribute is
      visible.

## Read first

- Touches: `crates/fleet-tools/src/signing.rs`, `crates/fleet-tools/src/package.rs`,
  `crates/fleet-server/src/config.rs`, `crates/fleet-server/src/packages.rs`,
  `crates/fleet-server/static/index.html`, the OpenAPI description, `docs/manual/server.md`,
  `docs/manual/rollout.md`, `docs/manual/tools.md`, `CHANGELOG.md`.
- The record:
  [PKG-signatures-hybrid-ml-dsa §6](../../adr/PKG-signatures-hybrid-ml-dsa.md),
  [PKG-signatures-hybrid-ml-dsa §10](../../adr/PKG-signatures-hybrid-ml-dsa.md),
  [PKG-signatures-hybrid-ml-dsa §13](../../adr/PKG-signatures-hybrid-ml-dsa.md);
  [PKG-signed-packages-and-delivery §19](../../adr/PKG-signed-packages-and-delivery.md) to
  [PKG-signed-packages-and-delivery §24](../../adr/PKG-signed-packages-and-delivery.md).
- Golden path: the v1 signing file and its import on the Packages tab; the Server's Ed25519
  `signature_state`.
- Seam: the signing-file tests of `opamp-fleetctl`, the Server's signature-state tests.

## Blocked by

- docs/plan/hybrid-package-signatures/01-hybrid-package-offer.md

## Mode

unattended — every piece copies an Ed25519 counterpart that exists, and the criteria decide it.
Stop: if a v1 file signed with the Ed25519 key alone would come out differing from today's, hand
off with a note under `.scratch/`.

## Stopped (2026-12-04)

The session stopped at an existing test. The command line of
`sign --key … --ml-dsa-key … --signing-info …` of
[PKG-signatures-hybrid-ml-dsa §13](../../adr/PKG-signatures-hybrid-ml-dsa.md) needs the
`conflicts_with = "signing_info"` of `--ml-dsa-key` in `crates/fleet-tools/src/package.rs` gone.
Ticket 01 pinned that conflict in `crates/fleet-tools/src/main.rs`: the last assertion of
`keygen_takes_ml_dsa_and_the_artifact_form_of_sign_takes_its_key` expects the two flags together to
be refused. That assertion would have to expect them accepted. The human decides whether it may
change.

Landed on the branch:

- The signing file reads and writes `opamp-fleet-signing-v2`, and `package::run` signs a signing
  file with both keys when it is given the ML-DSA-65 key (criteria 1 and 3). A v1 file signed
  with the Ed25519 key alone comes out byte for byte as before, and a test pins it (criterion 2).
- `[packages] verification_key_ml_dsa` in `server.toml`, and `signature_ml_dsa_state` on every
  entry and floor (criteria 4 and 5).
- The Packages tab imports v1 and v2 and shows both states; the Agents tab marks an Agent with
  the attribute (criteria 6 and 7).
- The manual, the changelog and the OpenAPI text, written for the command line as the decision
  states it.

Open: the two lines above, once the human rules on the assertion.
