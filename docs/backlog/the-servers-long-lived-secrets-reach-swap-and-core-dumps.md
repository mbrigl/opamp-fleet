# The Server's long-lived secrets reach swap and core dumps

**Kind:** defect.

**Observed.** On 2026-11-30 the human added a sentence to Q-1 of the
[specification](../SPECIFICATION.md):

> Neither end keeps a long-lived secret where another process of its account, a core dump, or
> swap reads it.

Both ends are the Server and the Client. Only the Client holds to it.

- [SEC-client-out-of-core-dumps](../adr/SEC-client-out-of-core-dumps.md) marks the Client's
  processes alone. It names the Server and the operator tool out of scope.
- [SEC-secrets-wiped-client-copies-locked §7](../adr/SEC-secrets-wiped-client-copies-locked.md)
  decides that the Server and the operator tool lock nothing.
- `crates/fleet-server/` neither clears the dumpable flag nor sets a core limit, and it locks no
  page. The Server holds its TLS key, its client-CA and bootstrap-CA keys, and its store
  credentials for as long as it runs.

The specification wins over an ADR
([NUC-decisions-are-proposed-then-accepted §7](../adr/NUC-decisions-are-proposed-then-accepted.md)).
So the two records now conflict with Q-1 for the Server end.

**Idea.** The human decides later. Two directions are open:

- supersede both records, so the Server keeps its long-lived secrets out of core dumps, out of
  reach of its account's processes, and out of swap;
- or narrow the sentence to the Client, which changes the specification again.

The first needs successors of both records. The operator tool is no end of the protocol, so the
sentence does not reach it.
