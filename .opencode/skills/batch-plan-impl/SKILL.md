---
name: Batch Plan Implementation
description: Land an approved plan — the repo's ONE way to implement anything (AGENTS.md's landing law keeps the main checkout read-only). Run it whenever the user asks to execute, land, ship or run a plan, in any wording ("go", "execute the plan", "land it", "use batch-plan-impl"); a plan that was merely written or saved never runs by itself, and there is no "implement directly" fallback. Once asked: execute the plan unattended — the orchestrator stays on `main` in the main checkout and touches nothing there; it pushes one batch branch to the remote (never checked out anywhere) and runs every worker in one of the persistent pooled git worktrees `.worktrees/w<k>` (gitignored; its own tree, index and `target/`; claimed and released — never created per slug, never removed — so builds stay warm across batches). The orchestrator reads the plan's swarm execution graph (task IDs, declared file scopes, dependencies, relay facts, waves) and VALIDATES/AMENDS it into its own schedule (step 1s): it inspects the repo when the plan's scope is stale, splits or merges tasks along disjoint file boundaries, builds the dependency order, and packs independent tasks into parallel waves (the wave, not a plan milestone, is the dispatch unit), serializing only true dependencies. It determines the model group from models.jsonc (user-named, else inferred from the current orchestrator model: main.main → main, oc.main → oc, fallback main), switches its own session's model (keeping build mode) to that group's orchestrator ref, creates one headless OpenCode session per task of the current wave in its slot, each pinned to that group's balance ref, and dispatches their prompts in parallel; each worker lands on the shared branch only through the landing script `wt-sync push` (replay its commits onto the branch tip, fast-forward push — never a force; a conflict is the worker's to resolve and the same command continues), while a small watch-only subagent on the balance ref polls every 60s (all sessions of the wave), relays prepared context notes between tasks when triggered, verifies commits + landed state through `wt-sync status`, and reports; after each wave a plan-alignment review subagent — pinned to the balance ref, like every dispatched session — reviews the landed diff against the plan and against the repo's coding laws (`.opencode/skills/coding-rule/SKILL.md`, which the reviewer reads itself — never pasted into its prompt) in the tip slot's worktree, and any misalignment, coding-law violation or high-priority issue is dispatched back to the task session as a fix round, the review→fix loop repeating until the review reports ALIGNED with no high-priority issues; the branch is append-only (never rebased or force-pushed mid-batch); when the last wave's review closes, one landing session squash-merges the branch into `main` as a single commit (conflicts resolved there, the plan's gates re-run, `wt-sync land` / `rebase-main` / `push-main`), and the orchestrator verifies, pushes nothing itself, fast-forwards the main checkout (`ff main`), and releases the slots (unlock only — the pool persists) and deletes the remote batch branch. No user interaction once asked: decide autonomously, retry once, never delete sessions.
---

# Batch Plan Implementation

## Invocation — the user's ask, in any wording

