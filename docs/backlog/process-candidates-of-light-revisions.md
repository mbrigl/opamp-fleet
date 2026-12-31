# Process candidates of light design revisions

**Kind:** process.

**Observed.** A light design revision files a ticket only for a finding that prevents a defect of
the product
([DEV-design-revisions-mostly-light §1](../adr/DEV-design-revisions-mostly-light.md)).
Each finding about a check, a convention, a script, CI, or the record goes here as one line, with
its evidence and the date of the revision that found it.

The deep revision of 2026-12-27 took up each line before it; the criterion of the audit record,
the one it left, is Q-9 of the normalization that followed it.

Open, from the revision of 2026-12-31 that closes `fleet-protocol-and-release`:

- The record: OPS-operator-program-fleetctl and the two PKG- records still name module paths of
  what moved: `fleet_core::package::statement` and `floor_statement`, left by #395, and
  `fleet_core::identity::pkcs12` and `pkcs12::file`, left by #396, which reverted its own change
  of them (3cf853b6); PKG-versions-high-water-mark-floor names `fleet_core::version::parse`,
  moved to `hivevm-release` by #388. The spec let a ticket change a moved file's path and link
  alone.
- The record: SEC-client-secrets-kept-close lists the manifests that take `zeroize` and not
  `crates/fleet-protocol/`, which holds an enrolment token since #392 and a bootstrap file's key
  since #396 (hand-off of #396, *Doubts*); the comment over `zeroize` in
  `crates/fleet-core/Cargo.toml` still names the bootstrap identity's key, which left with #396.
- A check: each program claims the same library errors in its own `leaves_cause`, so a library
  error added in `fleet-protocol` takes three edits. The review of #395 found the Client mapping
  one by hand, and #396 added the same claims in three files.
- A check: the static claim check keeps an arm for `hivevm_pki::pkcs12::OpenError` in
  `fleet_core::error` that no program meets at run time (review of #396, round 1).
- A check: the PEM guard in `fleet-server`'s `trust::ca` reads the tests of `fleet-protocol/src`,
  `fleet-core/src` and others, and only the full gate meets it. Ticket 07's examples commit
  4cd0d5c7 was red alone (hand-off c88d305b), and ticket 08's first gate run on d0cd7be5 was red
  (hand-off ec51a453).
- The specification: Q-8 lists the protocol, the transport, TLS, certificates and the file and
  archive handling as libraries of their own, not the version grammar and the platform names
  `hivevm-release` holds since #388. A change of its text is the human's.
