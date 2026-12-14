# Four clauses have neither a test nor a reason why none can decide them

**Kind:** defect.

**Observed.** The traceability check counts an ADR as cited once one test cites it, so a clause
can go untested unseen. Found in the normalization of 2026-12-14:

- [SEC-enrolment-bootstrap-or-token §22](../adr/SEC-enrolment-bootstrap-or-token.md): the bound is
  one constant that cites Q-7 and is not the bootstrap certificate's cap;
- [SEC-enrolment-bootstrap-or-token §23](../adr/SEC-enrolment-bootstrap-or-token.md): the upgrade
  notes and the changelog name the refusal and the fix;
- [CLT-install-and-uninstall §18](../adr/CLT-install-and-uninstall.md): the winget manifest sets
  no property, and the manual shows `--custom`;
- [CLT-install-and-uninstall §27](../adr/CLT-install-and-uninstall.md): `--purge` asks nothing.

**Idea.** A test for each, cited by its ADR's Enforcement.
