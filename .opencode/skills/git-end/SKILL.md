---
name: Git End
description: EXPLICIT USER REQUEST ONLY — finish the CURRENT branch by rebasing it onto the latest main and squash-merging it into main as one linear commit (from the main checkout, or from a linked worktree holding the branch — under the landing law the only place a feature branch is ever checked out). Use only when the user asks for this by name ("use git-end") or in their own words ("rebase and squash-merge this branch"); never infer it from "finish", "merge", or a branch merely being ready. It demands a clean tree and a non-main branch; fetches `origin main` (or the sole remote's main; stops if a configured remote cannot be fetched, uses local `main` only in a remote-less repo); fast-forwards local main when the remote is ahead, uses local main when it is ahead, stops when they diverge; rebases with `--rebase-merges`; squash-merges on main using the supplied message, else a single commit's message, else a message generated from the branch's landed change — semantic and precise, derived from the combined diff with the commit messages as intent evidence, never a composition of the commit messages; verifies the squash commit is single-parent and its tree equals the branch tip; then pushes the verified commit to the remote's main and, on the full success path, deletes the ended branch — remote and local (a push rejected because the remote moved mid-ritual discards its unpushed squash commit and re-runs the whole ritual against the newer main, at most five push attempts — a remote that keeps moving is livelock; only exhausted retries, a failed check, or a push rejected for another reason preserve the branch as the recovery point; a remote-less repo records local-only and still cleans up). It resolves rebase/merge conflicts itself — both intents must survive the resolution (the branch's change AND main's incoming change), related tests run after any resolution because it is new merged code nobody has confirmed (a red test stops the run, branch preserved), never the full test suite, and only an unresolvable contradiction or a failed related test stops the ritual; it never bypasses hooks.
---

# Git End

## Invocation gate

Run only when the user explicitly asks to **end the current branch** this
way — by the skill's name ("use git-end") or by describing exactly this
ritual ("rebase this onto latest main and squash-merge it"). It is
destructive to the local `main` pointer, rewrites the branch's base,
and — on the success path — deletes the branch itself, remote and
local; convenience words ("finish", "land it", "merge") without the
explicit ask are not enough. If the ask is ambiguous, ask one question
before touching anything.

The invocation may carry the squash commit message, e.g.
`use git-end — feat(lang): the one-name law`. If present, that text is
the commit message; use it verbatim.

## The law

**Rebase, then squash; `main` moves once, forward.**

1. **The current branch is the subject.** It must be a real branch —
   not detached, not `main` — with a clean working tree. This skill never
   stashes, never commits your other work, and never resolves conflicts.
   Under AGENTS.md's landing law the main checkout is always on `main`,
   so the ritual normally runs inside a LINKED worktree holding the
   feature branch (`.worktrees/…`); the **[linked]** rules in steps 1, 2,
   5 and 6 apply there.
2. **"Latest main" is the newest main that exists locally.** After a
   bounded fetch, local `main` may be fast-forwarded to the fetched
   `<remote>/main`; when local `main` is ahead, it is already the
   newest; when the two diverge, the skill stops — reconciling `main`
   is a human act.
3. **The rebase happens on the feature branch, onto `main`.** Use
   `--rebase-merges` so merge commits on the branch cannot silently drop
   content. A conflict is RESOLVED by the agent — the branch's change and
   main's incoming change must both survive the resolution — and related
   tests run after any resolution (a red test stops the ritual, the
   branch preserved; never the full test suite). Only an unresolvable
   contradiction aborts the rebase and stops the run.
4. **The squash merge happens on `main`, as exactly one commit.** The
   commit's parent is the pre-merge `main`; the commit's tree must equal
   the rebased branch tip's tree. No merge commit, no second commit.
5. **The skill pushes verified `main`, retrying when the remote moved
   mid-ritual, then deletes the ended branch (remote and local), and
   never skips hooks.** The push is a plain fast-forward of
   `<remote>/main` — never a force, never a pull onto the squash commit.
   A non-fast-forward rejection means the remote advanced after step 2's
   fetch: the ritual discards its unpushed squash commit (the branch
   holds the identical tree, verified before the push) and re-runs
   against the newer main — fetch → fast-forward → rebase → squash →
   push — at most five push attempts in total; a remote that keeps
   moving is livelock, and after the fifth refusal the run stops with
   the branch preserved, remote reconciliation a human act. Any other
   push failure (auth, network, protected ref) stops at once. The branch
   dies only on the full success path — every check green AND the push
   accepted (or no remote configured); on any stop the branch is
   preserved as the recovery point, its shas in the report (plus the
   reflog, for the default gc window).

## Workflow

### 1. Preflight (read-only, no mutations)

From the current CWD:

```sh
git rev-parse --show-toplevel              # must succeed
BRANCH=$(git symbolic-ref --quiet --short HEAD)   # empty = detached
test "$BRANCH" != "main"                   # on main = nothing to end
git status --porcelain                     # must be empty
git show-ref --verify --quiet refs/heads/main      # local main must exist
```

Stop and report, without changing anything, when:

- the directory is not a git repository, or HEAD is detached;
- the current branch is `main`;
- the working tree is dirty (staged, unstaged or untracked). Do NOT
  stash — tell the user to commit or stash and rerun;
- a rebase, merge, cherry-pick or revert is already in progress
  (`MERGE_HEAD`, `CHERRY_PICK_HEAD`, `REVERT_HEAD`, or an existing
  `rebase-merge/` / `rebase-apply/` under `git rev-parse --git-path`);
- local `main` does not exist.

Record the pre-rebase tip now — it is the branch's recovery point:

```sh
OLD_TIP=$(git rev-parse HEAD)
```

Then the worktree kind — in a LINKED worktree `main` is necessarily
checked out elsewhere, which is expected, not a stop:

```sh
[ "$(git rev-parse --absolute-git-dir)" = "$(cd "$(git rev-parse --git-common-dir)" && pwd)" ] && LINKED=no || LINKED=yes
MAIN_WT=$(git worktree list --porcelain | sed -n '1s/^worktree //p')   # the main checkout is always first
```

There `git switch main` is impossible, so steps 2, 5 and 6 carry the
**[linked]** variant; in the main checkout (`LINKED=no`) there is none.

### 2. Resolve the latest main

```sh
git remote                       # origin if present, else the sole remote
timeout 60 git fetch "$REMOTE" main   # bounded: auth/network must not stall
git rev-parse --verify --quiet "$REMOTE/main^{commit}"
```

- **No remote configured** → `main` is local; record that this repo has
  no remote and continue.
- **A remote is selected but the fetch fails, or it has no `main`** →
  stop and report. Do not claim "latest" from a stale ref.
- `<remote>/main` exists → compare it with local `main`:

| Relation | Action |
| --- | --- |
| `main` is an ancestor of `<remote>/main` (or equal) | Fast-forward local `main` to `<remote>/main`: `git branch -f main "$REMOTE/main"`. **[linked]** never move local `main` from a linked worktree (it is checked out in `MAIN_WT`; git refuses): take the remote's tip as the target directly — `MAIN_SHA=$(git rev-parse "$REMOTE/main")` — and let `MAIN_WT` catch up after the push (step 6). |
| `<remote>/main` is an ancestor of local `main` | Local is ahead (unpushed); keep it. Record "local main is N commits ahead of `<remote>/main`". |
| Diverged (neither is an ancestor) | Stop and report; a human must reconcile `main`. |

Pin the integration target once, after any fast-forward:

```sh
MAIN_SHA=$(git rev-parse main)
# [linked] and the remote was ahead (no local fast-forward happened):
MAIN_SHA=$(git rev-parse "$REMOTE/main")
```

Ancestry checks: `git merge-base --is-ancestor <a> <b>` (exit 0 = `a`
is an ancestor of `b`).

### 3. Settle the squash commit message

Resolve it **before** any rebase, so a missing message stops with the
repository untouched:

1. A message carried in the invocation → use it verbatim.
2. Else, if the branch is exactly one commit ahead of `main`
   (`git rev-list --count main..HEAD` = 1) → use that commit's full
   message (`git log -1 --format=%B`).
3. Else → the agent GENERATES the squash message from the branch's CHANGE
   — precise and semantic, never a composition of the commit messages.
   The source of truth is the combined diff the squash will land
   (`git diff "$MAIN_SHA"...HEAD`, read before the rebase — identical in
   content to what step 5 stages after it): the files, types, doors, and
   laws the diff actually moves. The branch's commit messages
   (`git log --format=%B main..HEAD`) are evidence of intent, consulted
   second — where a commit message claims something the combined diff
   does not show, the diff wins. The generated message:
   - ONE subject line in the repo's `type(scope): the law — summary`
     convention, naming the mechanism the branch delivers (the law or
     surface the diff establishes);
   - a body stating what IS after the branch — the landed shape and
     behavior, every statement traceable to the combined diff (real
     names, real file paths, the vocabulary the change introduces or
     deletes);
   - NEVER a recount of the branch's internal history: no per-commit
     bullets, no stitched subjects, no "then/finally" stepwise prose.
     The squash REPLACES that history; its message is the change's
     identity, not the branch's changelog.
   Never ask, never stop for a missing message. Never fabricate — every
   statement traces to the diff, or to a commit message the diff
   confirms. A caller wanting an exact final message passes it in the
   invocation.

The message is either the user's voice (carried in the invocation) or the
agent's description of the branch's landed change — nothing else.

### 4. Rebase the current branch onto main

```sh
git rebase --rebase-merges "$MAIN_SHA"
```

- **Conflict — the AGENT resolves it (never the user, never a
  wholesale side-pick):**
  1. capture the unmerged paths (`git diff --name-only --diff-filter=U`);
  2. read BOTH intents first — the branch's commits being replayed
     (`git log --format='%h %s'` and their diffs, from the pre-rebase
     branch) AND the incoming main commits (`git log --format='%h %s'`
     plus diffs, from the merge base of the branch's pre-rebase tip and
     `MAIN_SHA` to `MAIN_SHA`);
  3. resolve each conflicted file so BOTH intents survive: the branch's
     change lands AND main's incoming change keeps its meaning. Where
     the two touched the same region, synthesize the union both imply —
     a function one side moved and the other reshaped lands moved AND
     reshaped; a door one side re-homed and the other deleted stays
     deleted when it had no remaining caller. Never guess at a shape,
     never drop a side silently;
  4. if a region demands OPPOSITE shapes with no faithful synthesis,
     `git rebase --abort`, verify `git rev-parse HEAD` is back at
     `OLD_TIP`, and stop with BOTH intents described in the report;
  5. `git add <resolved paths>` then `git rebase --continue`, repeating
     per replayed commit;
  6. when the rebase completes with any resolution, run ONLY tests
     directly related to the resolved files (e.g. `cargo nextest run -p
     <crate>` / `--test <suite>`, or the matching lane). NEVER run the
     full test suite. A red test means the resolution is suspect: stop,
     branch preserved, test output and the resolved paths in the report.
     No tests run on a clean rebase — the caller confirmed the branch
     green.
- **Success:** `REBASED_TIP=$(git rev-parse HEAD)`, and record what is
  about to land (`SQUASHED_COUNT=$(git rev-list --count
  "$MAIN_SHA".."$REBASED_TIP")`, `SUBJECTS=$(git log
  --format='%h %s' "$MAIN_SHA".."$REBASED_TIP")`). Then stop and report
  "nothing to squash" if either:
  - `SQUASHED_COUNT` is 0 (the rebase dropped every commit as already
    upstream), or
  - `git diff --quiet main HEAD` succeeds (the branch's tree already
    matches `main` — e.g. its content was squash-merged before).
  In both cases the branch was rebased; no merge is attempted, the
  branch is not reset, and the branch is not deleted.

### 5. Squash-merge onto main

The tree is clean and the current branch is the rebased one. Keep the
message resolved in step 3 exactly — a quoted heredoc preserves its
newlines.

```sh
test -z "$(git status --porcelain)"          # still clean before switching
git switch main                              # [linked]: git switch --detach "$MAIN_SHA"
test "$(git rev-parse main)" = "$MAIN_SHA"   # main did not move ([linked]: test "$(git rev-parse HEAD)" = "$MAIN_SHA")
git merge --squash "$BRANCH"                 # stages, does not commit
```

In a linked worktree `main` is checked out elsewhere, so the squash is
committed on a DETACHED HEAD at `$MAIN_SHA` — the same single commit
over the same parent; only the push's refspec differs (step 6).

Then check the staged result, and commit only when it is non-empty:

```sh
git diff --cached --quiet && echo "nothing staged"   # handle as "nothing to land"
git commit -F - <<'MSG'
<the resolved message, verbatim>
MSG
```

Handle the three failure shapes, each restoring `main` to `MAIN_SHA`
with `git reset --hard "$MAIN_SHA"`:

- the merge itself fails (conflict / unstaged state) — capture the
  conflicted paths first;
- `git diff --cached --quiet` succeeds — nothing new to land (already
  applied);
- the commit fails (hook rejection, signing failure) — report the hook
  output's first failure line. **Never pass `--no-verify`,
  `--no-gpg-sign`, or otherwise bypass a hook.** The branch tip still
  holds the work.

On success, record `NEW_SHA=$(git rev-parse HEAD)`.

### 6. Verify, push, delete the branch, then report

Run every check; a failure is reported, never repaired by rewriting:

```sh
test "$(git rev-parse "$NEW_SHA^")" = "$MAIN_SHA"       # single parent = pre-merge main
test "$(git rev-list --count --merges "$MAIN_SHA..$NEW_SHA")" = 0
git diff --quiet "$BRANCH" "$NEW_SHA"                   # landed tree == branch tree
git status --porcelain                                   # clean
```

If the tree comparison fails (typically a formatting hook changed the
content), report the divergence with `git diff --stat "$BRANCH" "$NEW_SHA"`
and leave the commit in place — do not reset or amend it. Hooks that
created leftover untracked files are reported untouched. **Do not push
a commit whose checks failed.**

With every check green, push — a plain, bounded push of the single
squash commit:

```sh
timeout 60 git push "$REMOTE" main                 # skip the whole block when no remote exists
# [linked]: timeout 60 git push "$REMOTE" HEAD:refs/heads/main
```

- **Push rejected because the remote moved** (a non-fast-forward /
  fetch-first refusal — the remote advanced after step 2's fetch): the
  squash commit is local-only and never landed, and the branch holds the
  identical tree (verified above), so discard it and re-run the ritual
  against the newer main:
  1. `git reset --hard "$MAIN_SHA"` — still on `main` (**[linked]**:
     still detached at the squash's base), the same restore the failure
     shapes of step 5 use;
  2. `git switch "$BRANCH"`;
  3. count the attempt — after the fifth refused push, stop: report the
     last rejection line verbatim, leave the branch as the recovery
     point (a remote that keeps moving is livelock, a human act);
  4. jump back to step 2 (fresh fetch, fast-forward, pin the new
     `MAIN_SHA`), REUSING the message resolved in step 3 verbatim, and
     re-run steps 4–6 as normal. A rebase conflict on the retry follows
     the standard resolution path above — resolve both intents, then
     gates.
  Never force-push, never pull or rebase the squash commit onto the
  remote — the retry re-runs the whole ritual on the branch; it does not
  rewrite the refused commit.
- **Push failed for any other reason** (auth, network, protected ref,
  hook): report the first failure line verbatim, leave the landed commit
  and the branch untouched, and stop.
- **No remote configured** (step 2): skip the push and record
  "local-only" in the report.

With the push accepted, **[linked]** fast-forward the main checkout —
`git -C "$MAIN_WT" merge --ff-only "$REMOTE/main"` — the user's own
`ff main`, and the only write this ritual makes there; a refusal (the
user's files in the way) is reported, never repaired: the landing is
already on the remote. With the push accepted (or no remote
configured), the branch's tree lives on main — its purpose is served.
Delete it, remote first, then local:

```sh
git rev-parse --verify --quiet "$REMOTE/$BRANCH" \
  && timeout 60 git push "$REMOTE" --delete "$BRANCH"   # skip when never pushed
git branch -D "$BRANCH"
```

- `-D`, not `-d`: a squash-merged branch is never an ancestor of
  `main`, so the "safe" delete always refuses — step 6's
  tree-equality check is the proof that makes the force delete honest.
- **Never pushed** (`$REMOTE/$BRANCH` does not exist): skip the remote
  deletion, delete local, note it in the report.
- **Remote deletion refused** (a protected ref, say) though the push
  succeeded: report the refusal's first line, still delete local, note
  it — the remote branch is the repo owner's business.
- **Local deletion refused** (a worktree holds the branch checked
  out): name the worktree path, leave the branch, note it.
- Delete ONLY on the full success path. On every stop — retries
  exhausted, failed check, "nothing to squash" — the branch survives as
  the recovery point.

Report:

```text
Branch:    <BRANCH>  (pre-rebase tip <OLD_TIP> → rebased tip <REBASED_TIP>)
           deleted: remote + local   (or: local only — never pushed; or:
           kept — <push rejected | checks failed | worktree at <path>>)
Main:      <MAIN_SHA> → <NEW_SHA>  (single squash commit)
Squashed:  <SQUASHED_COUNT> commits — <SUBJECTS>
Message:   <first line used>  (from invocation | single commit |
           generated from the branch's change)
Remote:    pushed <remote>/main → <NEW_SHA>   (note "on attempt <n>" when
           the remote moved mid-ritual and the re-run landed it; or: push
           STOPPED after 5 attempts — the remote kept moving, last
           refusal: <first rejection line>, landed commit left local,
           branch preserved; or: local-only — no remote configured)
Tree:      main tree == branch tip tree; working tree clean
Checkout:  main checkout fast-forwarded to <NEW_SHA>   (or: PENDING —
           <the git output>; the landing itself is on <remote>/main)
Conflicts: <files resolved, one line each on how both intents survived;
           or "none">
Tests:     <related tests ran green after resolution — the list; or "not
           run — clean rebase, caller-confirmed green">
Not done:  no hook bypass, no force push
```

## Decision table

| Observation | Action |
| --- | --- |
| Invocation lacks the explicit end-this-branch ask | Ask one clarifying question; touch nothing. |
| Detached HEAD, or current branch is `main` | Stop, report. |
| Dirty working tree | Stop; never stash; ask the user to commit/stash and rerun. |
| Rebase/merge/cherry-pick/revert in progress | Stop, report. |
| Local `main` missing | Stop, report. |
| Running in a LINKED worktree (`main` is checked out in the main checkout) | Expected under the landing law. Follow the **[linked]** variants: target `MAIN_SHA` from `$REMOTE/main`, squash on a detached HEAD, push `HEAD:refs/heads/main`, then `git -C "$MAIN_WT" merge --ff-only "$REMOTE/main"`. |
| No remote configured | Use local `main`; record it. |
| Configured remote's fetch fails, or it has no `main` | Stop; stale main is not "latest". |
| Local main behind `<remote>/main` | Fast-forward local main, then rebase onto it (**[linked]**: no local fast-forward — the main checkout catches up after the push). |
| Local main ahead of `<remote>/main` | Use local main; record the unpushed count. |
| Local main and `<remote>/main` diverged | Stop; human reconciliation required. |
| Multiple commits and no message supplied | Generate it from the branch's combined diff (commit messages as intent evidence, diff wins) — one semantic subject naming the mechanism plus a precise body; never a composition of the commit messages; note "generated" in the report. |
| Rebase conflict | The AGENT resolves it: read both intents, synthesize so both survive, `git add` + `git rebase --continue`; related tests run after any resolution (never the full suite). Unresolvable contradiction → abort + stop, branch PRESERVED. |
| Related test fails after a conflict resolution | Stop — the resolution is suspect; branch preserved, test output + resolved paths in the report. |
| Rebase leaves nothing ahead / tree already matches main | Report "nothing to squash"; do not merge or reset. |
| Squash stages nothing | `git reset --hard "$MAIN_SHA"` on main, stop. |
| Commit hook/signing fails | `git reset --hard "$MAIN_SHA"` on main, stop; branch preserved. |
| Post-merge tree check fails | Report the diff; leave the landed commit alone — do NOT push it. |
| Push rejected (remote moved mid-ritual) | Discard the unpushed squash (`git reset --hard "$MAIN_SHA"`, `git switch "$BRANCH"`), re-run steps 2–6 against the newer main, reusing the resolved message; at most 5 push attempts total — then stop, branch PRESERVED. |
| Push failed otherwise (auth/network/protected ref) | Report the first line verbatim; landed commit stays local; never force — branch PRESERVED. |
| Branch never pushed (`$REMOTE/$BRANCH` missing) | Skip remote delete; delete local; note it. |
| Remote branch deletion refused (protected ref) | Report the refusal; delete local; note it. |
| Local branch deletion refused (a worktree holds it) | Name the worktree; leave the branch. |

## Out of scope

- Pushing the feature branch, tagging, or opening/reviewing PRs
  (pushing MAIN is the ritual's final act, step 6).
- Renaming the feature branch; rewriting or amending a PUSHED squash
  commit (the mid-ritual retry discards an unpushed, refused squash and
  re-creates it on the newer main — that re-run is the ritual, not a
  rewrite; deleting the ended branch IS the ritual — success path only).
- Stash handling, or touching a dirty tree (a dirty pre-flight tree
  still stops the ritual — the user commits or stashes and reruns).
- Running tests on a CLEAN rebase — the caller confirms the branch green
  before ending it. Conflict resolutions are the one exception: the
  ritual runs only the related tests there because the resolution is new
  merged code nobody has confirmed (never the full suite).
- Editing source, docs, plans, or `~/.opencode/plan/QUEUE.md`.
- Worktree management: the ritual happens in the current worktree, never
  creates or removes worktrees, and never switches the main checkout's
  branch — its only act there is the **[linked]** fast-forward after an
  accepted push (the batch skill owns its own slots).
