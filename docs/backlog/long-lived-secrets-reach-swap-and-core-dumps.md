# Long-lived secrets reach swap and core dumps

**Kind:** idea.

**Observed.** No criterion of the [specification](../SPECIFICATION.md) covers secrets in swap or
in core dumps. Two records decide it for the Client alone, each with its exceptions:

- [SEC-client-out-of-core-dumps](../adr/SEC-client-out-of-core-dumps.md) marks the Client's
  processes. On Linux a process is not dumpable, and on Linux and macOS its core limit is zero.
- [SEC-secrets-wiped-client-copies-locked §5](../adr/SEC-secrets-wiped-client-copies-locked.md)
  locks the pages of the bootstrap identity's key, `[packages] archive_key` and the Supervisor
  Endpoint token.

The Client's gaps:

- Its private key is not locked. The Client hands it to `opamp::tls::Identity`, which holds it
  for as long as the Client runs, outside the scope of both records.
- The copies `ring` and rustls keep inside a TLS configuration are neither wiped nor locked
  ([SEC-secrets-wiped-client-copies-locked §4](../adr/SEC-secrets-wiped-client-copies-locked.md)).
- On Windows no mark keeps another process of the Client's account out of its memory. Windows
  Error Reporting's local dumps are out of scope as well. A Managed Process runs as the Client's
  account when no process account is registered.

The Server does nothing:

- `crates/fleet-server/` neither clears the dumpable flag nor sets a core limit, and it locks no
  page.
- [SEC-client-out-of-core-dumps](../adr/SEC-client-out-of-core-dumps.md) names the Server out of
  scope, and
  [SEC-secrets-wiped-client-copies-locked §7](../adr/SEC-secrets-wiped-client-copies-locked.md)
  decides that it locks nothing.
- The Server holds its TLS key, its client-CA and bootstrap-CA keys, and its store credentials
  for as long as it runs.

On 2026-11-30 and 2026-12-01 the human first took, then narrowed, then withdrew a sentence of Q-1
on these secrets. The two records stay the rule.

**Idea.** The human decides later whether a criterion covers these secrets. A criterion for both
ends would need successors of both records. They would lock the Client's private key, cover
Windows, and keep the Server's long-lived secrets out of core dumps, out of reach of its account's
processes, and out of swap.
