# Findings about the template

## In a derived project

Write each finding about the template as a draft under
`.scratch/template-findings/`, one file each
([NUC-template-learns-from-projects §3](../../../docs/adr/NUC-template-learns-from-projects.md)).
The draft has the fields of the issue template `template-finding.md` of `hivevm/nuc`, which the
setup deletes from a project
([NUC-template-learns-from-projects §2](../../../docs/adr/NUC-template-learns-from-projects.md)):

```markdown
## Template release

## Concerns

## Finding

## Measures

## Proposal
```

- *Template release* is the release the `Template release` line of the README names.
- *Concerns* names the rule, file, or skill of the template.
- *Finding* says what the work met.
- *Measures* names the measures that show it, or reads "none".
- *Proposal* says what the template changes.

A draft carries no code, names, paths, or data of the project
([NUC-template-learns-from-projects §2](../../../docs/adr/NUC-template-learns-from-projects.md)).
List the drafts in the results of the revision, so that the human sees them before the session
ends. The human decides whether to
send each, as an issue of `hivevm/nuc`; the session opens none
([NUC-template-learns-from-projects §4](../../../docs/adr/NUC-template-learns-from-projects.md)).
Mark the backlog entry a draft came from as drafted, with a line `Drafted: <YYYY-MM-DD>` or a
comment on its issue, and leave it
([NUC-template-learns-from-projects §1](../../../docs/adr/NUC-template-learns-from-projects.md)).
Draft no finding from an entry marked so. A revision that found nothing about the template drafts
none.
