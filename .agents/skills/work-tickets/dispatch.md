# Dispatch tickets

The dispatcher's part of [`work-tickets`](SKILL.md). A ticket claimed alone is worked by
[`SKILL.md`](SKILL.md).

## 1. Read the frontier and claim

1. Where the harness ADR has claims made on a remote, fetch it first
   (`git fetch --prune <remote>`), so the claims of other clones are seen. Run
   `nuc sense plan-frontier`. Its frontier is
   what may be claimed; the claimed and blocked are not.
2. Choose. Alone, one ticket. In parallel, only tickets that pass all of these:
   - Its *Mode* says unattended.
   - It touches nothing the harness ADR keeps with the human.
   - It fits under the harness ADR's cap on open agent work. The count takes the branches of
     agents whose work is not yet on `main`, claims included.
   - Its `Touches:` lines share no path with the other tickets chosen. They share none with the
     tickets other `ticket/` branches claim, as each branch's ticket file says. They share none
     with the diff of any other branch still open. Two tickets that collide cost a rework and
     its review.

   A ticket whose *Read first* names no paths is dispatched only while no other ticket is
   claimed. A ticket "with the human" is worked in a session the human sits in, never dispatched.
3. Claim each: `nuc branch claim <ticket path>` creates the branch `ticket/<spec>/<NN>-<slug>` at
   `main`. Only a ticket on `main` is claimable
   ([NUC-large-work-is-planned §4](../../../docs/adr/NUC-large-work-is-planned.md)): the worker's
   branch starts there, and other clones read the frontier there. A plan still on a
   branch lands first, as the `plan-feature` skill says.
   - Among sessions that share the repository, the claim is the local branch, which git refuses
     to create twice. It needs no commit and nothing pushed.
   - Among clones that share a remote, pass the remote the harness ADR names as a second
     argument. nuc claims on the remote first, by a push that only creates the branch.
     The push carries an empty commit of its own on top of the remote's `main`. A push of a
     commit the branch already points at would succeed without creating anything, and two
     clones would both win. That push skips the pre-push hook, since its commit carries the
     remote's `main` tree unchanged.
     It is the one push the harness ADR may grant without an instruction per push
     ([NUC-main-only-via-pr §2](../../../docs/adr/NUC-main-only-via-pr.md)).

   Exit code 2 with the line `claim: … another session was first` says another session was
   first: choose again. Exit code 2 with any other line is a refusal of nuc's own: report it to
   the human, and claim no other ticket. Once the claim ends 0, isolate it in a worktree,
   `git worktree add .scratch/worktrees/<spec>-<NN>-<slug> ticket/<spec>/<NN>-<slug>`, in the
   ignored `.scratch/`, so it stays where the repository is mounted. Should that fail, the claim
   is still this session's: clear the path and add the worktree again, rather than reading the
   branch as another session's. Where the sessions share neither a repository nor a remote, the
   harness ADR says how the claim is made instead.
4. In parallel, start one fresh session per worktree, of the agent and model the harness ADR
   names for implementing, with the command it gives for that agent, inside the worktree and
   handed only the ticket's path and this skill. The dispatcher's session does no ticket's
   work, so the review of each stays with a session that did not write it
   ([§5](../../../AGENTS.md#5-quality-bar--definition-of-done)). It waits for each session to
   end rather than asking after it, and reads its hand-off, never its transcript. A session that
   ends without one has handed its ticket back: the dispatcher leaves the claim for the human.

## 2. Review and merge

Each finished branch goes on by section 2 of [`SKILL.md`](SKILL.md): review, merge, and handing
a spec with no ticket file left to `design-revision`.

## 3. The next wave

Remove a finished worktree (`git worktree remove .scratch/worktrees/<spec>-<NN>-<slug>`) and,
once its work is on `main`, its branch. A ticket rebased onto a `feat/` branch keeps its
branch until then, since `main` still has its file and the branch is what claims it. The
rebuild of the `feat/` branch by topic rewrites its commits, so its deletion then takes
`git branch -D`. Prune the branches a remote has deleted (`git fetch --prune`), since the
sensor reads remote ones as claims; run it again, and claim from the new frontier.
A claim given up without landing is released by deleting its branch, only on the human's
instruction ([NUC-main-only-via-pr §2](../../../docs/adr/NUC-main-only-via-pr.md)); on a
remote, the human deletes it, since the push the harness ADR grants only creates.
