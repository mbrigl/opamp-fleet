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

- The record: OPS-operator-program-fleetctl, PKG-signed-packages-and-delivery and
  PKG-versions-high-water-mark-floor still name the module paths `fleet_core::…` of what moved
  to `fleet-protocol`; the spec let a ticket change a moved file's path and link alone. The
  hand-offs of #392, #394, #395 and #396 each left them, and #396 reverted its own change of
  them.
- The record: SEC-client-secrets-kept-close lists the manifests that take `zeroize` and not
  `crates/fleet-protocol/`, which holds an enrolment token since #392 and a bootstrap file's key
  since #396; the review of #396 confirmed the gap.
- A check: each program claims the same library errors in its own `leaves_cause`, so a library
  error added in `fleet-protocol` takes three edits. The review of #395 found the Client mapping
  one by hand, and #396 added the same three claims in three files. The static claim check also
  keeps an arm in `fleet_core::error` that no program meets at run time (review of #396).
- The specification: Q-8 lists the protocol, the transport, TLS, certificates and the file and
  archive handling as libraries of their own, not the version grammar and the platform names
  `hivevm-release` holds since #388. A change of its text is the human's.
