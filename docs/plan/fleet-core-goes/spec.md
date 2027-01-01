# Spec: the generic items leave the shared crate, and the shared crate goes

This is step 2 of
[DEV-client-server-own-repositories §17](../../adr/DEV-client-server-own-repositories.md).

## Problem

- The maintainer wants the Client and the highly available Server in projects of their own. Both
  still link one crate of this project, the shared crate. It holds generic items that belong in
  the general libraries: the token buckets, the PKCS#11 token, the password file and the rule of a
  certificate's end. It holds what each program should hold itself: its version, the link of its
  audit chain, the printing of a library's error, and the words of an archive it cannot open.
- A program built outside this workspace cannot take those generic items from a registry, since
  they stand in a crate named for this project.
- The line `pki status` prints is read by the operator and by scripts, and no fixed example states
  it.

## Solution

- The token buckets go to the transport library, and the password file to the file library. The
  PKCS#11 token and the rule of a certificate's end go to the certificate library.
- The line `pki status` prints goes to the contract, with a fixed example.
- Each program stamps its own version, and holds its audit chain's link, its printer of a
  library's error and the words of an archive it cannot open.
- The structural tests move to the contract's crate, and the shared crate is deleted.
- An operator sees no change.

## Existing behaviour

- Everything an end sends or writes stays byte for byte: the audit records and their chains, the
  version each program states, and the line and exit code of `pki status`. The tests of both ends
  and of the operator tool pin most of it. A ticket that moves an item adds a pin first where none
  holds the words.
- An audit record a program wrote before this step verifies after it, and the reverse. The tests of
  `audit verify` on both ends pin it.
- What an operator reads in a message stays. Where a moved function returned a string, its library
  returns an error type of its own, and each program words it as today.
- Accepted ADRs link to files this step moves and name tests in them. As in step 1, a ticket
  changes the path and the link of a moved file in an accepted ADR, and no other word there.
- Nothing stored has to be migrated.

## Goals served

- Q-8 (the building blocks are libraries of their own).

## User stories

1. As the maintainer, I want no crate of this project between the Client and the general libraries,
   so that the Client can leave this repository with the libraries alone.
2. As an author of another program, I want the token buckets, the PKCS#11 token, the password file
   and a certificate's end in general libraries, so that I take them without this project.
3. As an author of another end, I want a fixed example of the line `pki status` prints, so that my
   script reads it as the programs write it.
4. As an operator, I want every message, exit code and version string as before, so that my scripts
   and my audit records keep working.
5. As a contributor, I want the structural tests to keep running after the shared crate is gone, so
   that no rule they hold is lost.

## Implementation decisions
- The order of the map in DEV-client-server-own-repositories §10 holds:
- The order of the map in clause 10 of DEV-client-server-own-repositories holds:
  - the token buckets go to the transport library without a feature
    (DEV-communication-libraries-count-senders §11);
  - the PKCS#11 token goes to the certificate library behind its `pkcs11` feature;
  - the password file goes to the file library;
  - the rule of a certificate's end goes to the certificate library behind an `ending` feature;
  - the line `pki status` prints goes to the contract's crate;
  - the link of the audit chain goes to the Client and to the full Server, each its own;
  - the printer of a library's error goes to each program.
- The words of an archive the Client and the operator tool cannot open go to each of the two. The
  human decided so on 2027-01-01: they are no contract and not generic.
- Each program has a build script that stamps its version through the release library's stamp
  (OPS-each-program-stamps-its-version §15), and the shared crate's build script goes.
- The structural tests move to the contract's crate, as clause 10 maps them. The human chose that
  on 2027-01-01 over a test crate of their own, which clause 2 does not list. Their split by
  repository comes with steps 4 and 5.
- A function that moves into a library and returned a string returns an error type of that
  library (DEV-client-server-own-repositories §11). Each program claims it where it prints it.
- A ticket moves an item, its tests and its callers together, and leaves no re-export behind.
- The line `pki status` prints reads no clock: the program hands in the time, so the contract's
  crate still reads none.

## Testing decisions

- The seams are the ones that exist: the Server's and the Client's tests over the network, the
  tool's command tests, and `audit verify` on both ends.
- The contract's crate tests the line of `pki status` against its fixed example, and its examples
  test names it an item.
- The structural test that reads the sources decides that no crate names the shared crate, and
  that it is gone.
- The version flags are pinned by their tests at each program, the highly available Server's
  included.

## Out of scope

- The libraries going to the registry (step 3), and any new repository (steps 4 and 5).
- The split of the structural tests by repository (steps 4 and 5).
- The record's module paths and the manifests that take `zeroize`, which lines of the process
  backlog name.
- A change of what any end sends.

## ADR impact

- [DEV-client-server-own-repositories](../../adr/DEV-client-server-own-repositories.md),
  [DEV-communication-libraries-count-senders](../../adr/DEV-communication-libraries-count-senders.md)
  and
  [OPS-each-program-stamps-its-version](../../adr/OPS-each-program-stamps-its-version.md) decide
  this work. Each ticket also reads the ADRs that name the old path of what it moves.
- No new ADR. Step 3 waits for nothing this step decides.
