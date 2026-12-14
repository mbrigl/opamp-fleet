# A comment of the Agent page cites "clause 9" of no named ADR

**Kind:** defect.

**Observed.** `crates/fleet-server/src/stores/postgres/agent_page.rs` documents
`arrived_over_alone` as "the read the Server makes of the Agents behind a Gateway (clause 9)". The
nearest ADR it names is another one. The clause meant is
[API-lists-paged-by-cursor §9](../adr/API-lists-paged-by-cursor.md), the Server's own filter on
the Host an Agent arrived over.

**Idea.** The comment names `API-lists-paged-by-cursor §9`.
