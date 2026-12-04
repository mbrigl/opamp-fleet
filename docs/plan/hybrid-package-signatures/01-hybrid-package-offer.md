# Ticket: A host with both keys installs a package only when both signatures verify

## What to build

The tracer bullet. An operator makes an ML-DSA-65 key pair with `opamp-fleetctl package keygen
--ml-dsa`, signs one artifact with both keys through the artifact form of `package sign`, and
writes both signatures to an entry through the signature route. A Client whose `supervisor.toml`
names both keys reports the attribute, is offered both signatures, verifies both on the staged
bytes and installs the package; the same holds for its own update. A Client without the ML-DSA key
is offered and installs exactly as today. The Server stores the second signature in both stores.

## Acceptance criteria

- [ ] Given a workspace with `ml-dsa`, when `cargo deny` runs, then it passes and still bans
      `aws-lc-rs` and `aws-lc-sys`.
- [ ] Given `keygen --ml-dsa`, when it runs, then it writes the seed file and prints the hex public
      key, and `sign --ml-dsa-key` over an artifact prints an ML-DSA signature that verifies with
      it.
- [ ] Given `supervisor.toml` with `verification_key_ml_dsa` but no `verification_key`, or with a
      malformed one, when the Client starts, then it fails naming the key.
- [ ] Given a Client with both keys, when it reports its description, then every Agent carries
      `opamp_fleet.package.signature = ed25519+ml-dsa-65`; without the ML-DSA key, none does.
- [ ] Given an entry with both signatures, when an Agent with the attribute is offered it, then
      `DownloadableFile.signature` is the 3 373 bytes, Ed25519 first, and the Client installs it.
- [ ] Given such an offer where either signature fails, when the Client checks the staged bytes,
      then
      it refuses the artifact and reports `InstallFailed` naming which.
- [ ] Given an offer with the Ed25519 signature alone, when a Client with both keys receives it,
      then
      it refuses before downloading and names the ML-DSA key.
- [ ] Given an entry without an ML-DSA signature, when the Server picks candidates for an Agent with
      the attribute, then the entry is none and the fleet view says the ML-DSA signature is missing.
- [ ] Given an Agent without the attribute, when it is offered any entry, then it receives the
      Ed25519 signature alone, and every existing offer and signature test passes unchanged.
- [ ] Given a self-update offer to a Client with both keys, when it checks it, then it requires
      both.
- [ ] Given the filesystem and the PostgreSQL store, when an entry's pair is written and read back,
      then both hold it, and new bytes on the entry remove both.
- [ ] Given a real Client and a real Server with both keys, when a package is rolled out, then it is
      installed (end-to-end).

## Read first

- Touches: `Cargo.toml`, `deny.toml`, `crates/fleet-core/src/package.rs`,
  `crates/fleet-agent/src/packages.rs`, `crates/fleet-agent/src/config.rs`,
  `crates/fleet-agent/src/supervisor/agent/description.rs`, `crates/fleet-agent/src/update/`,
  `crates/fleet-server/src/packages.rs`, `crates/fleet-server/src/fs/packages.rs`,
  `crates/fleet-server/src/postgres/packages.rs`, `crates/fleet-server/src/postgres/schema.rs`,
  `crates/fleet-server/src/api.rs`, `crates/fleet-tools/src/package.rs`,
  `crates/fleet-tools/src/signing.rs`, the OpenAPI description, `docs/manual/client-packages.md`,
  `docs/manual/rollout.md`, `CHANGELOG.md`.
- The record:
  [PKG-signatures-hybrid-ml-dsa §1](../../adr/PKG-signatures-hybrid-ml-dsa.md),
  [PKG-signatures-hybrid-ml-dsa §2](../../adr/PKG-signatures-hybrid-ml-dsa.md),
  [PKG-signatures-hybrid-ml-dsa §3](../../adr/PKG-signatures-hybrid-ml-dsa.md),
  [PKG-signatures-hybrid-ml-dsa §4](../../adr/PKG-signatures-hybrid-ml-dsa.md),
  [PKG-signatures-hybrid-ml-dsa §5](../../adr/PKG-signatures-hybrid-ml-dsa.md),
  [PKG-signatures-hybrid-ml-dsa §6](../../adr/PKG-signatures-hybrid-ml-dsa.md),
  [PKG-signatures-hybrid-ml-dsa §7](../../adr/PKG-signatures-hybrid-ml-dsa.md),
  [PKG-signatures-hybrid-ml-dsa §8](../../adr/PKG-signatures-hybrid-ml-dsa.md),
  [PKG-signatures-hybrid-ml-dsa §10](../../adr/PKG-signatures-hybrid-ml-dsa.md),
  [PKG-signatures-hybrid-ml-dsa §11](../../adr/PKG-signatures-hybrid-ml-dsa.md).
- Golden path: the Ed25519 check `check_signature` of the Client's package module and its offer
  tests; the Server's signature write and its `signature_state`; `package keygen` and the artifact
  form of `package sign`.
- Seam: the Client's offer tests, the Server's candidate and offer tests, the shared store
  contract tests, the existing package end-to-end test.

## Blocked by

- None (can start immediately)

## Mode

with the human — it adds the first post-quantum dependency; whether `ml-dsa` fits the MSRV,
`cargo deny` and the five release targets is the human's to see before more is built on it.
