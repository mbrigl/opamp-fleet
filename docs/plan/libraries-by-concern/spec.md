# Spec: The libraries stand on their own

## Problem

A developer who wants to use one of the workspace's libraries in another project cannot take it
as it stands. Its rustdoc cites this project's decision record and names its configuration files.
Its failures come back as strings that a caller can only print, not match on. One library still
opens a key file. Two re-export a dependency's type, so their interface moves when that
dependency moves. The file operations that follow no link and the package archive live in a
crate cut by who uses them, not by what they do, so no other project can depend on them alone.
Several checks are written more than once across the programs, and each copy can drift.

## Solution

Each of the five `hivevm-` libraries reads as a library of its own: its documentation speaks of
what it does and names nothing of this project, its errors are typed and matchable, it opens no
file, and it re-exports no dependency. `fleet-util` is gone. Its file operations are
`hivevm-nofollow`, its archive is `hivevm-archive`, its PKCS#12 helper joins the codec in
`hivevm-pki`, and what is this project's moves into `fleet-core`. One Ed25519 check, one source
of the ML-DSA-65 lengths and one private-directory creation serve every program. Tests hold each
of these rules, so they stay held.

A user of the programs sees no difference: every message the Server, the Client and the operator
tool print reads as before.

## Existing behaviour

- The five libraries build, lint and dry-run publish today. Their behaviour is pinned by their own
  tests and by the application suites, which the Enforcement of DEV-ten-crates-drivers-apart lists.
  None of that behaviour changes.
- Every public fallible function of `hivevm-tls`, `hivevm-pki`, `hivevm-transport` and
  `hivevm-opamp-connect` that returns a string error changes its signature. The callers in the
  programs map the new variants back to the wording they print today. The tests that pin those
  messages stay unchanged and decide that the wording held.
- The structural test of the workspace already decides the direction of the dependencies and the
  neutral code of three libraries. Its rules for the neutral surface, the error types, the
  re-exports, the list of libraries and the versions are stated as "will" and are written here.
- The rule of who shares an item, held by the test of `fleet-util`, goes with that crate.
- The packers of the operator tool and the unpackers of the Client keep their formats. The
  round-trip tests between them carry over.
- The constants of the bootstrap file — its name, its bounds, its password lengths, its
  iterations — are this project's and stay in `fleet-core`. Only the codec moves.

## Goals served

- Q-8

## User stories

1. As a developer of another project, I want a `hivevm-` library's rustdoc to explain what it does
   without this project's record, so that I can use it without reading this repository.
2. As a developer of another project, I want each library's errors as enums I can match, so that
   I can react to a failure rather than only print it.
3. As a developer of another project, I want a library that opens no file of its own, so that I
   decide where key material comes from.
4. As a developer of another project, I want a library's interface to name its dependencies'
   types only in signatures, so that a dependency's release does not silently change the
   library's surface.
5. As a developer of another project, I want the file operations that follow no link as a crate of
   their own, so that I can depend on them without an archive library.
6. As a developer of another project, I want the package archive as a crate of its own, its
   packers behind a feature, so that an unpacker does not link the packers.
7. As a maintainer of this project, I want one Ed25519 check, one source of the ML-DSA-65 lengths
   and one private-directory creation, so that a fix lands once.
8. As a maintainer, I want a test to fail when a library's documentation cites the record, returns
   a string error or re-exports a dependency, so that the libraries stay neutral without review
   remembering it.
9. As an operator, I want every message the programs print to read as before, so that my
   runbooks and alerts keep matching.

## Implementation decisions

- Each library gets error enums deriving `thiserror::Error`, one per crate or per module as the
  library's shape suggests. A dependency's error rides as a `#[source]`. The program that calls
  maps each variant to the wording it prints today.
- A doc comment that cites an ADR or a clause keeps its sentence in neutral words. The citation
  moves to a `//` comment beside the item, so that the record still reaches the code. A doc
  comment that names a configuration file or key of this project, or the roles as this project's,
  is reworded.