This skill is the repo's one way to land work (AGENTS.md's landing law),
so it runs whenever the user asks to **execute, land, ship or run a plan**
— by name ("use batch-plan-impl") or in their own words ("go", "execute
the plan", "land it", "run it"). The ask is the gate, and it is the only
gate:

- a plan that was merely written, saved, or approved in passing does NOT
  run by itself — "plan X" ends with the saved plan and where it lives;
- with no plan to execute (none in this conversation, none saved), abort
  and say so — never invent one to land;
- there is no "implement directly" fallback: the main checkout is
  read-only, so landing is always this skill.

The "no user interaction / decide autonomously" policy below applies from
the moment the user has asked.

---

Drive an existing swarm-shaped plan to completion — **unattended**. The
user is usually away, so there is NO confirmation step and NO asking
questions: follow the autonomous decision policy below, record every
decision in a run log, and leave a complete report.

**The main checkout is never a workplace.** The orchestrating session
stays in the main checkout on `main` and never edits, stages, stashes,
commits, checks out, or resets anything there (AGENTS.md's landing law).
The batch owns exactly two things:

- one remote **batch branch** — `batch-plan-impl/<slug>`, pushed to the
  remote at the start, never checked out anywhere: `origin/<branch>` is
  the only spelling of it anyone uses, and the branch is **append-only**
  (fast-forward pushes only, never rebased or force-pushed mid-batch —
  a rewrite would invalidate every live slot);
- the **slots** — persistent pooled worktrees under `.worktrees/w<k>`
  (gitignored; claimed and released, never created per batch or removed),
  each with its own working tree, its own index and its own `target/`.
  A worker session's whole world is its slot; the shared branch is where
  a wave integrates; the slot at the branch tip is what a review reads.

A worker lands through the one landing script, `wt-sync push`: replay
its commits onto the branch tip and fast-forward push. A conflict with
a sibling that landed first is the worker's to resolve (both intents
survive) and the same command continues where it stopped. There is no
shared index, no stash, no branch switch and no force-push anywhere in
a batch.

**You** (the session running this skill) own the schedule. Before any
session is created, you turn the plan into a runnable swarm schedule
(step 1s): the plan's `## Execution graph` supplies task IDs, declared
file scopes, dependencies, relay facts, and recommended waves; you
verify that graph against the repo, amend it where reality contradicts
it, and record the verified schedule verbatim in the run log before
dispatch. Plan milestones (`## Phases`) are not automatically waves — a
wave is the parallel dispatch unit and packs every ready independent
task whose declared file scopes are disjoint. If the plan's graph is
missing or contradictory, derive the schedule yourself from its task
briefs.

**Swarm it by default.** For each wave create one fresh headless
OpenCode session per task, each in its own slot, and dispatch all task
prompts together in parallel; never run ready independent tasks
serially. A wave has ONE task only when the work is inherently serial
(or all remaining tasks share a file scope), or SEVERAL tasks run in
PARALLEL (the default — see "How the orchestrator schedules" and 4p).
Before dispatch you run the **swarm-readiness check**: same-wave tasks
have disjoint declared scopes, no same-wave mid-flight output
dependency, each task brief is standalone, and any cross-task fact is
named as a relay note. A **watch-only subagent** monitors every session
of the wave (60s polling each), relays context between tasks when
triggered (4p), and verifies the results through `wt-sync status`. When
a wave's sessions are done and landed, a **plan-alignment review
subagent** — pinned to the chosen group's balance ref, like every
dispatched session — reviews the landed diff against the plan in the
tip slot; misalignment or high-priority issues go back to the working
session as a fix round, and the review→fix loop repeats until the
review reports aligned with no high-priority issues (4d). Waves run
strictly sequentially — parallelism lives INSIDE a wave, never across
waves (a wave is the unit that lands and is reviewed as one). After the
last wave, a **landing session** squash-merges the branch into `main`
as one commit; you fast-forward the main checkout, then delete the
batch branch and release the slots (4h).

## Division of labor

| Actor | Does | Never does |
| --- | --- | --- |
| You (orchestrator) | plan/execution-graph parsing, swarm-readiness check, push the empty batch branch, claim free slots (lock, `wt-sync init`), create the session, name the owner (`wt-sync owner`), dispatch (wave/task + fix-round + landing round), subagent spawn, batch control, the landing's mechanical verification + `ff main` + branch removal and slot release, authoring relay notes (4p) | implement a task itself, edit a file anywhere, resolve a conflict, land or rewrite a commit, build or test, write in the main checkout (beyond `ff main`), delete a session, run git inside a claimed slot |
| Watch subagent (one per wave, small prompt) | poll 60s across ALL the wave's task sessions, detect stall/timeout, relay orchestrator-authored context notes between task sessions when their trigger fires, verify commits + landed state (`wt-sync status` in each slot), extract summaries, report | create sessions, author task instructions or relay notes, edit files, commit, push, delete sessions |
| Review subagent (one per review round, `general` agent) | read-only plan-alignment review (4d) inside the tip slot: diff vs the wave's plan text/task scopes and vs the repo's coding laws, which it reads itself (the coding-rule skill), verdict + prioritized issue list; may read files and run only related builds/tests there when needed | edit files, commit, push, land, touch the main checkout or any other slot, create sessions, message task sessions |
| Landing session (one headless worker session) | squash-merge the branch into one commit over `origin/main`, resolve the merge's conflicts, run the plan's gates, author the squash message, push `main` through `wt-sync` | new features or refactors, force-push, touch the main checkout or any other slot |

## Rules

- **Never ask the user anything.** Decide autonomously per the policy
  below and record the decision in the run log.
- **Handle anything that comes up yourself** (stalls, missing pushes,
  flaky failures) per the decision policy — never wait for the user.
- **Never delete a session.** "Closing" a wave just means moving on to
  the next one — every session stays in the session list for later
  inspection.
- **The orchestrator owns the schedule (step 1s)**: read the plan's
  `## Execution graph`, verify every task's declared file scope against
  the repo, split or merge tasks where needed, build the dependency
  order, and pack all ready independent tasks into parallel waves. The
  plan's task graph is the starting point, not a cage: amend it when
  the repo contradicts it and record every amendment in the run log.
- **Swarm it by default**: a wave with independent tasks fans out one
  task session per task in parallel, one slot each; never execute ready
  same-wave tasks serially. Do not wait for the plan to hand you a
  split; derive/split along disjoint file boundaries yourself if its
  graph is coarse.
- **Swarm-readiness check before dispatch (mandatory)**: every task in
  the wave has a disjoint declared file scope, no same-wave mid-flight
  output dependency, a standalone prompt-ready brief, and any
  cross-task fact is listed as a relay note (4p). If two tasks share a
  file, split at a clean file boundary or move one to a later wave
  before dispatch — the orchestrator rejects fan-out with overlapping
  scopes.
- One wave = 1..N task sessions = ONE watch subagent for all of them.
  Never batch waves.
- **Parallel tasks must declare disjoint file scopes** (each task prompt
  repeats its scope; scopes come from the plan's execution graph and
  are verified against the repo). A task may edit only its own scope.
  Isolation makes a violation harmless to siblings mid-flight (separate
  trees) — the review still flags every edit outside the declared scope.
- **One landing script**: a worker lands only through
  `node .opencode/skills/batch-plan-impl/scripts/wt-sync.mjs push`; nobody
  hand-types a push during a batch, and nobody ever force-pushes the
  batch branch. Sibling commits landing mid-flight are expected
  cargo, never failures.
- **Related tests only**: never run the full test suite (e.g. unfiltered
  `cargo nextest run` / `cargo test --workspace`). When verification is
  needed, run only tests directly related to the wave's/task's changed
  files or scope.
- **Share the machine**: the wave's sessions build concurrently. Compute
  the wave's build budget (4a) and put it in every dispatched prompt —
  each cargo command runs with `CARGO_BUILD_JOBS=<jobs>`. That env var is
  the session's share and it overrides the workspace's plain-build cap
  (`.cargo/config.toml` `[build] jobs`) — the cap is never edited to
  raise a session; the budget rides the prompt.
- The watch subagent prompt stays SMALL: session ids + slot paths + a
  few context values. The long task text goes only into the dispatched
  session prompts, never into the watch subagent.
- **A session's link is its id in an inline code span.** OpenCode renders
  `` `ses_…` `` — the session id as an inline code span — as a clickable
  chip labeled with that session's TITLE (`@Wave 1: Task 1P — …`); that
  chip is the session link the user opens. The exact form matters: a BARE
  id in prose or a table cell is not chipped, and an http URL or a
  Markdown link hides the id where the client cannot link it. So every
  report to the user — a progress note, the final report — names each
  session on a line of its own: the role and task, then the code span.
- Never implement a task in this session. You orchestrate and verify
  only.
- **After EVERY wave — landed, stopped, failed or skipped — record new
  findings** (4f): whatever the wave surfaced that no plan in the batch
  covers goes into the run log's NEW FINDINGS section, with its
  evidence. Findings are recorded, never fixed: a fix needs a plan, at
  the user's ask.
- Poll status every **60 seconds**. Do not use blocking waits.
- The batch's model GROUP is resolved once at step 0 by the "Model group
  determination" section — `models.jsonc` carries more than one group
  (`main` is the Z.AI pair: `main.complex` is the orchestrator's model,
  `main.balance` every dispatched session's; `oc` is the OpenCode Go
  pair, used while the Z.AI plan's limit is out, whose keys are `oc.main`
  and `oc.balance` — its orchestrator key is `main`, not `complex`).
- Models come from **`models.jsonc`** (the main checkout's root), never
  `opencode.jsonc`. Re-resolve the chosen group's orchestrator/balance
  refs before EVERY session create or dispatch — `models.jsonc` can
  change mid-batch (see step 0 / step 3).
- Pin models explicitly on every dispatch: **the orchestrator (this
  session) runs the group's orchestrator ref (`<group>.complex` for
  `main`, `<group>.main` for `oc`); every DISPATCHED session — workers,
  the landing session, plan-alignment reviewers, and watch subagents —
  pins the group's balance ref (`<group>.balance`)**. Re-resolve both
  refs before every dispatch.
- **Every wave is gated by the plan-alignment review loop (4d)**: after
  the wave's sessions land, the review subagent compares the diff to the
  wave's plan text/task scopes AND holds it to the repo's coding laws,
  which the reviewer reads itself (`.opencode/skills/coding-rule/SKILL.md`
  — the orchestrator names the path in the prompt and never pastes the
  laws). Misalignment, a coding-law violation or ANY high-priority issue
  loops back to the working task session as a fix round; the loop exits
  only on `VERDICT: ALIGNED` + `HIGH: none`.
- **Switch your session's MODEL to the selected group's orchestrator ref
  first**, **keeping the `build` agent/mode**, so all orchestration
  reasoning runs on it (see step 0).

## Autonomous decision policy

| Situation | Action |
| --- | --- |
| Asked to land a plan when none exists (none in this conversation, none saved) | Abort before touching anything and say where you looked — a plan is written first (plan-rule); never invent one to land. |
| Ambiguous wave/task ordering or task boundaries | Derive the best-effort swarm schedule (step 1s): split the work along disjoint file boundaries, record every assumption in the run log, proceed. |
| Plan has no execution graph or it is too coarse to swarm | The orchestrator derives the task graph itself (step 1s): split independent concerns into separate tasks along file boundaries, pack ready tasks into parallel waves, respect true dependencies, record assumptions. |
| Plan's task graph puts overlapping scopes or same-wave dependencies in one wave | Amend the graph before dispatch: split at a clean file boundary or move the dependent task to a strictly later wave; record the amendment in the run log. |
| A wave's task touches files outside its declared scope | Treat the declared scope as a contract: the task must not edit outside it; if reality needs it, the wave review flags it or the orchestrator re-plans the next wave. |
| The main checkout is not on `main`, or local `main` is ahead of / diverged from `origin/main` | STOP before any session exists and report. The batch is cut from `origin/main` and lands back on it: an unpushed or diverged local `main` would sit beside the landing and refuse the final fast-forward. Nothing is pushed, created, or stashed. (A local `main` that is merely BEHIND is fine — the final fast-forward catches it up.) |
| The main checkout is dirty | Irrelevant to the batch: it is never touched and never stashed. Record it in the run log — the user's own uncommitted work stays exactly where it is. |
| No `origin`, or its fetch fails at the precondition | Stop and report: the batch branch lives on the remote. |
| The remote already has `batch-plan-impl/<slug>` | STOP before any session exists and report: that is a batch still running in another session, or a stopped one left for review — its branch and slots are the recovery point, not a name to suffix. The user deletes it to start over, or inspects it. |
| No free slot (every `w*` in `.worktrees/` is locked) | Add `w<k+1>` at `origin/main` (`git -C "$ROOT" worktree add --detach "$ROOT/.worktrees/w<k+1>" origin/main` — cold by design) and record it in the run log. |
| A dirty unlocked slot | Skip it and report it in the run log — never reset it (a batch that died before releasing left it); if it must go, the user clears it. |
| A `.worktrees/<other>/` directory (a per-slug slot of a batch started under the previous skill) | Not pool property; leave it — its batch finishes under the text it started with. If the user wants one gone, the user removes them (`git worktree unlock` + `git worktree remove`); the pool never touches another batch's directory. |
| `wt-sync.mjs` is missing from `origin/main` (the slots carry what the branch was cut from), or `node` is not on `PATH` | Stop and report — commit the skill's script to `main` first / install Node; never improvise pushes by hand. |
| Wave/task FAILED (no commit / not landed / dirty slot / outcome != succeeded) | Retry the failed task ONCE with a fresh session in the SAME slot — the retry prompt's step 1 is `git reset -q --hard HEAD && git clean -fdq`: it keeps the attempt's unpushed commits and drops its uncommitted edits. The retry prompt adds the landed-state note: "this slot holds the previous attempt's unpushed commits (`git log origin/<branch>..HEAD`): continue from them". |
| PARALLEL: one task failed, siblings fine | Retry ONLY the failed task once (fresh session, same slot, same prompt + updated landed-state); siblings proceed untouched. |
| PARALLEL: a task's push conflicts with a sibling's landed commit | The designed path: `wt-sync push` exits 3 and lists the paths; the worker resolves both intents and re-runs. A worker that reports it cannot resolve is FAILED → the one retry. |
| PARALLEL: a task needs a sibling's landed facts mid-flight | The watcher fires the pre-arranged relay (4p); if none was arranged, the watcher reports and the orchestrator authors one. |
| Wave/task STALLED/TIMEOUT | Interrupt the session (`POST /api/session/$SID/interrupt`), then retry ONCE. |
| Review finds NOT_ALIGNED or high-priority issues | Dispatch a fix-round prompt (reviewer's findings VERBATIM) to the SAME task session (its slot is untouched until its wave closes), re-watch with the new $SINCE, re-review; loop until `VERDICT: ALIGNED` + `HIGH: none` (4d). |
| Review loop makes no progress (fix round lands an empty diff / no new commit, or two consecutive rounds return an identical HIGH set) | Anti-deadlock guard — the loop's only forced exit besides success: treat as STALLED, retry the round ONCE; still stuck → stop the batch, record it. |
| Review subagent itself fails (no verdict / crashes / times out) | Retry the review ONCE with a fresh subagent; if it still fails, record the skipped gate and continue to the next wave, flagging the wave in the final report. |
| Wave fails after retry | **Stop the batch** — later waves likely depend on it. Leave the branch and every slot for review: nothing is landed, nothing is removed. |
| A wave ends, green or not | Fetch and record main drift (`git -C "$ROOT" rev-list --count "$BASE..origin/main"`) in the run log — informational. The branch is never rebased mid-batch; drift is resolved once, at the landing (4h). |
| The landing session FAILS: gates red for a reason outside the merge, a gate without its evidence log (or one not ending `exit=0`), conflicts it cannot resolve, or it stops with nothing pushed | Retry the landing ONCE with a fresh session in the same slot; its prompt's step 1 puts the slot at latest main (`git fetch -q origin && git reset -q --hard origin/main && git clean -fdq`). Still failing → stop: the branch and the landing slot stay exactly as they are (the slot stays locked), the report names both, and the hand landing is the user's (`use git-end` from a worktree holding the branch, or a manual squash-merge). |
| `origin/main` moves during the landing | The script's designed path: `wt-sync push-main` exits 5 → `wt-sync rebase-main` → gates again → `wt-sync push-main` (the landing prompt spells it). |
| The final fast-forward of the main checkout is refused (the user's files in the way, or another branch is checked out there) | Record "ff main pending" with the exact git output; never stash, reset, or switch anything there. The landing itself is complete on `origin/main`. |
| A wave surfaces a defect OUTSIDE every plan's scope | Record it as a finding at the wave's end (4f), with its evidence. Never fix it inside the batch; name its candidate home; continue. |
| Anything else unexpected | Choose the least destructive option, record it, keep going if safe. |

## Model group determination

The batch runs on ONE model group from `models.jsonc` (`main` or `oc`),
resolved before any session exists:

1. If the user explicitly names a model group, use it.
2. Otherwise infer from the current (orchestrator) session's model:
   - current model is model group `main.main` (the `main` group's
     orchestrator ref, `models.jsonc`'s `.main.complex`) → use group `main`;
   - current model is model group `oc.main` (`models.jsonc`'s `.oc.main`)
     → use group `oc`.
3. Fallback: use model group `main`.

Record the chosen group in the run log. Wherever this file writes a ref,
substitute the chosen group: orchestrator ref = `main.complex` for `main`
or `oc.main` for `oc`; balance ref = `<group>.balance`.

## Workflow

### 0. Resolve the model refs and switch this session's MODEL (keep build mode)

Models live in **`models.jsonc`** at the main checkout's root — never
`opencode.jsonc`. First apply "Model group determination" to pick
`$GROUP`. The group has one orchestrator ref (you) and one balance ref
(every dispatched session: workers, the landing session, reviewers,
watchers). Before any batch work, switch **your own session's model** to
the group's orchestrator ref so all orchestration reasoning runs on it.

**Model only — the session's agent/mode stays `build`.** Never switch the
agent to `plan`: that is a different thing (the read-only plan mode) and
would make this session unable to run tools. `POST /api/session/{id}/model`
changes only the model, so the agent is untouched. The switch applies to
subsequent turns.

```sh
cd "$(git rev-parse --show-toplevel)"   # config + sessions are location-scoped

# Your own session id: the most recently updated session RIGHT NOW —
# this very turn is updating it:
opencode api get /api/session \
  | jq -r '.data | sort_by(.time.updated) | reverse | .[0] | .id'   # -> $SELF

# The model refs from models.jsonc (strip // comments, then parse):
MODELS=$(sed 's://.*$::' models.jsonc)
GROUP=main    # chosen by the "Model group determination" section
if [ "$GROUP" = oc ]; then
  COMPLEX_REF=$(printf '%s' "$MODELS" | jq -r '.oc.main')       # the orchestrator (you)
else
  COMPLEX_REF=$(printf '%s' "$MODELS" | jq -r '.main.complex')  # the orchestrator (you)
fi
BALANCE_REF=$(printf '%s' "$MODELS" | jq -r --arg g "$GROUP" '.[$g].balance')  # workers + landing + reviews + watchers

opencode api post /api/session/$SELF/model \
  --data "$(jq -n --arg ref "$COMPLEX_REF" \
    '{model:{providerID:($ref|split("/")[0]), id:($ref|split("/")[1])}}')"
```

Sanity-check `$SELF` against the session list if several sessions were
touched in the same second. If `models.jsonc` is missing/unreadable or
the switch fails, record it in the run log and continue on the current
model — do not block the batch on this.

### 1. Collect the plan

Identify the plan to execute, in this order:

1. The plan most recently produced in **this conversation** (e.g. by a
   plan agent or a previous discussion).
2. The newest obvious plan document (`~/.opencode/plan/`, `rfc/`,
   `docs/`, `plans/`, `*.plan.md`, TODO files) — pick the most recently
   modified if several.

Read the plan's `## Execution graph` (task IDs, waves, declared file
scopes, `depends on`, `relay facts`) and every `### Task <id> — <title>`
brief. For each task capture verbatim: `id`, `title`, declared file
scope, dependencies, relay facts, and the FULL task brief (law excerpt,
current facts, acceptance criteria, tests/gates, out-of-scope). Also
capture the plan's `## Gates` section (the landing runs it verbatim) and
its plan milestone/phase name for context. If the plan has no execution
graph (legacy plan), extract ordered phases/steps and derive tasks in
step 1s.

If no plan is found, abort and report. If boundaries/order are
ambiguous, split best-effort and record your assumptions.

### 1s. Derive and verify the swarm schedule (you — before any session exists)

The plan's execution graph is the starting swarm schedule; the run-log
schedule is what actually dispatches. Validate it against the repo and
amend it where reality differs (stale paths, renamed files, new
overlaps, a missing split): record every amendment and its reason in
the run log. Read the repo in the main checkout — reading is free; only
writing is forbidden there.

1. **Enumerate/confirm tasks**: use the plan's task IDs and briefs when
   they are coherent; split any task that is still a bundle of
   independent concerns into smaller tasks along file/module boundaries;
   merge micro-tasks that share a single file. A task that is inherently
   serial stays ONE task. Capture each task's full brief verbatim
   (acceptance criteria, paths, spec excerpts — everything).
2. **Verify declared file scopes**: inspect the repo (`rg`, `ls`, file
   reads) for every task's declared scope; verify two tasks in the same
   wave have **disjoint** scopes. Overlap means split at a clean file
   boundary or move one task to a strictly later wave. A stale path in
   the plan is an amendment to record, not a silent edit.
3. **Build the dependency order**: task B depends on A when B consumes
   what A lands (a type, API, function, fixture, pinned number, doc
   page) or touches files A touches. Dependencies force B into a
   strictly later wave. Plan milestone boundaries are not automatically
   dependencies — if two milestones' tasks are independent with
   disjoint scopes, they may share a wave. When B only needs a
   sibling's FACTS mid-flight (names, pinned numbers, landed
   interfaces), keep them in the same wave and arm a relay note (4p)
   with the exact fact from the plan's `relay facts`; if the plan did
   not name it, author the relay note yourself or serialize.
4. **Pack waves for a swarm**: walk the dependency DAG topologically;
   each wave is the full set of ready tasks, 2–4 per wave as the sweet
   spot (a wave's tasks share one machine — more than four concurrent
   build trees need a recorded reason). Serialize only when no second
   ready task exists or all ready tasks share a file scope; a one-task
   wave records why.
5. **Swarm-readiness check (gate)**: before dispatch verify every task
   in the wave has (a) a standalone prompt-ready brief, (b) a disjoint
   declared scope, (c) no same-wave mid-flight dependency, (d) any
   cross-task fact named as a relay note. If any check fails, amend the
   schedule/wave — do not dispatch overlapping or coupled siblings.
6. **Record the schedule in the run log** as a table before dispatch:
   `wave | task | title | declared file scope | depends on | relay facts | plan source`.
   Record every assumption (a derived scope, a reordering, a split the
   plan did not spell out) beside it.

The schedule is a proposal the orchestrator may amend mid-batch when a
landed wave changes reality (a new file needed, a dependency discovered):
amend, record the reason, and continue. Waves still run strictly
sequentially; all tasks inside a wave run in parallel.

### 2. Run log

Every batch run gets its OWN scratch directory — several batches can run
on one machine at the same time, and a fixed path would have them
clobber each other's run logs and payload files. Name it after THIS
orchestrating session, whose id is unique on the machine (timestamp+pid
fallback when the env var is empty), and carry the resolved `$SCRATCH`
value into every later payload command:

```sh
SCRATCH=/tmp/opencode/rut-${OPENCODE_SESSION_ID:-batch-$(date +%Y%m%d-%H%M%S)-$$}
mkdir -p "$SCRATCH"   # the run log AND every payload file live here — per-run
```

Create `$SCRATCH/run.md` and record, as you go: the plan source, the
verified execution graph/wave schedule, every autonomous decision and
schedule amendment (with reason), the branch and each `task → slot →
session` map, each wave's result, and the landing. The final report is
generated from this and names the run log's `$SCRATCH` path. Give it a
**NEW FINDINGS** section, filled after every wave (4f).

### 3. Preconditions — the main checkout, the branch, the slots

`$ROOT` is the main checkout (this session's cwd). It stays on `main`
for the whole batch, and nothing below writes a file in it: the batch
lives on the remote branch and in the slots.

```sh
ROOT=$(git rev-parse --show-toplevel)                   # the main checkout; record it
git -C "$ROOT" branch --show-current                    # MUST print "main" (policy table)
git -C "$ROOT" fetch origin main                        # failed fetch / no origin: policy table
git -C "$ROOT" rev-list --left-right --count main...origin/main   # left (ahead) MUST be 0
BASE=$(git rev-parse origin/main)                       # record as $BASE — the batch is cut from here
git -C "$ROOT" cat-file -e "$BASE:.opencode/skills/batch-plan-impl/scripts/wt-sync.mjs"   # the slots carry it (committed on main)
command -v node >/dev/null                                             # and can run it
SLUG=<the plan's semantic slug>                         # the plan file's basename without .md (law-named);
                                                        # a plan that lives only in the conversation: its title/law,
                                                        # lowercase alphanumerics and '-'
BRANCH=batch-plan-impl/$SLUG                            # already on the remote → policy table (a running or stopped batch owns it)
ls -d "$ROOT"/.worktrees/w* 2>/dev/null                 # the pool as it stands — record it in the run log
git -C "$ROOT" push origin "$BASE:refs/heads/$BRANCH"   # the branch now exists remotely, at main's tip
git -C "$ROOT" fetch -q origin "$BRANCH"
git -C "$ROOT" status --porcelain                       # the user's own state — recorded, never touched
df -h "$ROOT"                                           # each slot carries its own target/ (gigabytes)
nproc; awk '/^MemAvailable:/{print int($2/1048576)" GB available"}' /proc/meminfo   # the build budget
mkdir -p "$SCRATCH"
```

No local branch is created and nothing is checked out: `origin/$BRANCH`
is the only spelling of the batch branch anyone uses. A new machine has
no pool yet — the listing prints nothing, and the first claim adds
`w1` (cold by design). Record `$ROOT`, `$BASE`, `$BRANCH`, the pool
listing, the main checkout's status, disk and the machine budget in the
run log.

**Slots.** A slot is one of the persistent pooled worktrees
`.worktrees/w1`, `w2`, … — named for the pool, never created per slug —
each keeping its own `target/` for as long as it exists. A batch claims
free slots and releases them; it never creates a slot and never removes
one. The first batch on a machine pays a cold build; every later one
starts warm.

**The claim (you).** A slot is FREE iff it is unlocked and clean. Claim
in this order — the claim precedes the session: lock naming the task,
`wt-sync init` (the batch branch, re-recorded at every claim), create
the session in the slot, re-lock naming the session, dispatch. A locked
slot is never claimed; a dirty unlocked slot is skipped and reported,
never reset; no free slot → add `w<k+1>` at `origin/main` (policy
table).

```sh
WT_SYNC=$ROOT/.opencode/skills/batch-plan-impl/scripts/wt-sync.mjs

# CLAIM a free slot: unlocked and clean (locked slots are never claimed)
for wt in "$ROOT"/.worktrees/w*; do
  locked=$(git -C "$ROOT" worktree list --porcelain | awk -v w="$wt" '$1=="worktree"{f=($2==w)} f && /^locked/{print "yes"}')
  [ "$locked" = yes ] && continue
  [ -n "$(git -C "$wt" status --porcelain)" ] && { echo "dirty unlocked slot: $wt — skipped, reported"; continue; }
  WT="$wt"; break
done                                                        # none free → policy table: add w<k+1> at origin/main
node "$WT_SYNC" init "$WT" "$BRANCH"                              # the batch branch, recorded in the slot
node "$WT_SYNC" owner "$WT" "$BRANCH - Wave <n>: Task <id>"       # the claim (locked before any session exists)
SID=$(opencode api post /api/session --data "$(jq -n --arg t "Wave <n>: Task <id> — <title>" --arg d "$WT" --arg m "$MODEL_JSON" '{title:$t,location:{directory:$d},model:($m|fromjson)}')" | jq -r '.data.id')
node "$WT_SYNC" owner "$WT" "$BRANCH - Wave <n>: Task <id> - session $SID"   # the owner, named
```

**The worker prepares its slot.** The first step of every task prompt is
the worker's own — spelled once here, carried verbatim by every
dispatched prompt (the landing round runs the same onto `origin/main`):

```sh
git fetch -q origin && git reset -q --hard origin/<BRANCH> && git clean -fdq
test -z "$(git status --porcelain)" && test "$(git rev-parse HEAD)" = "$(git rev-parse origin/<BRANCH>)"
```

run with the shell inside the slot: it puts the slot at the tip of the
batch branch — main when the batch begins, the branch tip (carrying
siblings' landed commits) later. `git clean -fdq` removes untracked
files and keeps ignored ones, so the slot's warm `target/` survives. A
retry keeps the attempt's unpushed commits instead: its prompt's step 1
is `git reset -q --hard HEAD && git clean -fdq`. The orchestrator runs
no git inside a claimed slot.

Never create a worktree inside another worktree and never check out
`$BRANCH` anywhere. A slot is claimed and released, never removed — the
pool outlives every batch (4h releases; nothing prunes). Record the
wave's `task → slot → session` map in the run log.

Resolve the model refs from `models.jsonc` (`$ROOT/models.jsonc`) —
re-run the resolution from step 0 (`models.jsonc` can change mid-batch).
Every dispatched session — workers, the landing session, reviewers,
watchers — pins `$BALANCE_REF`; only this orchestrator session runs
`$COMPLEX_REF`:

```sh
# $BALANCE_REF from the step-0 resolution (re-checked NOW) — EVERY dispatch:
#   $MODEL_JSON = {"providerID":"${BALANCE_REF%%/*}","id":"${BALANCE_REF##*/}"}
#   $MODEL_REF  = $BALANCE_REF
# (the orchestrator's own session already runs $COMPLEX_REF — step 0)
```

### 4. Per wave (loop n = 1..N over the run-log wave schedule)

A wave with one task uses this single-session flow directly; a wave with
several tasks fans out per 4p — claim one slot per task, then dispatch
ALL task sessions of the wave in parallel, never one after another. Use
the plan task's stable `<task id>` in titles/prompts; keep the `<n>` wave
number in the commit prefix. Before dispatching, record the wave's base:

```sh
git -C "$ROOT" fetch -q origin "$BRANCH"
WAVE_BASE=$(git -C "$ROOT" rev-parse "origin/$BRANCH")   # the wave's diff is $WAVE_BASE..<tip>
```

#### a. Compute the build budget, claim a free slot, create the session (you)

The wave's sessions build concurrently on one machine; each cargo
command in a dispatched prompt carries its share (~2 GB per rustc job,
the cores split evenly; never below 2):

```sh
W=<tasks in this wave>
NPROC=$(nproc)
AVAIL_GB=$(awk '/^MemAvailable:/{print int($2/1048576)}' /proc/meminfo 2>/dev/null || echo 16)
CAP=$(( AVAIL_GB / 2 )); [ "$CAP" -gt "$NPROC" ] && CAP=$NPROC; [ "$CAP" -lt 1 ] && CAP=1
JOBS=$(( CAP / W ));    [ "$JOBS" -lt 2 ] && JOBS=2        # e.g. 32 threads, 128 GB, 4 tasks → 8
```

The env var overrides the workspace's plain-build cap (`.cargo/config.toml`
`[build] jobs`), so a one-task wave's session and the landing build with
the whole budget as before.

Claim a free slot (step 3's claim block) — the session is created inside
that block, with `location.directory` set to the slot's absolute path
(REQUIRED) and the balance ref re-resolved right before it; the block
answers `$SID`.

Extract `$SID` via `jq '.data.id'`, then `wt-sync owner` re-locks the
slot naming the session — the slot has been locked since the claim
(step 3's claim block) and stays locked until the batch's cleanup
releases it; a locked slot refuses removal and pruning, and that refusal
is how anyone learns it is in use:

```sh
node "$WT_SYNC" owner "$WT" "Wave <n>: Task <task id> - session $SID"   # the slot's lock names its owner (ASCII)
```

`model` pins the chosen group's balance ref explicitly (re-resolved per
dispatch); do not rely on inheritance.

The title matters twice: the client's session chip shows it (`@<title>`),
so every session gets a descriptive one at creation —
`Wave <n>: Task <id> — <title>` for workers, `Watch wave <n> (<ids>)` /
`Review wave <n> (<ids>)` for the watch and review subagents. Record each
session's id at once in the run log's wave entry (role, task, id), and
report each session to the user as its own line — role/task, then the id
in an inline code span — never as a bare id in a table cell.

#### b. Dispatch the task prompt (you)

Write the task prompt to a payload file under `$SCRATCH` (never
interpolate raw text into `--data`), then dispatch and record the
admission timestamp:

```sh
# $SCRATCH/phase<n>.txt content:
#   You are implementing task <task id> of wave <n> of the approved plan in
#   this repository. Sibling sessions are working in parallel on the OTHER
#   tasks of this wave, each in its OWN worktree — you never see their files.
#
#   Your worktree: <abs slot path>
#   (a pooled git worktree, CLAIMED for you — locked, yours; your shell
#   opens here and every path below is relative to it)
#   The main checkout (<abs main checkout path>) and every other
#   `.worktrees/*` directory are NOT yours: never cd into them, never read
#   or write them, never run git there.
#
#   <detail — the task brief from the plan, self-contained>
#
#   Declared file scope — you may edit ONLY these paths:
#     <declared file scope>
#   Sibling tasks in this wave (their scopes — do not touch them):
#     <sibling task ids and scopes, or "none">
#   Relay facts available from siblings (if any):
#     <facts, or "none">
#
#   Steps:
#   1. Your worktree is a pooled slot another task used before you — its
#      `target/` is warm; put it at the branch tip yourself:
#         git fetch -q origin && git reset -q --hard origin/<BRANCH> && git clean -fdq
#         test -z "$(git status --porcelain)" && test "$(git rev-parse HEAD)" = "$(git rev-parse origin/<BRANCH>)"
#      If that verification fails, STOP and report.
#
#   Rules:
#   - Implement ONLY this task. Do not start or anticipate other waves.
#   - Stay inside your worktree and within the declared file scope. If the
#     task cannot be done within it, stop and report WHY in your final
#     summary instead of editing outside the scope.
#   - Your worktree is CLAIMED for you (locked, yours); if it is missing
#     or not where this prompt says, STOP — never create, move or
#     re-register a worktree yourself. Resetting it, as step 1 says, is
#     yours to do.
#   - Work within this repo. Keep changes minimal and consistent with
#     existing code.
#   - Build budget — this wave shares the machine: prefix EVERY cargo
#     command with `CARGO_BUILD_JOBS=<jobs>`
#     (e.g. `CARGO_BUILD_JOBS=<jobs> cargo nextest run -p <crate> --test <suite>`).
#   - Run only tests directly related to this task's changes when needed;
#     NEVER run the full test suite.
#   - Stage by EXPLICIT PATH only (`git add <own files>`); commit the staged
#     set only after confirming it contains ONLY your scope
#     (`git diff --cached --stat`).
#   - When done, commit ALL your changes with subject:
#     "phase(<n>): <task id> — <title>" (plus a short body listing what was done).
#   - LAND with the one landing script — never a hand-typed push:
#         node .opencode/skills/batch-plan-impl/scripts/wt-sync.mjs push
#     exit 0 = your commits are on the shared branch (a sibling that landed
#     first was replayed under you automatically);
#     exit 3 = CONFLICTS with a sibling — it lists the paths: resolve each so
#     BOTH intents survive (yours and the sibling's), `git add` them, and run
#     the same command again; any other exit: read its message and follow it.
#     A task is only done when `wt-sync push` exited 0.
#   - Finish with a summary: what changed, files touched, test/build results,
#     and NEW FINDINGS — defects or inconsistencies you noticed OUTSIDE this
#     task's scope (file:line + one line each, with the evidence; do not fix
#     them), or "none".

jq -n --rawfile text "$SCRATCH/phase<n>.txt" '{text:$text}' \
  > "$SCRATCH/phase<n>.json"

opencode api post /api/session/$SID/prompt \
  --data "$(cat "$SCRATCH/phase<n>.json")"
# record .data.time.created as $SINCE (epoch ms)
```

#### c. Spawn the watch subagent (you)

One subagent (subagent tool, `general` agent, foreground — waves are
sequential), pinned to the balance model (`model: "$BALANCE_REF"` —
the chosen group's balance ref — in the subagent tool call). Fill only
these placeholders: `$ROOT`, `$SID`, `$WT`, `$SINCE` (number),
`$WAVE_BASE`, `<n>`, `<task id>`. Send exactly this small prompt:

```text
Watch worker for a headless OpenCode session. Observe and report ONLY — never
create sessions, send prompts, edit files, or change git state.

Context:
- Main checkout (never cd there): $ROOT
- Session id: $SID   (prompt already dispatched — do not touch it)
- Its worktree: $WT   (every git / wt-sync command runs here)
- Wave base commit: $WAVE_BASE ; expected commit subject prefix: "phase(<n>): <task id> "
- Prompt admitted at epoch ms: $SINCE

WATCH — repeat until finished (each step is its own shell call):
  sleep 60
  opencode api session.message.list \
    --param sessionID="$SID" --param order=desc --param limit=1 \
    | jq -e '.data[0].type=="idle" and .data[0].time.created > $SINCE' >/dev/null
  exit 0 => loop finished (DONE)
- Newest message `idle` after $SINCE means the agent loop finished.
- Do NOT use /api/session/active — it does not track headless sessions.
- STALLED if the newest message id stops changing for 20 consecutive polls
  while not idle.   TIMEOUT after 240 polls (~4h) with no idle.

ON DONE, collect:
1. Outcome:
   opencode api session.message.list \
     --param sessionID="$SID" --param order=desc --param limit=5 \
     | jq -r '.data[] | select(.type=="idle") | .outcome'     # want: succeeded
2. Landed state (in the worktree — wt-sync finds its worktree from the cwd,
   so always cd first):
   (cd "$WT" && node .opencode/skills/batch-plan-impl/scripts/wt-sync.mjs status)
     # want: LANDED: yes (DIRTY: no, REBASING: no, AHEAD: 0); record HEAD, TIP, LOCKED and OWNER
   git -C "$WT" log --oneline --grep="^phase(<n>): <task id> " "$WAVE_BASE..HEAD"   # its own commits
3. Final assistant summary:
   opencode api session.message.list \
     --param sessionID="$SID" --param order=desc --param limit=15 \
     | jq -r '[.data[] | select(.type=="assistant")][0]
              | [.content[] | select(.type=="text") | .text] | join("\n")'

RESPOND with exactly this and nothing else:
STATUS: DONE | STALLED | TIMEOUT
OUTCOME: <idle outcome or "n/a">
COMMITS: <hashes + subjects matching the prefix, or "none">
LANDED: <yes/no — wt-sync status LANDED line>
OWNER: <wt-sync status OWNER line>
DIRTY: <yes/no — wt-sync status DIRTY line>
HEAD: <the worktree's HEAD sha>
SUMMARY: <final assistant text, max ~30 lines>
NEW FINDINGS: <the worker's NEW FINDINGS lines, verbatim; or "none">
```

#### d. Plan-alignment review loop (review subagent — chosen group's balance ref)

Once the watcher reports DONE and the mechanical gates hold (≥1 own
commit, `LANDED: yes`, `DIRTY: no`, outcome succeeded), find the **tip
slot** — the slot whose HEAD is the branch tip (the last task to land;
it holds the whole wave's diff):

```sh
git -C "$ROOT" fetch -q origin "$BRANCH"
TIP=$(git -C "$ROOT" rev-parse "origin/$BRANCH")
for wt in "$ROOT"/.worktrees/w*; do
  [ "$(git -C "$wt" rev-parse HEAD)" = "$TIP" ] && REVIEW_WT=$wt
done
```

Dispatch a **review subagent** (subagent tool, `general` agent,
foreground) pinned to `$BALANCE_REF` — the chosen group's balance ref,
like every dispatched session. The reviewer is read-only: it reads
files and runs `git diff/log/show` and related builds/tests ONLY inside
`$REVIEW_WT`, and never edits, commits, pushes, lands, touches the main
checkout or another slot, or messages any session.
The reviewer reads the repo's coding laws itself: the prompt names the
path of `.opencode/skills/coding-rule/SKILL.md` and none of its content —
the orchestrator never pastes the laws into a prompt (the skill file is
their one home).

Build the payload with `jq -n --rawfile` into `$SCRATCH/review<n>-r<k>.txt`
(`k` = review round, starting at 1). Fill: `$ROOT`, `$REVIEW_WT`,
`$WAVE_BASE`, `$TIP`, `<n>`, `<title>`, `$JOBS`, the wave's FULL plan
text and task briefs (verbatim), and for rounds k>1 the prior findings.
Send exactly this:

```text
You are a plan-alignment reviewer for wave <n> of an approved plan. Observe
and report ONLY — never edit files, commit, push, land, or message any session.

Context:
- Main checkout (never cd there): $ROOT
- The repo's coding laws: READ THEM YOURSELF, before the diff —
  $REVIEW_WT/.opencode/skills/coding-rule/SKILL.md (the review laws)
  beside $REVIEW_WT/AGENTS.md's "Precision" section. This prompt restates
  none of them.
- Review worktree: $REVIEW_WT — clean, checked out at the wave tip $TIP.
  Read files and run git / cargo ONLY here; prefix every cargo command with
  CARGO_BUILD_JOBS=<jobs>.
- Wave diff to review: git -C $REVIEW_WT diff $WAVE_BASE..HEAD
  (commit list: git -C $REVIEW_WT log --oneline $WAVE_BASE..HEAD)
- Task scope (parallel tasks only): <each task's declared file scope, or "whole wave">
- Wave <n> — "<title>" — FULL plan text and task briefs (the contract):
  <detail>
- Prior review rounds (rounds 2+): <prior HIGH findings, or "none — first round">

REVIEW (read-only):
1. Read $REVIEW_WT/.opencode/skills/coding-rule/SKILL.md and $REVIEW_WT/AGENTS.md's
   "Precision" section first — they are the laws the diff is held to.
2. Read the diff and every file it touches; check the implementation against
   the plan text ABOVE — every acceptance criterion, path, name, and spec
   point must be honored or consciously superseded by the plan's own text.
3. Hold every function, constructor, module, field and door the diff adds
   or moves against the laws you read: for a violation name the law, the
   shape you see, and the shape the law asks for.
4. Run only build/tests directly related to the diff if needed; NEVER run
   the full test suite.
5. Classify every problem:
   - HIGH: plan misalignment (missing, contradicted, or silently reinterpreted
     plan text; an edit outside the task's declared scope), a violation of a
     coding law or of the Precision rules in the wave's diff, or any
     correctness, data-loss, security, or breaking-regression issue.
   - MINOR: style, naming, nice-to-haves — record but do NOT gate on these.
   A defect you notice OUTSIDE the wave's scope is a FINDING, not a verdict
   item: list it with file:line and the evidence you saw — you never fix it,
   and it never changes VERDICT.

RESPOND with exactly this and nothing else:
VERDICT: ALIGNED | NOT_ALIGNED
HIGH: <numbered list, each with file:line and a one-line fix hint, or "none">
MINOR: <short list or "none">
FINDINGS: <defects noticed OUTSIDE the wave's scope — file:line + one line each + the evidence; or "none">
SUMMARY: <max ~15 lines>
```

**Loop** — the wave passes review ONLY on `VERDICT: ALIGNED` **and**
`HIGH: none`. Otherwise (round k did not pass):

1. Write `$SCRATCH/fix<n>-r<k>.txt` — a fix-round prompt for the SAME
   working session `$SID`: state that the wave is implemented but the
   plan-alignment review found gaps, embed the reviewer's `VERDICT` +
   `HIGH` list **verbatim** (MINOR items may be attached as optional),
   and instruct: resolve every HIGH item, stay within the task's scope
   and its own worktree, commit as `phase(<n>): <task id> — review fixes
   (round <k>)`, then land with `wt-sync push` (same exit-code rules as
   the original task prompt).
2. Dispatch it via `POST /api/session/$SID/prompt`, record the new
   `$SINCE`, spawn a fresh watcher (step 4c), and when it reports DONE
   re-run this review step as round k+1 with the updated prior-findings
   history (recompute the tip slot — a fix round moves the tip).
3. Repeat — the loop has no iteration cap and exits ONLY on
   `VERDICT: ALIGNED` + `HIGH: none`. One anti-deadlock guard: if a fix
   round produces an empty diff / no new commit, or two consecutive
   rounds return an identical `HIGH` set, treat the wave as STALLED
   (policy table) — retry the round once, else stop the batch and record.

In a PARALLEL wave (4p): run ONE review subagent for the whole wave once
ALL tasks are green, listing each task's declared scope in the prompt;
group the `HIGH` findings by scope and run a fix round on EACH affected
task's session (new `$SINCE` + fresh watcher per session), then
re-review. The wave's review closes when NO scope has open HIGH items.

#### e. Review and continue (you)

Wave succeeded only when ALL hold: every task `STATUS: DONE`, `OUTCOME:
succeeded`, at least one own commit, `LANDED: yes`, `DIRTY: no`, **and
the review loop of 4d has closed** (`VERDICT: ALIGNED`, `HIGH: none`).
Then leave the sessions as-is, record the wave's findings (4f), record
main drift (4g), and start the next wave (back to 4a — the same slots
are claimed again).

Otherwise (FAILED / STALLED / TIMEOUT): retry ONCE per policy (fresh
session, same slot — the retry prompt's step 1 is
`git reset -q --hard HEAD && git clean -fdq`, which keeps the attempt's
unpushed commits; same prompt; interrupt first if stalled). Retry
succeeds → continue. Retry fails too →
**stop the batch** and go to the final report. In a parallel wave, retry
only the failed TASK; the wave completes when ALL tasks are DONE +
succeeded + landed + clean. However a wave ends — landed, stopped,
retried or was skipped — its findings are recorded (4f) before anything
else starts.

#### f. Record new findings (you)

Before the next wave starts — after EVERY wave end, including one that
stopped, was retried or was skipped — append to the run log's **NEW
FINDINGS** section everything the wave surfaced that no plan in the batch
covers. Three sources: the worker's summary (its NEW FINDINGS lines, plus
anything it reported under a premise shift or as unresolved), the
reviewer's FINDINGS lines and the MINOR items that name a real defect, and
what you verified yourself while checking their reports (read in the slot
where the evidence lives — never edit).

One entry per finding, numbered `F<n>`:

- where it was found — the wave/task, `file:line`;
- the evidence — a reproduction (the commands and their output) or the
  quoted lines;
- what makes it a finding — which two things disagree, or what a user
  loses;
- whether it blocks the batch (it almost never does) and, if not, its
  candidate home: a queued plan, a follow-up clean-up, or a ruling the
  user must make.

Verify before recording — a finding you did not see yourself is a claim:
run it, read it, or mark it "unverified". Write "none" in the wave's log
entry when the wave surfaced nothing. The final report lists them (step
5). A finding is never fixed inside the batch: fixing one needs a plan —
propose it in the run log's follow-up list, and write that plan only when
the user asks.

#### g. Record main drift (no rebase)

The batch branch is append-only: it is never rebased onto main mid-batch
(a rewrite would invalidate every live slot and break the workers'
fast-forward pushes). After a green wave, fetch and record:

```sh
git -C "$ROOT" fetch -q origin main
git -C "$ROOT" rev-list --count "$BASE..origin/main"    # commits main gained since the batch was cut
```

Drift is a number in the run log and a line in the landing prompt (4h):
it is resolved once, when the branch is squash-merged. Nothing else
happens here.

#### h. Landing (after the FINAL wave) — one squash commit on `main`, then `ff main`

Runs once, after the FINAL wave's review loop has closed (4e) and its
findings are recorded (4f). The landing is a worker round in the warmest
slot, then three mechanical acts by the orchestrator: verify,
fast-forward, clean up.

**Prepare.** Pick the tip slot (HEAD == `origin/$BRANCH`, clean — the
slot the last review read); the orchestrator only records — the landing
session puts the slot at latest main itself (its prompt's first step),
and the slot keeps its warm `target/`:

```sh
LAND=$REVIEW_WT
test -z "$(git -C "$LAND" status --porcelain)"          # the tip slot is clean — picked, never prepared
git -C "$ROOT" fetch -q origin main "$BRANCH"
PRE_MAIN=$(git -C "$ROOT" rev-parse origin/main)        # record
TIP=$(git -C "$ROOT" rev-parse "origin/$BRANCH")        # the batch's last reviewed state
DRIFT=$(git -C "$ROOT" rev-list --count "$BASE..$PRE_MAIN")   # what main gained meanwhile
# the landing builds alone: the whole build budget (4a's formula with one task)
NPROC=$(nproc)
AVAIL_GB=$(awk '/^MemAvailable:/{print int($2/1048576)}' /proc/meminfo 2>/dev/null || echo 16)
CAP=$(( AVAIL_GB / 2 )); [ "$CAP" -gt "$NPROC" ] && CAP=$NPROC; [ "$CAP" -lt 1 ] && CAP=1
JOBS=$CAP
```

The squash message: if the invocation carried one, write it verbatim to
`$SCRATCH/squash-msg.txt` (the landing prompt forbids editing it);
otherwise leave the file absent — the landing session authors it under
the git-end message law (below).

Create the landing session (`Wave <N>: landing — squash-merge into
main`; `location.directory` = `$LAND`; balance ref). The landing session
works in that slot, so by the law its lock names that session —
`Wave <N>: landing - session $SID` (the previous owner is replaced):

```sh
node "$WT_SYNC" owner "$LAND" "Wave <N>: landing - session $SID"   # the landing session owns the landing slot
```

Then dispatch the landing prompt below, record `$SINCE`, and spawn a
watcher exactly as in 4c with `$WT` = `$LAND` and the subject-prefix
`--grep` dropped — `git -C "$LAND" log --oneline "$BASE..HEAD"` lists the
one landing commit.

```text
Wave <N> landed and passed review — you land the batch on main. This is a
landing round: no new features, no refactors.

Your worktree: <abs LAND path> — a pooled slot (locked, yours); it sits
at the batch tip where its last review left it, and its `target/` is warm.
FIRST STEP — reset hard to latest main yourself (the orchestrator left it
where the review read it):
  git fetch -q origin && git reset -q --hard origin/main && git clean -fdq
  test -z "$(git status --porcelain)" && test "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)"
(<PRE_MAIN> is that sha.) If the slot is missing or that verification
fails, STOP and report — never create, move or re-register a worktree
yourself.
The batch branch: origin/<BRANCH> (tip <TIP>).
The plan it lands: <title> — <plan path>.
The main checkout (<abs main checkout path>) and every other `.worktrees/*`
directory are NOT yours: never cd into them, never run git there.

Landing script (every git landing move — never a hand-typed push):
  node .opencode/skills/batch-plan-impl/scripts/wt-sync.mjs land <scratch>/squash-msg.txt
      squash-merges origin/<BRANCH> into ONE commit on top of origin/main.
      exit 3 = CONFLICTS (main moved since the batch was cut: <DRIFT> commits) —
      it lists the paths: resolve each so BOTH intents survive (main's change
      AND the batch's), `git add` them, run the same command again.
  node .opencode/skills/batch-plan-impl/scripts/wt-sync.mjs push-main
      verifies HEAD is exactly one commit over origin/main and pushes it.
      exit 5 = main moved under you → then `wt-sync rebase-main`
      (exit 3 = conflicts: resolve, re-run), then the gates, then push-main.

The squash message — <the invocation's: "<scratch>/squash-msg.txt is the
message: use it verbatim, do not edit it." | otherwise: "write
<scratch>/squash-msg.txt BEFORE landing, from the batch's CHANGE: read
`git log --format='%h %s' origin/main..origin/<BRANCH>` (evidence of
intent, consulted second) and the combined diff `git diff --stat
origin/main...origin/<BRANCH>` plus the diffs that carry the mechanism —
where a commit message claims something the diff does not show, the diff
wins. ONE subject line in the repo's `type(scope): the law — summary`
convention naming the mechanism the batch delivers, then a body stating
what IS after the batch — the landed shape and behavior, every statement
traceable to the combined diff. NEVER a recount of the branch's history:
no per-commit bullets, no 'then/finally' prose — the squash REPLACES
that history.">

Steps:
1. Reset hard to latest main (your slot arrives at the batch tip; the
   warm `target/` survives the clean):
      git fetch -q origin && git reset -q --hard origin/main && git clean -fdq
      test -z "$(git status --porcelain)" && test "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)"
2. (Message, when it is yours to write.)
3. `wt-sync land <scratch>/squash-msg.txt` — exit 3 → resolve → run it again.
4. Gates: run exactly the plan's `## Gates` commands over the merged tree,
   each with `CARGO_BUILD_JOBS=<jobs>` — NEVER the full test suite — and keep
   the EVIDENCE of each run (a gate without its log did not happen):
       set -o pipefail; <command> 2>&1 | tee <scratch>/gate-<k>.log; echo "exit=$?" | tee -a <scratch>/gate-<k>.log
   <the plan's Gates section, verbatim>
   A red gate caused by the merge (or by main's drift meeting the batch) is
   yours to fix minimally: edit, `git add`, `git commit --amend --no-edit`
   (the landing stays ONE commit), re-run. A red gate that predates the merge
   or lies outside the batch's change is NOT yours: stop and report it —
   leave the worktree as it is; nothing is pushed.
5. `wt-sync push-main` — exit 5 → `wt-sync rebase-main` → the gates again →
   `wt-sync push-main`.
6. Summary: the landing sha; what main brought in (<DRIFT> commits, one line
   each subject); conflicts resolved (one line each on how both intents
   survived); each gate command and its result; then a block
   `SQUASH MESSAGE:` followed by the final commit message verbatim; and NEW
   FINDINGS — defects OUTSIDE the batch's scope (file:line + one line + the
   evidence; do not fix), or "none".
```

**Verify (mechanical, read-only in the main checkout).** When the
watcher reports `DONE` / `succeeded` / `LANDED: yes` (the landing commit
is its slot's HEAD):

```sh
git -C "$ROOT" fetch -q origin
LAND_SHA=$(git -C "$LAND" rev-parse HEAD)
test "$(git -C "$ROOT" rev-parse origin/main)" = "$LAND_SHA"    # main is exactly the gated commit
test "$(git rev-list --parents -1 "$LAND_SHA" | wc -w)" = 3      # one parent: a plain squash, no merge
test -z "$(git -C "$LAND" status --porcelain)"                   # nothing left behind
for log in "$SCRATCH"/gate-*.log; do                             # one log per gate of the plan, each green
  printf '%s: %s\n' "$(basename "$log")" "$(tail -1 "$log")"    # every line must read exit=0
done
git -C "$ROOT" log -1 --format='%h %s' origin/main              # record; the body is the report's
```

A gate of the plan without its log, or a log not ending in `exit=0`,
means the landing is NOT verified: nothing is fast-forwarded — treat it
as a failed landing (policy table).

**ff main** — the one write in the main checkout, and the user's own
command:

```sh
git -C "$ROOT" merge --ff-only origin/main      # "ff main"
```

Refused (policy table): record "ff main pending" with the output; never
stash, reset, or switch anything there.

**Clean up (success path only).** The batch's tree lives on `main` and
its branch has served its purpose (git-end's law for an ended branch).
Its slots are RELEASED — unlock only, no removal: the warm `target/`
each slot keeps is the point, the pool outlives the batch and the next
one on this machine starts warm:

```sh
git -C "$ROOT" push origin --delete "$BRANCH"    # the batch branch dies; its last tip ($TIP) is in the report
for wt in <the batch's slots>; do git -C "$ROOT" worktree unlock "$wt"; done   # from the run log's task → slot → session map
```

A refused branch deletion (a protected ref, a network fault) is recorded
with its first line and the tip `$TIP` — the user removes it by hand.
An unlock that fails (`not locked`) is recorded verbatim, the same way.
A stopped batch releases nothing: its slots stay locked, each naming its
last owner — the recovery point. Then the final report.

### 4p. Parallel waves (a wave with several tasks)

Whenever the schedule (step 1s) packs several tasks into one wave —
whether the plan split them or the orchestrator derived the split:

1. **Fan out**: one claimed slot per task (4a, same pinning), each prompt
   carrying: the task's full text, its DECLARED FILE SCOPE, the list of
   sibling scopes (so a task recognizes expected foreign commits), and
   the wave's build budget (related tests only — never the full suite).
   Dispatch all prompts together — tasks in a wave run in parallel.
2. **One watcher for all**: spawn a single subagent that polls every
   task session each cycle (sleep 60 → check each newest message) and
   completes when ALL are idle after their SINCE timestamps. Its report
   is per-task: STATUS/OUTCOME/COMMITS/LANDED/OWNER/DIRTY/HEAD/SUMMARY, each
   verified in that task's own slot.
3. **Relay protocol (the information swap)**: at spawn time the
   orchestrator may arm the watcher with relay notes — each note =
   trigger (task X finished) + payload (an ORCHESTRATOR-AUTHORED context
   note for task Y, e.g. the names/numbers X was to land). The watcher
   forwards the payload verbatim to Y's session via the prompt API the
   moment the trigger fires. The watcher never authors note content —
   it is a courier, not an instructor. If no note was armed and Y needs
   X's facts, the watcher says so in its report and the orchestrator
   authors the follow-up.
4. **Completion**: all tasks green → ONE whole-wave review loop of 4d
   (one reviewer on `$BALANCE_REF` over `$WAVE_BASE..HEAD` in the tip
   slot, fix rounds routed per scope) → record findings (4f) → record
   drift (4g) → next wave. A failed task retries alone (policy table).
   Sibling pushes landing mid-flight are expected: `wt-sync push`
   replays a latecomer under them.

## How the orchestrator schedules (summary of 1s)

The plan's `## Execution graph` is the starting swarm schedule; the
orchestrator NEVER waits for the plan to hand it a mechanical script, and
NEVER treats plan phases as automatic waves. It verifies and, where
needed, amends the swarm schedule itself:

- read the plan's task rows (wave, task ID, title, declared file scope,
  depends on, relay facts) and task briefs; validate every declared
  scope against the actual repo;
- split any task still bundling independent concerns along file/module
  boundaries; merge micro-tasks sharing one file;
- pack every ready task with disjoint file scopes into the same wave —
  swarm it by default; serialize only true output dependencies or shared
  file ownership;
- tasks must not need each other's OUTPUTS mid-flight — if B consumes
  what A lands, B goes in a later wave;
- when B plausibly needs a sibling's FACTS (names, pinned numbers,
  landed interfaces), keep them in one wave only when the plan names the
  exact fact in `relay facts` / the orchestrator authors a relay note
  (4p);
- 2–4 tasks per wave is the sweet spot; more needs a recorded reason
  (each task is a concurrent build tree on the same machine);
- a one-task wave records why it is inherently serial;
- a wave's tasks MUST have disjoint declared file scopes; overlap means
  split at a clean file boundary or move the task to a strictly later
  wave;
- run the swarm-readiness check before every dispatch; once dispatched,
  wave members run in parallel in their own slots and the wave is the
  landing/review unit.

Plan milestones (`## Phases`) are dependency groupings: independent
tasks from adjacent phases MAY share a wave when the graph proves they
have no dependency and disjoint scopes.

## 5. Final report

After the landing (or on abort), summarize from the run log:

```
Batch plan complete: <k>/<N> waves done; landed on main
  base <BASE> -> main <LAND_SHA> (one squash commit, <c> batch commits folded)
  1. Task <id> — <title>  ✓ landed, review passed (r<N> rounds) [w<k>]
     session `<sid>`
  2. Task <id> — <title>  ✗ <what stopped it> — left untouched [w<k>]
     session `<sid>`
Landing:  <LAND_SHA> "<subject>" — gates: <each command, green>; conflicts: <none | files, one line each>;
          main drift absorbed: <n> commits
ff main:  done (<old main> -> <LAND_SHA>)   |   PENDING — <the git output>
Slots:    released (unlocked): w1, w2 …   |   KEPT LOCKED (batch stopped): w1 …
Branch:   origin/<BRANCH> deleted (last tip <TIP>)   |   deletion refused: <first line>   |   KEPT (batch stopped)
New findings recorded (run log $SCRATCH/run.md, NEW FINDINGS): <F1 … — one line each, or "none">
Overall:  git diff --stat <BASE>..<LAND_SHA>
Autonomous decisions: <schedule amendments, retries, review-round counts, skipped gates, assumptions made>
All sessions were kept (never deleted) — each task above names its session as an inline code span (the client renders it as a clickable chip); resume any of them from its chip or the session list
(a resumed worker re-locks its own slot — it still exists).
```

A stopped batch reports instead where it stopped, what is on
`origin/<BRANCH>` (kept), which slots are kept and in what state, and
that nothing was landed on `main`.

## Quick command reference

| Action | Actor | Command |
| --- | --- | --- |
| Switch own model to plan model | you | `opencode api post /api/session/$SELF/model --data '{"model":{"providerID":"<p>","id":"<m>"}}'` (agent stays `build`) |
| Resolve model refs (step 0/3) | you | `sed 's://.*$::' $ROOT/models.jsonc \| jq -r --arg g "$GROUP" 'if $g=="oc" then .oc.main else .main.complex end, .[$g].balance'` |
| Per-run scratch dir (step 2) | you | `SCRATCH=/tmp/opencode/rut-${OPENCODE_SESSION_ID:-batch-$(date +%Y%m%d-%H%M%S)-$$}; mkdir -p "$SCRATCH"` — run log + payloads, never a shared fixed path |
| Cut the batch branch (step 3) | you | `git -C "$ROOT" push origin "$BASE:refs/heads/$BRANCH"` (nothing checked out) |
| Claim a free slot (step 3) | you | the free-slot loop over `.worktrees/w*` (unlocked and clean — locked never claimed, dirty skipped) → `wt-sync init "$WT" "$BRANCH"` → `wt-sync owner "$WT" "$BRANCH - Wave <n>: Task <id>"` (the claim precedes the session); no free slot → `git -C "$ROOT" worktree add --detach "$ROOT/.worktrees/w<k+1>" origin/main` |
| Build budget (4a) | you | `JOBS=$(( CAP / W ))` from `nproc` and `MemAvailable` — every dispatched cargo command carries `CARGO_BUILD_JOBS=$JOBS` |
| Create session (pinned model, in its slot) | you | `opencode api post /api/session --data "$(jq -n --arg t "..." --arg d "$WT" --arg m "$MODEL_JSON" '{title:$t,location:{directory:$d},model:($m\|fromjson)}')"` |
| Name a slot's owner (4a) | you | `node "$WT_SYNC" owner "$WT" "Wave <n>: Task <id> - session $SID"` |
| Dispatch prompt (task/wave, fix round, landing round) | you | `opencode api post /api/session/$SID/prompt --data "$(cat payload.json)"` |
| Worker lands its commits | worker | `node .opencode/skills/batch-plan-impl/scripts/wt-sync.mjs push` (exit 3 = conflicts → resolve → re-run) |
| Landed state of a slot | watcher | `(cd "$WT" && node .opencode/skills/batch-plan-impl/scripts/wt-sync.mjs status)` (the cwd must be inside the slot) → `LANDED: yes`, `LOCKED: yes`, `OWNER: …` |
| Review subagent model | you | pin `model: "$BALANCE_REF"` in the subagent tool call — the chosen group's balance ref, like every dispatched session |
| Poll newest message | subagent | `opencode api session.message.list --param sessionID=$SID --param order=desc --param limit=1` |
| Done when | subagent | newest msg `type=="idle"` and `time.created` > $SINCE |
| Landing session lands main | landing session | `wt-sync land <msg>` → gates → `wt-sync push-main` (exit 5 → `wt-sync rebase-main`) |
| Verify the landing | you | `origin/main` == landing HEAD; one parent; slot clean |
| ff main | you | `git -C "$ROOT" merge --ff-only origin/main` |
| Interrupt stalled session | you | `opencode api post /api/session/$SID/interrupt` |

## Notes

- This project's `opencode.jsonc` allows all permissions
  (`"action": "*"` / `"effect": "allow"`), so task sessions never pause on
  permission asks — no permission handling is needed anywhere in the batch.
  A slot is a subdirectory of the main checkout, so sessions created in it
  are ordinary sessions of this project (config and `AGENTS.md` load
  there as everywhere else).
- Models come from `models.jsonc` at the main checkout's root — one pair,
  no window: the orchestrator (this session) runs the chosen group's
  orchestrator ref (orchestration reasoning); every dispatched session —
  workers, the landing session, plan-alignment review subagents (4d), and
  watch subagents — runs the chosen group's balance ref
  (`<group>.balance`). Re-resolve before every dispatch (`models.jsonc`
  can change mid-batch).
- Payload JSON must be built with `jq -n --rawfile` / `jq -n --arg` — never
  string-interpolated (task text contains quotes and newlines).
- Scratch is PER-RUN: `$SCRATCH` (step 2) is named after the orchestrating
  session's id, so several batches on one machine never share a run log or
  payload files — never revert it to a fixed shared path.
- `.worktrees/` is gitignored (root `.gitignore`): the slots are invisible
  to `git status`, `rg` and the gates in the main checkout, and each slot
  carries the repo's own `.gitignore`, so its `target/` is ignored there
  too.
- **Build warmth**: a pooled slot is warm from its second batch on —
  the first batch on a machine pays the cold build in every slot it
  claims (in parallel, under the budget); every later batch starts warm
  and builds incrementally. sccache is the WORKSPACE's rustc-wrapper
  (`.cargo/config.toml` names it; the preflight verifies the binary): a
  pooled slot is a stable path, where the cache answers in full after
  any invalidation — measured 15 s against 36 s after a wipe; in a
  fresh directory it cannot help (a crate with a build script carries
  its `OUT_DIR` in the key), and a cold cache costs a third more once.
  Never share one `CARGO_TARGET_DIR` between slots: cargo locks it for
  the whole build and the slots would thrash each other's fingerprints.
- A slot is locked from its claim (naming the task), re-locked naming
  its session, until the batch's cleanup releases it; `git worktree
  list --porcelain` shows `locked` with the owner — a locked slot
  refuses removal and survives pruning, and that refusal is the signal.
  A stopped batch's slots stay locked, each naming its last owner — the
  recovery point.
- **The script is the only push**: `wt-sync.mjs` (Node, no dependencies —
  `node` on `PATH` is its one requirement) lives in the skill directory
  and rides the batch branch (the slots are cut from `origin/main`). It
  finds its worktree from the cwd, so it is always invoked with the shell
  inside the slot. A slot that somehow lacks it may run the main
  checkout's identical copy by absolute path — still with the shell
  inside the slot (`node "$ROOT/.opencode/skills/batch-plan-impl/scripts/wt-sync.mjs" push`); never edit the script
  during a batch.
