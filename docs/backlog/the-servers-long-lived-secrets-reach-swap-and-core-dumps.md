# The Server's long-lived secrets reach swap and core dumps

**Kind:** idea.

**Observed.** On 2026-11-30 the human added a sentence to Q-1 of the
[specification](../SPECIFICATION.md). It said that neither end keeps a long-lived secret where
another process of its account, a core dump, or swap reads it. Only the Client held to it.

- [SEC-client-out-of-core-dumps](../adr/SEC-client-out-of-core-dumps.md) marks the Client's
  processes alone. It names the Server and the operator tool out of scope.
- [SEC-secrets-wiped-client-copies-locked §7](../adr/SEC-secrets-wiped-client-copies-locked.md)
  decides that the Server and the operator tool lock nothing.
- `crates/fleet-server/` neither clears the dumpable flag nor sets a core limit, and it locks no
  page. The Server holds its TLS key, its client-CA and bootstrap-CA keys, and its store
  credentials for as long as it runs.

On 2026-12-01 the human narrowed the sentence to the Client:

> The Client keeps no long-lived secret where another process of its account, a core dump, or
> swap reads it.

So the two records no longer conflict with Q-1. The Server's secrets still reach swap and core
dumps.

**Idea.** Bringing the Server under Q-1 is a decision the human makes later. It would change the
specification again and need successors of both records. The successors would keep the Server's
long-lived secrets out of core dumps, out of reach of its account's processes, and out of swap.
