# Spec: the contract and the release library, each a crate of its own

This is step 1 of
[DEV-client-server-own-repositories §17](../../adr/DEV-client-server-own-repositories.md).

## Problem

- The maintainer wants the Client and the highly available Server in projects of their own. What the
  two ends must read alike lies in a crate that also holds what they need not agree on. Some of it
  is written twice, once in each end.
- A Client in use drops the package floors as a whole once a newer Server adds one field to them. It
  logs a warning and goes on with the floors it holds, so a raised floor no longer reaches it. With
  ends released apart, that becomes the ordinary case.
- Whoever writes an end in another language, or another release of one, has nothing to test against.
- A program built outside this workspace cannot stamp its own version.

## Solution

- `fleet-protocol` states the contract once, with a fixed example of each part that a program in any
  language can read.
- `hivevm-release` holds the version grammar, the platform names and the stamping of a version, free
  of this project.
- The Client, the Servers and the operator tool take both from there.
- An operator sees two changes. A Client goes on taking raised floors when its Server serves them
  with a field it does not know. The Packages tab refuses a signing file with a field it does not
  know, as `opamp-fleetctl` already does.

## Existing behaviour

- Everything on the wire stays byte for byte: the floors, the download route, the tokens, the
  statements, the proofs, the revocation list and the signing files. A bootstrap file keeps its
  format; its salt differs in each. The tests of both ends pin most of it. Each ticket adds the
  fixed example before it moves the code, so that the example is proven against the old code.
- The version each program states stays the same string. The tests of `--version` pin it.
- What an operator reads in a message stays, but for the two changes above. The tests of both ends
  and of the operator tool pin the messages.
- The Client's kept file of floors stays strict and keeps its format. It is no part of the contract.
- **For the human to decide before ticket 01 starts.** Accepted ADRs link to files this step moves
  and name tests in them. Ten links and eleven names break, and a check fails on each.
- The rule on accepted ADRs,
  [NUC-decisions-are-proposed-then-accepted §6](../../adr/NUC-decisions-are-proposed-then-accepted.md)
  lets nobody rewrite one and does not speak of a moved path. The move of the highly
  available Server's stores on 2026-12-20 repointed the paths in the ADRs.
- This plan assumes the same again: a ticket changes a moved path and its link in an accepted ADR,
  and no other word. The alternatives are a normalization before this step, or a change to `nuc` and
  to the check of named tests. Without a decision no ticket starts.
- Nothing stored has to be migrated.

## Goals served

- Q-8 (the building blocks are libraries of their own).
- G-8 (a new process type is a new Plugin), as the ground the Client's builder stands on.

## User stories

1. As the maintainer, I want the contract in one small crate, so that the Client can leave this
   repository without the Server.
2. As an operator, I want a floor I raise to reach an older Client from a newer Server, so that a
   downgrade stays refused while I update the fleet.
3. As an operator, I want the Packages tab to refuse a signing file it does not fully understand, so
   that no signature is written on a guess.
4. As an author of another end, I want a fixed example of each statement, body, token, file and
   proof, so that I can test mine without this project's code.
5. As an author of a Plugin, I want the version grammar in a general library, so that my Plugin
   needs nothing of this project for it.
6. As a contributor, I want a test to fail when an end writes a part of the contract itself, so that
   it does not stand twice again.

## Implementation decisions

- The release library comes first, since the contract's crate may name it.
- The floors are the first slice of the contract. They are defined twice today, are small, and touch
  the Server, the Client and the Gateway.
- After them come the other items defined twice, then what only moves.
- A ticket moves an item, its tests and its callers together, and leaves no re-export behind.
- A function of the two crates that can fail returns an error type of its crate. Each program maps
  it to the words it prints today.
- The served floors and the Client's kept floors become two types. The first ignores an unknown
  field, and the second refuses one.
- What both ends check of an enrolment token's form becomes one function. The Server goes on
  checking the lengths beyond it.
- `fleet-protocol` starts at version `0.1.0` and may be published. This step publishes nothing.
- One table names what only the contract's crate may spell, and each ticket adds its rows.
- The shared crate of today stays for the generic items, `pki status` and the baked version. The
  next step takes them out and deletes it.

## Testing decisions

- The seams are the ones that exist: the Server's and the Client's tests over the network, the
  tool's command tests, and the browser tests of the bundled UI.
- The contract's crate tests each item against its fixed example, in both directions where both a
  writer and a reader exist.
- The structural test that reads the sources decides what a crate may name and what only the
  contract's crate may spell.
- The stamping is tested on git repositories that the test makes.

## Out of scope

- The generic items of today's shared crate, `pki status`, and the deletion of that crate (step 2).
- A build script in each program for its version, which lands before step 2 is done
  ([OPS-each-program-stamps-its-version §15](../../adr/OPS-each-program-stamps-its-version.md)).
- Publishing to a registry (step 3), and any new repository.
- The conformance suite and the reference Server (step 8).
- A change of what any end sends.

## ADR impact

- [DEV-client-server-own-repositories](../../adr/DEV-client-server-own-repositories.md) and
  [OPS-each-program-stamps-its-version](../../adr/OPS-each-program-stamps-its-version.md) decide
  this work. Each ticket also reads the ADRs that name the old path of what it moves.
- No new ADR before this step. Step 2 waits for a successor of
  [DEV-shared-communication-libraries §11](../../adr/DEV-shared-communication-libraries.md).
