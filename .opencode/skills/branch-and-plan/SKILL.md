---
name: Branch And Plan
description: Start a requirement on a fresh local branch cut from the latest main in the CURRENT working directory, then author its implementation plan from the user's requirement under the plan-rule skill and save it to `~/.opencode/plan/<slug>.md`. Use only when the user explicitly asks for this pair of acts (e.g. "use branch-and-plan", "branch off main and plan X"); an ordinary "plan X" is plan-rule alone, and executing a plan is a different lane. It resolves the newest main (remote vs local ancestry, local fallback when a fetch fails), cuts `plan/<slug>` in place with no worktree and no `cd`, asks before stashing a dirty tree, implements nothing, commits nothing, pushes nothing, and reports the branch, base commit, plan path and assumptions.
---

# Branch And Plan

## Invocation gate

Run only when the user explicitly asks to **put a requirement on a fresh
branch cut from the latest main and then plan it** — by this skill's name
("use branch-and-plan") or by asking for that workflow in their own words
("cut a branch off main and plan X", "new branch from latest main, then a
plan for …").

Do NOT infer it from:

- a bare "plan X" / "design X" / "how should we do X" — that is the
  plan-rule skill's ordinary job, in the current checkout;
- a plan that needs executing — that is direct implementation or
  batch-plan-impl;
- "branch here" alone — without a planning ask.

If the pair was not asked, do the ordinary thing instead and say so.

## The law

**One working tree, one branch, one plan.**

1. **The branch is cut in the CURRENT working directory.** No worktree,
   no clone, no `cd`. `git rev-parse --show-toplevel` names the
   repository; the session's CWD stays exactly where it is, and every
   later command runs there. A subdirectory CWD is fine — git is
   repo-wide — but the session never moves.
2. **The base is the latest main, resolved once.** Fetch the configured
   remote's `main` (bounded); then take the newest main the repository
   actually has — remote main when local `main` is its ancestor, local
   `main` when it is ahead of the remote, and a stop when the two have
   diverged. Local `main` is also the base when no remote exists or the
   fetch fails. The report always says which ref and sha were used and
   why.
3. **The plan is a proposal, not a change.** No repo file is edited, no
   code is implemented, nothing is committed or pushed. The plan lands
   at `~/.opencode/plan/<slug>.md`, per plan-rule, and how (or whether)
   it executes stays the user's call.
4. **The requirement is the user's words.** Restate it once in the
   plan's Goal. Record assumptions in the plan and the report; never
   silently substitute a different requirement.

## Workflow

### 1. Take the requirement

The invocation carries it after the skill name. If the message names the
skill but states no requirement, ask for the requirement with the
question tool and wait — **before touching git**. If the requirement is
self-contradictory or too vague to ground, ask one focused question;
otherwise proceed and record assumptions.

### 2. Preflight (read-only)

From the current CWD:

```sh
git rev-parse --show-toplevel          # must succeed; stop if not a repo
git status --porcelain                 # empty = clean
git rev-parse --abbrev-ref HEAD        # literal `HEAD` = detached: allowed, but record `git rev-parse HEAD`
git rev-parse --verify --quiet 'main^{commit}'   # does local main exist?
```

Stop and report — do not branch — when:

- the directory is not inside a git repository;
- a merge, rebase, cherry-pick or revert is in progress
  (`MERGE_HEAD`, `CHERRY_PICK_HEAD`, `REVERT_HEAD`, or an existing
  `rebase-merge/` / `rebase-apply/` under `git rev-parse --git-path`).

A dirty tree is not an automatic stop: ask one question with the
question tool — **Stash and continue** or **Stop** — and only stash on
the first answer:

```sh
git stash push --include-untracked -m "branch-and-plan: <slug> (<date>)"
```

Record the resulting `stash@{0}` ref and its sha in the report; never
pop it automatically. If the user picks Stop, change nothing and
report.

### 3. Resolve the latest main

```sh
git remote                              # pick origin, else the sole remote; none → skip fetch
timeout 60 git fetch "$REMOTE" main     # bounded: an auth/network hang must not stall
git rev-parse --verify --quiet "$REMOTE/main^{commit}"
```

- Remote selection: `origin` when configured; otherwise the only
  configured remote; otherwise no remote.
- **No remote, a failed fetch, or a remote with no `main`** → base is
  local `main` (if it exists). Do not use a stale `<remote>/main` left
  behind by an earlier fetch; record the fallback and its sha.
- **Both local `main` and `<remote>/main` exist** → compare their
  ancestry:
  - local `main` is an ancestor of `<remote>/main` (or equal) → base is
    `<remote>/main`;
  - `<remote>/main` is an ancestor of local `main` → base is local
    `main` (record that local main is ahead, unpushed);
  - neither is an ancestor (diverged) → stop and report; a human must
    reconcile main before anything is planned from it.
- Neither local `main` nor a fetched remote `main` exists → stop and
  report: there is no `main` to branch from.

Pin the result once:

```sh
BASE_SHA=$(git rev-parse --verify '<base-ref>^{commit}')
```

### 4. Cut the branch in place

Derive `<slug>` from the requirement: lowercase ASCII kebab-case, 2–6
significant words, at most 48 characters (drop filler words; fall back
to `requirement` if nothing survives). Branch name: `plan/<slug>`,
matching the repo's existing `plan/…` branches. On collision append
`-2`, `-3`, … — **never reuse, reset or delete an existing branch**.

```sh
git switch -c "plan/<slug>" --no-track "$BASE_SHA"
test "$(git rev-parse HEAD)" = "$BASE_SHA"   # verify the cut
```

`--no-track` is deliberate: the new branch gets no upstream, so a later
bare `git push` can never target `main`. Report the previous branch so
the user knows where the switch happened from.

### 5. Plan from the requirement

Read the repo's `.opencode/skills/plan-rule/SKILL.md` (under the toplevel
found in step 2) end to end and obey it — this skill adds the branch
ritual and requirement intake, never replaces the plan law. Then:

