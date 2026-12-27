# Process candidates of light design revisions

**Kind:** process.

**Observed.** A light design revision files a ticket only for a finding that prevents a defect of
the product
([DEV-design-revisions-mostly-light §1](../adr/DEV-design-revisions-mostly-light.md)).
Each finding about a check, a convention, a script, CI, or the record goes here as one line, with
its evidence and the date of the revision that found it.

The deep revision of 2026-12-27 took up each line before it but one: the criterion of the
audit record goes to the normalization that follows it, which restates the specification. Open:

- 2026-12-26, record: no criterion of `docs/SPECIFICATION.md` names what the audit records give an
  operator. Spec `backlog-2026-12-22` claims Q-1 for them, and SEC-audit-records-chained decides
  23 clauses on them; of the tests that cite it, five cite Q-2 and one cites Q-6. A goal such as
  "Q-9 — A security decision leaves a trace" is the human's to draft
  (NUC-documents-are-fixed §2).
