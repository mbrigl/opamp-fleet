# Supersede an ADR: the steps of `propose-adr` for an ADR whose `Supersedes:` field names others

## 1. While writing the record

- Leave the status line of each old ADR: the human flips it when accepting this one
  ([NUC-adrs-are-named-by-category §4](../../../docs/adr/NUC-adrs-are-named-by-category.md)).
- Compare the *Applies to* of each old ADR with this one's. A path the old one names and this one
  drops stops binding once the old one is superseded, since the binding ADRs sensor reads only the
  *Applies to* of ADRs in force. While this one is proposed, it lists each such path.
- Keep each path the *Decision* still binds. Name each path this one drops in the hand-off, with
  the reason.

## 2. Before the submission and after each revision

The ADR is read for its own citations of the ADRs it supersedes, before the submission and after
each revision. `grep` reads the file before its first commit too:

```bash
grep -nE '(^|[^A-Za-z0-9-])(<old>|<old>...)([^A-Za-z0-9-]|$)' docs/adr/<successor>.md
```

The pattern takes an identifier only as a whole, so `<CAT>-a` does not match `<CAT>-a-b`. A hit
may name an old ADR in the `Supersedes:` field or as history, such as the context of the decision.
Before the successor is accepted, a hit that cites an old ADR as binding is rewritten like any
other change of the successor, since a superseded ADR is no rule
([`AGENTS.md` §2](../../../AGENTS.md#2-start-here)). After the acceptance, only a superseding ADR
or a normalization changes the successor's text
([NUC-decisions-are-proposed-then-accepted §6](../../../docs/adr/NUC-decisions-are-proposed-then-accepted.md)).

## 3. The acceptance

When the human accepts the ADR, each old ADR flips to superseded in the same change
([NUC-adrs-are-named-by-category §4](../../../docs/adr/NUC-adrs-are-named-by-category.md)). From
then on, each `Verifies:` marker that cites an old ADR fails
([NUC-decisions-cite-tests §6](../../../docs/adr/NUC-decisions-cite-tests.md)). So the same change
moves the citations to the successor:

1. **The map.** Write a map under `.scratch/` from the `Supersedes:` fields, in the form `nuc remap`
   reads, as the `normalize` skill gives it. Each old ADR gets a line
   `<old> <successor>`. A cited clause that the successor carries under another number gets a
   line `<old>§n <successor>§m` of its own.
2. **The move.** Check the map with `nuc remap --check <map>`, then apply it without
   `--check`. Rewrite by hand what it lists as left. `nuc remap` drops an old identifier
   from a marker that already names the successor. Under `docs/adr/`, it moves an ADR identifier
   only where it is a `NUC-` one, in an accepted project ADR or its row of the index. So an
   accepted ADR keeps its citations of the old ADR
   ([NUC-decisions-are-proposed-then-accepted §6](../../../docs/adr/NUC-decisions-are-proposed-then-accepted.md)).
   In every other file, but a pinned one or one with a NUL byte, it moves each old identifier
   that stands as a word, as `--check` prints. Two kinds of move are undone by hand after the
   apply:
   - A move in `docs/SPECIFICATION.md`: only a human lands a change there
     ([NUC-documents-are-fixed §2](../../../docs/adr/NUC-documents-are-fixed.md)). Once the old ADR
     is superseded, the docs check fails on each such citation
     ([NUC-adrs-are-named-by-category §6](../../../docs/adr/NUC-adrs-are-named-by-category.md)). The
     hand-off hands each to the human, who moves it in the same acceptance.
   - A move in a sentence that names the old ADR on purpose, as history: the line names the
     old ADR again, and the successor beside it, which the docs check reads on that line.
3. **The width.** A longer successor may push a line past the width. Split such a line only
   within its comment or its paragraph, never into the line that follows it. Keep each marker on
   one line: the traceability check fails on a marker that ends in a comma or `and` with a line of
   identifiers after it. Leave every other line as it was.
4. **The comparison.** Compare each changed file with the base before the commit. This loop
   prints each file whose marker lines name fewer identifiers than at the base:

   ```bash
   ids() { grep Verifies: | grep -oE '[A-Z]{2,5}-[a-z0-9]+(-[a-z0-9]+)+|[GQ]-[0-9]+' | wc -l; }
   git diff HEAD --name-only | while read -r f; do
     [ "$(git show HEAD:"$f" | ids)" -le "$(ids < "$f")" ] || echo "$f"
   done
   ```

   A file it prints lost an identifier from a marker. Either the script dropped it beside its
   successor, or a split moved it off the marker's line. The traceability check fails on a split
   after a comma or `and`; this loop also finds one without them. Check each such file by hand
   before the commit. Its count of words, `wc -w`, may fall only by the identifiers the script
   dropped.
5. **The citations left.** Run `nuc check` after
   the move. Outside `docs/adr/`, it fails with `docs/adr-refs` and the reason `inactive` on
   each citation of an old ADR whose line does not name the successor
   ([NUC-adrs-are-named-by-category §6](../../../docs/adr/NUC-adrs-are-named-by-category.md)).
   Move each such hit to the successor by hand, since a superseded ADR is no rule
   ([`AGENTS.md` §2](../../../AGENTS.md#2-start-here)). A hit in `docs/SPECIFICATION.md` goes to
   the human, as step 2 says.

   The check leaves alone what stays: a file under `docs/adr/`, a pinned or generated file, and
   a sentence of history that step 2 restored. Under `docs/adr/`, only a proposed ADR is still
   the session's to read, since it binds the work that implements it
   ([`AGENTS.md` §2](../../../AGENTS.md#2-start-here)). The hand-off names each citation of an
   old ADR in one. This reads the proposed ADRs, new files among them, with the pattern of
   section 2:

   ```bash
   git grep --untracked -l '^- \*\*Status:\*\* 🟡 proposed' -- 'docs/adr/*.md' ':!docs/adr/template.md' |
     xargs -r git grep --untracked -nE '(^|[^A-Za-z0-9-])(<old>|<old>...)([^A-Za-z0-9-]|$)' --
   ```