- **Ground the requirement on this checkout.** Use `git grep`/reads
  against the just-cut branch and cite `file:line` verified this
  session. The tree is the base commit; stale memories and old line
  numbers are not ground truth.
- Open the plan with the anchor, under the title:

  > A proposal. Written at main `<BASE_SHA>` (fetched from `<base-ref>`
  > at `<date>`).
- If a load-bearing fact cannot be verified yet, make verifying it the
  plan's first phase — never assume it silently.
- If the work is already present in the tree (the requirement is
  satisfied), report that with evidence instead of writing a plan that
  pretends otherwise; write a plan only if a real change remains.
- Write the plan to `~/.opencode/plan/<slug>.md`. If the law reveals a
  better slug than the branch's, use the law's slug for the FILE and
  report both names; do not rename the branch.
- Run plan-rule's ten-point pre-flight audit and fix the plan before
  saving. Do not queue it, do not implement it.

### 6. Report

End with the facts, not a question:

```text
Requirement: <one sentence, the user's words>
Branch:      plan/<slug>  ←  <base-ref> @ <BASE_SHA>  (cut <date>)
Previous:    <branch>, or detached HEAD @ <sha> (preserved)
Working tree: clean | stashed stash@{n} <sha> (<message>)
Plan:        ~/.opencode/plan/<slug>.md — <the law in one line>
Grounding:   <the key file:line checks that carried the design>
Assumptions: <list, or none>
Not done:    no implementation, no repo edits, no commits, no push, no queue edit
```

## Decision table

| Observation | Action |
| --- | --- |
| Requirement absent from the invocation | Ask for it; stop until provided. No branch is cut. |
| CWD not in a git repository | Stop, report. |
| Merge/rebase/cherry-pick/revert in progress | Stop, report. |
| Dirty tree | Ask: stash and continue, or stop. Stash only on explicit choice; record the ref. |
| `origin`/remote missing, fetch fails, or the remote has no `main` | Base on local `main`, record the fallback. |
| Local main and remote main diverged | Stop, report; reconcile main first. |
| Detached HEAD | Allowed; record the old tip sha — the detached commits stay reachable at it. |
| No remote main and no local `main` | Stop, report — no base exists. |
| `plan/<slug>` already exists | Append `-2`, `-3`, …; never reuse an existing ref. |
| Requirement already satisfied by the tree | Report the evidence; write no plan unless a real change remains. |
| Requirement needs facts not yet available | Make verification its own first phase, per plan-rule. |
| Plan-rule pre-flight fails | Fix the plan; do not save a rejected draft. |

## Out of scope

- Implementing any part of the plan, running the gates, or editing repo
  files — the plan is the only artifact.
- Committing, pushing, tagging, or deleting/renaming the branch.
- Worktrees, clones, `cd`, or changing the session's CWD.
- Editing `~/.opencode/plan/QUEUE.md` or dispatching batch-plan-impl;
  queuing and execution are the user's acts.
- Writing the plan anywhere other than `~/.opencode/plan/`.