- `hivevm-pki` gains the one Ed25519 check over a raw public key and the authoritative ML-DSA-65
  lengths. `fleet-core` and the programs use them. `hivevm-tls` keeps its own copy of the lengths,
  because it names `hivevm-pki` only behind `post-quantum`. A test that builds with that feature
  holds both copies equal.
- The reading of a key file leaves `hivevm-pki`. Each program reads the file and hands the bytes
  to the library.
- `hivevm-pki` gains a `pkcs12` feature with the PKCS#12 codec of `fleet-core` and `pem_block`.
  The bootstrap file's rules stay in `fleet-core`.
- `hivevm-transport` and `hivevm-opamp-connect` drop their re-exports of `tokio_tungstenite`'s
  connector and `zeroize`'s buffer. Each caller names the dependency itself.
- `hivevm-nofollow` takes the file operations that follow no link and the one private-directory
  creation, which replaces the three copies in the programs.
- `hivevm-archive` takes the unpackers and the tree links, and behind `pack` the packers of the
  operator tool. Its messages name no configuration key of this project. Only the operator tool
  turns `pack` on.
- `fleet-core` takes the reading of a password file and the bootstrap identity. `fleet-util` and
  its who-shares test are deleted.
- Both new crates take the workspace's version, publish, forbid unsafe code where they can, and
  join the lint, deny and dry-run publish lists like the five.
- The tickets land on one branch and reach `main` in one pull request (the human, 2026-12-12).

## Testing decisions

- The structural test of the workspace is the seam for the rules: the neutral surface, the error
  types, the re-exports, the list of libraries and the versions. The first ticket writes the tests
  over a list of the libraries already done; each later ticket adds its crates to that list, and
  the last one leaves no list.
- The libraries' own tests and the application suites are the seam for behaviour. They must stay
  green without a changed expectation, except where a test named a moved path or type.
- A test that pins a program's printed message stays as it is and decides that the wording held.
- The equality of the two ML-DSA-65 length copies is a test in `hivevm-tls` under `post-quantum`.
- The Ed25519 check is tested in `hivevm-pki` against a known key, message and signature, and
  against a flipped bit.

## Out of scope

- Taking `version` and its build script out of `fleet-core` (the human, 2026-12-12: later).
- Further libraries: the PKCS#11 pool, the token bucket, the audit chain, the blob store, the OS
  service, the process runner, and the others the analysis named.
- The layering of the Agent and the ADR that decides it.
- Publishing to `crates.io`, a release routine for the libraries, and a SemVer check.
- Moving `reqwest` out of `hivevm-tls`.
- The atomic replace the Server's file store writes a second time, and its HTTPS clients built by
  hand.

## ADR impact

DEV-ten-crates-drivers-apart §11, §16, §17, §24, §26, §27 and §31 decide all of this; the work
carries out what its Context lists under "Where the code stands". No new ADR is needed. Once the
last ticket lands, that Context paragraph and the Enforcement's "will" no longer describe the
code; changing them edits an accepted ADR and needs the human's instruction.

The other ADRs that bind the paths: DEV-post-quantum-in-tls-pki (the ML-DSA lengths and the
`post-quantum` gates), SEC-secrets-wiped-client-copies-locked (the zeroizing buffer a caller now
names itself), SEC-bootstrap-certificates-and-enrolment (the bootstrap file's codec and rules),
SEC-agent-plane-ml-dsa-chains, SEC-key-exchange-hybrid-ml-kem, SEC-suites-prefer-256-bit-keys,
SEC-tls13-bounded-input-capped-waits, DEV-timed-waits-need-reasons, OPS-operator-program-fleetctl,
DEV-ports-and-adapters, SRV-fleet-contexts-call-by-rank and SRV-server-grouped-by-concern. None of
their decisions moves.
