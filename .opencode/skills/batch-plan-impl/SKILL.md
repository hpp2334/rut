---
name: Batch Plan Implementation
description: EXPLICIT USER REQUEST ONLY — run this skill solely when the user asks for it BY NAME (e.g. "use batch-plan-impl"); a bare "go"/"execute the plan", or the existence of an approved batch-format plan, does NOT authorize it (implement directly in the current session instead). Once explicitly invoked: execute a plan unattended — the orchestrator reads the plan and DERIVES ITS OWN SCHEDULE (step 1s): it splits the plan into independent tasks, assigns each a disjoint file scope (inspecting the repo when the plan does not state one), builds the dependency order, and packs independent tasks into parallel waves (phases), serializing only true dependencies. It determines the model group from models.jsonc (user-named, else inferred from the current orchestrator model: main.main → main, oc.main → oc, fallback main), switches its own session's model (keeping build mode) to that group's orchestrator ref, creates one headless OpenCode session per task of the current wave, each pinned to that group's balance ref, and dispatches their prompts in parallel, while a small watch-only subagent on the balance ref polls every 60s (all sessions of the wave), relays prepared context notes between tasks when triggered, verifies the commits+push, and reports; after each wave a plan-alignment review subagent — pinned to the balance ref, like every dispatched session — reviews the landed diff against the plan, and any misalignment or high-priority issue is dispatched back to the task session as a fix round, the review→fix loop repeating until the review reports ALIGNED with no high-priority issues; after each green wave, if remote main advanced, the wave's worker session (never the reviewer) rebases the batch branch onto latest main and force-pushes; continue wave by wave until the plan is done. No user interaction once legitimately invoked: decide autonomously, retry once, never delete sessions.
---

# Batch Plan Implementation

## Invocation gate — explicit user request ONLY

This skill runs ONLY when the user explicitly asks for it **by name**
(e.g. "use batch-plan-impl", "run it with batch-plan-impl"). It is
NEVER inferred from:

- a bare "go" / "execute the plan" / "run it" / "start";
- the existence of an approved plan, or a plan written in the batch
  format (run-log paths, phase/commit conventions);
- this session having authored, saved, or suggested the plan (or this
  skill) earlier in the conversation.

Any of those mean: implement the plan DIRECTLY in the current session,
phase by phase, visibly to the user — or ask the user how they want it
run. Do NOT fan out worker sessions. If you discover mid-batch that the
invocation was not explicit: interrupt any dispatched worker sessions,
leave the tree for review, and report.

The "no user interaction / decide autonomously" policy below applies
only AFTER this gate has passed.

---

Drive an existing multi-phase/step plan to completion — **unattended**. The
user is usually away, so there is NO confirmation step and NO asking questions:
follow the autonomous decision policy below, record every decision in a run
log, and leave a complete report.

**You** (the session running this skill) own the schedule. Before any
session is created, you turn the plan into a schedule (step 1s): you split
its work into tasks, assign each task a disjoint file scope, order them by
real dependencies, and pack the independent ones into waves (a wave IS a
phase). The plan's own phase boundaries are an input, never a cage — when
two plan phases are independent they MAY share a wave, and a single plan
phase whose tasks are independent is split into parallel tasks. The
schedule is recorded verbatim in the run log before dispatch.

For each wave you create one fresh headless OpenCode session per task and
dispatch its prompt (all tasks of the wave in parallel). A wave has ONE
task when the work is inherently serial, or SEVERAL tasks run in PARALLEL
(encouraged — see "How the orchestrator schedules" and 4p below). A
**watch-only subagent** monitors every session of the wave (60s polling
each), relays context between tasks when triggered (4p), and verifies the
results. When a wave's sessions are done and pushed, a
**plan-alignment review subagent** — pinned to the chosen group's balance ref, like every
dispatched session — reviews the landed code against the
plan; misalignment or high-priority issues go back to the working session
as a fix round, and the review→fix loop repeats until the review reports
aligned with no high-priority issues (4d). When a wave closes green, the
orchestrator runs the main-sync gate (4g): if remote main advanced, the
wave's worker session — never the reviewer — rebases the batch branch onto
latest main, force-pushes, and the batch continues from the rebased tip.
Waves run strictly sequentially — parallelism lives INSIDE a wave, never
across waves (a wave is the unit that lands and is reviewed as one).

## Division of labor

| Actor | Does | Never does |
| --- | --- | --- |
| You (orchestrator) | plan parsing, session create, prompt dispatch (phase + fix-round + main-sync rebase round), subagent spawn, batch control, authoring relay notes (4p) | implement a phase itself, delete a session |
| Subagent (one per phase, small prompt) | poll 60s across ALL the phase's sessions, detect stall/timeout, relay orchestrator-authored context notes between task sessions when their trigger fires, verify commits + push + clean tree, extract summaries, report | create sessions, author task instructions or relay notes, edit files, commit, delete sessions |
| Review subagent (one per review round, `general` agent) | read-only plan-alignment review (4d): diff vs the phase's plan text, verdict + prioritized issue list; may read files and run only related builds/tests when needed | edit files, commit, push, create sessions, message phase sessions |

## Rules

- **Never ask the user anything.** Decide autonomously per the policy below
  and record the decision in the run log.
- **Handle anything that comes up yourself** (stalls, missing pushes, flaky
  failures) per the decision policy — never wait for the user.
- **Never delete a session.** "Closing" a phase just means moving on to the
  next one — every session stays in the session list for later inspection.
- **The orchestrator owns the schedule (step 1s)**: read the plan,
  decompose it into tasks, assign each a disjoint file scope, order them
  by dependency, and pack independent tasks into parallel waves. Do not
  wait for the plan to hand you parallel tasks; derive them yourself.
- One wave = 1..N task sessions = ONE watch subagent for all of them.
  Never batch waves.
- **Parallel tasks must declare disjoint file scopes** (the schedule
  states each task's scope — derived from the plan and by inspecting the
  repo when the plan is silent; each task prompt repeats it). If two
  tasks must touch the same file, put them in different waves or split
  at a clean file boundary — the orchestrator rejects fan-out with
  overlapping scopes.
- **Pushes serialize naturally**: each task commits only its own scope
  and pushes; on rejection it rebases ONLY its own commit and retries
  once. Sibling commits are expected cargo, never failures.
- **Related tests only**: never run the full test suite (e.g. unfiltered
  `cargo nextest run` / `cargo test --workspace`). When verification is
  needed, run only tests directly related to the phase's changed files or
  scope.
- The subagent prompt stays SMALL: session ids + a few context values.
  The long task text goes only into the dispatched session prompts,
  never into the subagent.
- Never implement a phase in this session. You orchestrate and verify only.
- **After EVERY phase — landed, stopped, failed or skipped — record new
  findings** (4f): whatever the phase surfaced that no plan in the batch
  covers goes into the run log's NEW FINDINGS section, with its evidence.
  Findings are recorded, never fixed: a fix needs a plan, at the user's ask.
- Poll status every **60 seconds**. Do not use blocking waits.
- The batch's model GROUP is resolved once at step 0 by the "Model group
  determination" section — `models.jsonc` carries more than one group
  (`main` is the Z.AI pair: `main.complex` is the orchestrator's model, `main.balance`
  every dispatched session's; `oc` is the OpenCode Go pair, used while the Z.AI plan's
  limit is out, whose keys are `oc.main` and `oc.balance` — its orchestrator key is
  `main`, not `complex`).
- Models come from **`models.jsonc`** (repo root), never `opencode.jsonc`.
  Re-resolve the chosen group's orchestrator/balance refs before EVERY
  session create or dispatch — `models.jsonc` can change mid-batch (see
  step 0 / step 3).
- Pin models explicitly on every dispatch: **the orchestrator (this
  session) runs the group's orchestrator ref (`<group>.complex` for `main`,
  `<group>.main` for `oc`); every DISPATCHED session — workers,
  plan-alignment reviewers, and watch subagents — pins the group's balance
  ref (`<group>.balance`)**. Re-resolve both refs before every dispatch.
- **Every phase is gated by the plan-alignment review loop (4d)**: after the
  phase's sessions land and push, the review subagent compares the diff to
  the phase's plan text. Misalignment or ANY high-priority issue loops back
  to the working session as a fix round; the loop exits only on
  `VERDICT: ALIGNED` + `HIGH: none`.
- **Main-sync between phases (4g)**: after each green phase the orchestrator
  checks remote main for drift; when `origin/main` advanced, the phase's
  WORKER session rebases the branch onto it and force-pushes — never the
  review subagent (read-only), never the orchestrator itself — and the
  original workflow continues from the rebased tip.
- **Switch your session's MODEL to the selected group's orchestrator ref
  first**, **keeping the `build` agent/mode**, so all orchestration reasoning
  runs on it (see step 0).

## Autonomous decision policy

| Situation | Action |
| --- | --- |
| Invoked without the user explicitly asking for this skill BY NAME | Abort before touching anything: interrupt any dispatched worker sessions, leave the tree for review, report — then implement directly in-session or ask the user. |
| No plan found anywhere | Abort before touching anything; report where you looked. |
| Ambiguous phase boundaries/ordering | Derive the best-effort schedule (step 1s): split the work along disjoint file boundaries, record every assumption in the run log, proceed. |
| Plan does not pre-split phases into parallel tasks | The orchestrator derives the split itself (step 1s); plan phase boundaries are respected as dependencies, never copied blindly when independent work can share a wave. |
| A wave's task touches files outside its declared scope | Treat the declared scope as a contract: the task must not edit outside it; if reality needs it, the wave review flags it or the orchestrator re-plans the next wave. |
| Current branch is `main` (precondition gate) | Branch off the LATEST main before any phase starts: `git fetch origin main` then `git checkout -b batch-plan-impl/<slug> origin/main` (fall back to local `main` if no `origin` or the fetch fails) and `git branch --unset-upstream` (a branch cut from `origin/main` TRACKS it — a plain `git push` must never be able to target main). `<slug>` names the plan SEMANTICALLY, not by date: the plan file's basename without `.md` (e.g. `the-id-law.md` → `batch-plan-impl/the-id-law`), or the plan's title/law sanitized to lowercase alphanumerics + `-` when the plan lives only in the conversation; `<yyyymmdd>` only when no name is derivable at all. Name collision / re-checkout fails → `batch-plan-impl/<slug>-<hhmm>`. Record the new branch in the run log, proceed. Never run the batch on `main`. |
| Dirty working tree | `git stash push --include-untracked -m "batch-plan-impl: auto-stash <date>"`, record in run log, proceed. |
| Phase FAILED (no commit / not pushed / dirty tree / outcome != succeeded) | Retry the phase ONCE with a fresh session and the same prompt. |
| PARALLEL: one task failed, siblings fine | Retry ONLY the failed task once (fresh session, same prompt + updated landed-state); siblings proceed untouched. |
| PARALLEL: a task's scope collides with a sibling's landed files | The orchestrator dispatches a reconcile prompt to the affected task (rebase onto sibling, adapt); if that fails once too, stop the batch. |
| PARALLEL: a task needs a sibling's landed facts mid-flight | The watcher fires the pre-arranged relay (4p); if none was arranged, the watcher reports and the orchestrator authors one. |
| Phase STALLED/TIMEOUT | Interrupt the session (`POST /api/session/$SID/interrupt`), then retry ONCE. |
| Review finds NOT_ALIGNED or high-priority issues | Dispatch a fix-round prompt (reviewer's findings VERBATIM) to the SAME phase session, re-watch with the new $SINCE, re-review; loop until `VERDICT: ALIGNED` + `HIGH: none` (4d). |
| Review loop makes no progress (fix round lands an empty diff / no new commit, or two consecutive rounds return an identical HIGH set) | Anti-deadlock guard — the loop's only forced exit besides success: treat as STALLED, retry the round ONCE; still stuck → stop the batch, record it. |
| Review subagent itself fails (no verdict / crashes / times out) | Retry the review ONCE with a fresh subagent; if it still fails, record the skipped gate and continue to the next phase, flagging the phase in the final report. |
| Phase fails after retry | **Stop the batch** — later phases likely depend on it. Leave everything for review. |
| Remote main advanced after a green phase (4g drift count > 0) | Dispatch a rebase round to the phase's WORKER session (never the review subagent), watch it, continue the original workflow from the rebased tip when green. |
| Main-sync rebase round not green after one retry | Disable the 4g gate for the rest of the batch, record the divergence + the worker's conflict report, continue on the unrebased branch (the phase's work is green and pushed; the divergence is resolved at merge time); flag it in the final report. |
| No `origin` remote or `git fetch origin main` fails at the 4g check | Skip the sync, record it, continue. |
| A phase surfaces a defect OUTSIDE every plan's scope | Record it as a finding at the phase's end (4f), with its evidence. Never fix it inside the batch; name its candidate home; continue. |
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

Models live in **`models.jsonc`** at the repo root — never `opencode.jsonc`.
First apply "Model group determination" to pick `$GROUP`. The group has one
orchestrator ref (you) and one balance ref (every dispatched session:
workers, reviewers, watchers).
Before any batch work,
switch **your own session's model** to the group's orchestrator ref so all
orchestration reasoning runs on it.

**Model only — the session's agent/mode stays `build`.** Never switch the
agent to `plan`: that is a different thing (the read-only plan mode) and would
make this session unable to run tools. `POST /api/session/{id}/model` changes
only the model, so the agent is untouched. The switch applies to subsequent
turns.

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
BALANCE_REF=$(printf '%s' "$MODELS" | jq -r --arg g "$GROUP" '.[$g].balance')  # workers + reviews + watchers

opencode api post /api/session/$SELF/model \
  --data "$(jq -n --arg ref "$COMPLEX_REF" \
    '{model:{providerID:($ref|split("/")[0]), id:($ref|split("/")[1])}}')"
```

Sanity-check `$SELF` against the session list if several sessions were touched
in the same second. If `models.jsonc` is missing/unreadable or the switch
fails, record it in the run log and continue on the current model — do not
block the batch on this.

### 1. Collect the plan

Identify the plan to execute, in this order:

1. The plan most recently produced in **this conversation** (e.g. by a plan
   agent or a previous discussion).
2. The newest obvious plan document (`rfc/`, `docs/`, `plans/`, `*.plan.md`,
   TODO files) — pick the most recently modified if several.

Extract an ordered list of phases/steps. For each, capture:

- `n` — ordinal
- `title` — short name
- `detail` — the FULL text of that phase/step from the plan, verbatim
  (acceptance criteria, file paths, spec excerpts — everything)

If none is found, abort and report. If boundaries/order are ambiguous, split
best-effort and record your assumptions.

### 1s. Derive the schedule (you — before any session exists)

The orchestrator turns the collected plan into an executable schedule. The
plan's phases are the intent; the schedule is HOW it runs. Never require the
plan to have pre-split parallel tasks.

1. **Enumerate tasks**: split every plan phase into the smallest coherent
   units that can land independently (one concern per task). A phase that
   is inherently serial stays ONE task; a phase with separable concerns
   becomes several tasks. Capture each task's full plan text verbatim
   (acceptance criteria, paths, spec excerpts — everything it is
   contracted to do).
2. **Assign a declared file scope to each task**: what paths the task will
   create/edit. Take it from the plan when stated; otherwise inspect the
   repo (`rg`, `ls`, file reads) and derive it. Two tasks in the same wave
   MUST have disjoint scopes; overlap means either split at a clean file
   boundary or put one in a later wave.
3. **Build the dependency order**: task B depends on A when B consumes what
   A lands (a type, API, function, fixture, pinned number, doc page) or
   touches files A touches. Dependencies force B into a strictly later
   wave; same-plan-phase ordering is a dependency, not a coincidence.
   When B plausibly needs only a sibling's FACTS mid-flight (names,
   pinned numbers, landed interfaces), keep them in the same wave and arm
   a relay note (4p) instead of serializing.
4. **Pack waves**: walk the dependency DAG topologically; each wave is a
   set of ready tasks, 2–4 per wave as the sweet spot, serial only when a
   wave has one ready task. A wave with >4 tasks needs a recorded reason
   (or split into two waves).
5. **Record the schedule in the run log** as a table before dispatch:
   `wave | task | title | declared file scope | depends on | plan source`.
   Record every assumption (a derived scope, a reordering, a split the
   plan did not spell out) beside it.

The schedule is a proposal the orchestrator may amend mid-batch when a
landed wave changes reality (a new file needed, a dependency discovered):
amend, record the reason, and continue. Waves still run strictly
sequentially; tasks inside a wave run in parallel.

### 2. Run log

Every batch run gets its OWN scratch directory — several batches can run
on one machine at the same time, and a fixed path would have them clobber
each other's run logs and payload files. Name it after THIS orchestrating
session, whose id is unique on the machine (timestamp+pid fallback when
the env var is empty), and carry the resolved `$SCRATCH` value into every
later payload command:

```sh
SCRATCH=/tmp/opencode/rut-${OPENCODE_SESSION_ID:-batch-$(date +%Y%m%d-%H%M%S)-$$}
mkdir -p "$SCRATCH"   # the run log AND every payload file live here — per-run
```

Create `$SCRATCH/run.md` and record, as you go: the plan source, the parsed
phase list, every autonomous decision (with reason), each session id, and
each phase result. The final report is generated from this and names the
run log's `$SCRATCH` path. Give it a **NEW FINDINGS** section, filled
after every phase (4f).

### 3. Preconditions

**Branch gate — never start the batch on `main`.** Before any phase runs,
make sure the current branch is NOT `main`. If it is, branch off the
LATEST main and continue there:

```sh
git branch --show-current       # must NOT print "main" — record as $BRANCH
```

If it printed `main`:

```sh
git fetch origin main           # latest main; fall back to local `main` if no origin/fetch fails
git checkout -b batch-plan-impl/<slug> origin/main   # or `git checkout -b batch-plan-impl/<slug> main`
git branch --unset-upstream     # cut from origin/main, the branch TRACKS it — plain push must never target main
```

`<slug>` is the plan's SEMANTIC name, not a date: the plan file's basename
without `.md` (`the-id-law.md` → `batch-plan-impl/the-id-law`), or the
plan's title/law sanitized to lowercase alphanumerics + `-` when the plan
lives only in the conversation; `<yyyymmdd>` only when no name is derivable
at all. A name collision or a failed checkout falls back to
`batch-plan-impl/<slug>-<hhmm>`.

Record the new branch name in the run log; later `git push` rides the
existing `add -u <remote> <branch>` rule (the upstream was unset above, so
the fresh branch has none — the first push creates it). Then record the
rest of the preconditions — `$BASE` is the tip of
the branch you will actually run on:

```sh
git status --porcelain          # if dirty: auto-stash (see policy), record it
git rev-parse HEAD              # record as $BASE (AFTER any branch-off above)
pwd                             # record as $PROJECT_DIR (absolute)
mkdir -p "$SCRATCH"             # per-run scratch (step 2) — payload files + run log
```

Resolve the model refs from `models.jsonc` — re-run the resolution from
step 0 (`models.jsonc` can change mid-batch). Every dispatched session —
workers, reviewers, watchers — pins `$BALANCE_REF`; only this orchestrator
session runs `$COMPLEX_REF`:

```sh
# $BALANCE_REF from the step-0 resolution (re-checked NOW) — EVERY dispatch:
#   $MODEL_JSON = {"providerID":"${BALANCE_REF%%/*}","id":"${BALANCE_REF##*/}"}
#   $MODEL_REF  = $BALANCE_REF
# (the orchestrator's own session already runs $COMPLEX_REF — step 0)
```

### 4. Per wave (loop n = 1..N over the schedule's waves; wave == phase)

A wave with one task uses this single-session flow directly; a wave with
several tasks fans out per 4p (same 4a/4b per task, one watcher, ONE
wave-level review).

#### a. Create the session (you)

```sh
opencode api post /api/session \
  --data "$(jq -n --arg t "Wave <n>: <title>" --arg d "$PROJECT_DIR" \
            --arg m "$MODEL_JSON" \
            '{title:$t, location:{directory:$d}, model:($m|fromjson)}')"
```

Extract `$SID` via `jq '.data.id'`. `location.directory` is REQUIRED — without
it the session lands in the wrong directory. `model` pins the chosen group's balance ref
explicitly (re-resolved per dispatch); do not rely on inheritance.

#### b. Dispatch the task prompt (you)

Write the task prompt to a payload file under `$SCRATCH` (never interpolate
raw text into `--data`), then dispatch and record the admission timestamp:

```sh
# $SCRATCH/phase<n>.txt content:
#   You are implementing task <task of wave n> of the approved plan in this
#   repository (a sibling session may be working in parallel on the OTHER
#   tasks of this wave).
#
#   <detail>
#
#   Declared file scope — you may edit ONLY these paths:
#     <declared file scope>
#   Sibling tasks in this wave (their scopes — do not touch them):
#     <sibling scopes, or "none">
#
#   Rules:
#   - Implement ONLY this task. Do not start or anticipate other waves.
#   - Stay within the declared file scope. If the task cannot be done
#     within it, stop and report WHY in your final summary instead of
#     editing outside the scope.
#   - Work within this repo. Keep changes minimal and consistent with existing code.
#   - Run only tests directly related to this task's changes when needed;
#     NEVER run the full test suite.
#   - Stage by EXPLICIT PATH only (`git add <own files>`) — this tree and git
#     index are SHARED with parallel siblings. Never `git add .`/`-A`/`-a`;
#     commit the staged set only after confirming it contains ONLY your scope.
#   - When done, commit ALL your changes with subject: "phase(<n>): <title>"
#     (plus a short body listing what was done).
#   - Then PUSH to the remote: git push (add -u <remote> <branch> if the
#     branch has no upstream yet). On a rejected push, rebase ONLY your own
#     commit onto the updated branch and retry once. A task is only done once
#     pushed.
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

One subagent (subagent tool, `general` agent, foreground — phases are
sequential), pinned to the balance model (`model: "$BALANCE_REF"` —
the chosen group's balance ref — in the subagent tool call). Fill only these placeholders:
`$PROJECT_DIR`, `$SID`, `$SINCE` (number), `$BASE`, `<n>`. Send exactly this
small prompt:

```text
Watch worker for a headless OpenCode session. Observe and report ONLY — never
create sessions, send prompts, edit files, or change git state.

Context:
- Project dir: $PROJECT_DIR
- Session id: $SID   (prompt already dispatched — do not touch it)
- Prompt admitted at epoch ms: $SINCE
- Base commit: $BASE ; expected commit subject prefix: "phase(<n>):"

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
2. Verification:
   git -C $PROJECT_DIR log --oneline $BASE..HEAD
   git -C $PROJECT_DIR status -sb        # first line must NOT contain [ahead]
   git -C $PROJECT_DIR status --porcelain
3. Final assistant summary:
   opencode api session.message.list \
     --param sessionID="$SID" --param order=desc --param limit=15 \
     | jq -r '[.data[] | select(.type=="assistant")][0]
              | [.content[] | select(.type=="text") | .text] | join("\n")'

RESPOND with exactly this and nothing else:
STATUS: DONE | STALLED | TIMEOUT
OUTCOME: <idle outcome or "n/a">
COMMITS: <hashes + subjects, or "none">
PUSHED: <yes/no — no "[ahead" in status -sb>
DIRTY: <yes/no>
SUMMARY: <final assistant text, max ~30 lines>
NEW FINDINGS: <the worker's NEW FINDINGS lines, verbatim; or "none">
```

#### d. Plan-alignment review loop (review subagent — chosen group's balance ref)

Once the watcher reports DONE and the mechanical gates hold (commit, pushed,
clean tree), dispatch a **review subagent** (subagent tool, `general` agent,
foreground) pinned to `$BALANCE_REF` — the chosen group's balance ref, like every dispatched
session. The reviewer is read-only over git state and
the sessions: it may read files, run `git diff/log/show`, and run
builds/tests, but never edits, commits, pushes, or messages any session.

Build the payload with `jq -n --rawfile` into `$SCRATCH/review<n>-r<k>.txt`
(`k` = review round, starting at 1). Fill: `$PROJECT_DIR`, `$BASE`, `<n>`,
`<title>`, the phase's FULL `detail` from the plan (verbatim), and for
rounds k>1 the prior findings. Send exactly this:

```text
You are a plan-alignment reviewer for phase <n> of an approved plan. Observe
and report ONLY — never edit files, commit, push, or message any session.

Context:
- Project dir: $PROJECT_DIR
- Phase diff to review: git -C $PROJECT_DIR diff $BASE..HEAD
  (commit list: git -C $PROJECT_DIR log --oneline $BASE..HEAD)
- Task scope (parallel phases only): <declared file scope, or "whole phase">
- Phase <n> — "<title>" — FULL plan text (the contract):
  <detail>
- Prior review rounds (rounds 2+): <prior HIGH findings, or "none — first round">

REVIEW (read-only):
1. Read the diff and every file it touches; check the implementation against
   the plan text ABOVE — every acceptance criterion, path, name, and spec
   point must be honored or consciously superseded by the plan's own text.
2. Run only build/tests directly related to the diff if needed; NEVER run
   the full test suite.
3. Classify every problem:
   - HIGH: plan misalignment (missing, contradicted, or silently reinterpreted
     phase text) or any correctness, data-loss, security, or
     breaking-regression issue.
   - MINOR: style, naming, nice-to-haves — record but do NOT gate on these.
   A defect you notice OUTSIDE the phase's scope is a FINDING, not a verdict
   item: list it with file:line and the evidence you saw — you never fix it,
   and it never changes VERDICT.

RESPOND with exactly this and nothing else:
VERDICT: ALIGNED | NOT_ALIGNED
HIGH: <numbered list, each with file:line and a one-line fix hint, or "none">
MINOR: <short list or "none">
FINDINGS: <defects noticed OUTSIDE the phase's scope — file:line + one line each + the evidence; or "none">
SUMMARY: <max ~15 lines>
```

**Loop** — the phase passes review ONLY on `VERDICT: ALIGNED` **and**
`HIGH: none`. Otherwise (round k did not pass):

1. Write `$SCRATCH/fix<n>-r<k>.txt` — a fix-round prompt for the SAME working session
   `$SID`: state that the phase is implemented but the plan-alignment review
   found gaps, embed the reviewer's `VERDICT` + `HIGH` list **verbatim**
   (MINOR items may be attached as optional), and instruct: resolve every
   HIGH item, stay within the phase's scope, commit as
   `phase(<n>): review fixes (round <k>)` (same body/push rules as the
   original phase prompt).
2. Dispatch it via `POST /api/session/$SID/prompt`, record the new `$SINCE`,
   spawn a fresh watcher (step 4c — same expected prefix `phase(<n):`), and
   when it reports DONE re-run this review step as round k+1 with the
   updated prior-findings history.
3. Repeat — the loop has no iteration cap and exits ONLY on
   `VERDICT: ALIGNED` + `HIGH: none`. One anti-deadlock guard: if a fix
   round produces an empty diff / no new commit, or two consecutive rounds
   return an identical `HIGH` set, treat the phase as STALLED (policy
   table) — retry the round once, else stop the batch and record.

In a PARALLEL wave (4p): run ONE review subagent for the whole wave once
ALL tasks are green (`$BASE..HEAD` covers every task), listing each task's
declared scope in the prompt; group the `HIGH` findings by scope and run a
fix round on EACH affected task's session (new `$SINCE` + fresh watcher per
session), then re-review. The wave's review closes when NO scope has open
HIGH items.

#### e. Review and continue (you)

Phase succeeded only when ALL hold: `STATUS: DONE`, `OUTCOME: succeeded`,
at least one commit, `PUSHED: yes`, clean tree, **and the review loop of 4d
has closed** (`VERDICT: ALIGNED`, `HIGH: none`). Then leave the sessions
as-is, record the phase's findings (4f), run the main-sync gate (4g) — it
runs after EVERY green phase, the last one included (before the final
report) — and start the next phase (back to 4a, from the post-sync tip).

Otherwise (FAILED / STALLED / TIMEOUT): retry ONCE per policy (fresh session,
same prompt; interrupt first if stalled). Retry succeeds → continue. Retry
fails too → **stop the batch** and go to the final report. In a parallel
phase, retry only the failed TASK; the phase completes when ALL tasks are
DONE + succeeded + pushed + clean. However a phase ends — landed, stopped,
retried or failed — its findings are recorded (4f) before anything else
starts.

#### f. Record new findings (you)

Before the next phase starts — after EVERY phase end, including one that
stopped, was retried or was skipped — append to the run log's **NEW
FINDINGS** section everything the phase surfaced that no plan in the batch
covers. Three sources: the worker's summary (its NEW FINDINGS lines, plus
anything it reported under a premise shift or as unresolved), the reviewer's
FINDINGS lines and the MINOR items that name a real defect, and what you
verified yourself while checking their reports.

One entry per finding, numbered `F<n>`:

- where it was found — the phase, `file:line`;
- the evidence — a reproduction (the commands and their output) or the
  quoted lines;
- what makes it a finding — which two things disagree, or what a user loses;
- whether it blocks the batch (it almost never does) and, if not, its
  candidate home: a queued plan, a follow-up clean-up, or a ruling the user
  must make.

Verify before recording — a finding you did not see yourself is a claim: run
it, read it, or mark it "unverified". Write "none" in the phase's log entry
when the phase surfaced nothing. The final report lists them (step 5). A
finding is never fixed inside the batch: fixing one needs a plan — propose
it in the run log's follow-up list, and write that plan only when the user
asks.

#### g. Main-sync gate — rebase the branch onto latest main (you)

After a phase closes green (4e) — after EVERY green phase, the last one
included (there it runs before the final report) — sync the batch branch
with remote main before the batch moves on. The rebase ask goes to the
phase's WORKER session: never the review subagent (read-only), never the
orchestrator.

```sh
# Drift check — skip and record if there is no `origin` or the fetch fails:
git fetch origin main
git rev-list --count HEAD..origin/main   # 0 => branch already current
```

Count 0 (or check skipped): nothing to do — continue the original workflow
(next phase via 4a, or the final report via step 5). Count > 0: dispatch a
REBASE ROUND to the same session `$SID` that implemented the phase (in a
parallel wave: the task session that landed the branch's current tip). A
rebase round is a worker round — it gets a watcher and the mechanical
gates, but NO review round: the phase's review (4d) already closed, and
the round's contract is "reviewed intent preserved on top of the new
main", enforced by the prompt and a related-test re-run.

```sh
# $SCRATCH/rebase<n>.txt content:
#   Phase <n> landed and passed review, but remote main advanced while the
#   batch ran — re-sync the branch. This is a rebase round, NOT new work.
#
#   1. If a rebase is already in progress (git status shows one), return to
#      the pushed state first: git rebase --abort.
#   2. git fetch origin main
#   3. git rebase origin/main
#   4. Resolve any conflicts so the branch's landed phases keep their
#      reviewed intent on top of the new main. If a conflict cannot be
#      resolved faithfully, git rebase --abort and REPORT it — never guess,
#      never merge main in, never drop a batch commit.
#   5. If any conflict was resolved, re-run only the related tests you ran
#      for the phase to verify the integration; NEVER run the full test suite.
#   6. Push the rewritten history: git push --force-with-lease (a plain
#      push is rejected after a rebase; add -u <remote> <branch> only if
#      the branch has no upstream yet).
#   7. Finish with a summary: what main brought in, which commits replayed,
#      conflicts resolved (if any), test results, and NEW FINDINGS —
#      defects or inconsistencies you noticed OUTSIDE the batch's scope
#      (file:line + one line each, with the evidence; do not fix them),
#      or "none".
```

Dispatch it via `POST /api/session/$SID/prompt` (build the payload with
`jq -n --rawfile` into `$SCRATCH/rebase<n>.json`), record the new `$SINCE`, and
spawn a watcher with the 4c template: fill `$PROJECT_DIR`, `$SID`, the new
`$SINCE`, the phase number `<n>`, and the SAME `$BASE` the phase's rounds
used — after a rebase `git log $BASE..HEAD` lists main's incoming commits
beside the replayed batch commits (subjects preserved by the rebase); that
is expected, not a failure. The rebase round is green only when
`OUTCOME: succeeded`, `PUSHED: yes` (no `[ahead`), `DIRTY: no`.

- Green → record the round in the run log (new HEAD, what main brought in,
  conflicts resolved), append its NEW FINDINGS (4f rules), and continue the
  original workflow — the next phase starts from the rebased tip.
- Not green → retry ONCE in the same session (interrupt first if STALLED,
  re-dispatch the same prompt). Still not green → disable the main-sync
  gate for the rest of the batch, record the divergence and the worker's
  conflict report as findings, and continue on the current (unrebased)
  branch — the phase's work is green and pushed; the divergence is
  resolved at merge time. Flag it in the final report (step 5).

### 4p. Parallel waves (a wave with several tasks)

Whenever the schedule (step 1s) packs several tasks into one wave —
whether the plan split them or the orchestrator derived the split:

1. **Fan out**: create one session per task (4a, same pinning), each prompt
   carrying: the task's full text, its DECLARED FILE SCOPE, the list of
   sibling scopes (so a task recognizes expected foreign commits), and the
   wave's shared verification notes (related tests only — never the full
   suite). Dispatch all prompts together — tasks in a wave run in parallel.
2. **One watcher for all**: spawn a single subagent that polls every task
   session each cycle (sleep 60 → check each newest message) and completes
   when ALL are idle after their SINCE timestamps. Its report is
   per-task: STATUS/OUTCOME/COMMITS/PUSHED/DIRTY/SUMMARY.
3. **Relay protocol (the information swap)**: at spawn time the
   orchestrator may arm the watcher with relay notes — each note =
   trigger (task X finished) + payload (an ORCHESTRATOR-AUTHORED context
   note for task Y, e.g. the names/numbers X was to land). The watcher
   forwards the payload verbatim to Y's session via the prompt API the
   moment the trigger fires. The watcher never authors note content —
   it is a courier, not an instructor. If no note was armed and Y needs
   X's facts, the watcher says so in its report and the orchestrator
   authors the follow-up.
4. **Completion**: all tasks green → ONE whole-wave review loop of 4d (one
   reviewer on `$BALANCE_REF` over `$BASE..HEAD`, fix rounds routed per
   scope) → record findings (4f) → the main-sync gate (4g) → next wave. A
   failed task retries alone (policy table). Sibling pushes may land
   mid-flight — expected.

### How the orchestrator schedules (summary of 1s)

The orchestrator NEVER waits for a plan to pre-split parallel work. It
derives the parallel structure itself:

- measure vs implement vs document split naturally (evidence tasks,
  README/report tasks, bench rows vs engine code);
- disjoint modules/files split naturally (a host crate vs a rut pkg vs
  an rfc; a new workload vs engine internals);
- tasks must not need each other's OUTPUTS mid-flight — if B consumes
  what A lands, B goes in a later wave;
- when a task plausibly needs a sibling's FACTS (names, pinned numbers,
  landed interfaces), keep them in one wave and bake the fact into a
  relay note (4p);
- 2–4 tasks per wave is the sweet spot; more needs a recorded reason;
- a wave's tasks MUST have disjoint declared file scopes; overlap means
  split or serialize into the next wave.

A plan that is already phase-shaped is still fine: each phase becomes a
wave (or splits into tasks inside its wave), and independent adjacent
phases MAY share a wave when the schedule proves they have no dependency
and disjoint scopes.

### 5. Final report

After the last phase (or on abort), summarize from the run log:

```
Batch plan complete: <k>/<N> phases done (base <BASE> -> HEAD <short hash>)
  1. <title>  ✓ <commit> pushed, review passed (r<N> rounds)   ses_xxx
  2. <title>  ✗ STALLED in review round 2 (retried once, failed)   ses_yyy — left untouched
New findings recorded (run log $SCRATCH/run.md, NEW FINDINGS): <F1 … — one line each, or "none">
Main sync (4g): <"no drift detected" | "rebased after phase <n> (force-pushed)" | "DISABLED after phase <n> (<reason>)">
Overall: git diff --stat <BASE>..HEAD
Autonomous decisions: <auto-stash hash, retry counts, review-round counts, rebase rounds, skipped gates, assumptions made>
All sessions were kept (never deleted) — resume any of them from the session list.
```

If a main-sync rebase (4g) rewrote the branch mid-batch, `git diff --stat
<BASE>..HEAD` also contains what main brought in — the Main sync line above
says so.

## Quick command reference

| Action | Actor | Command |
| --- | --- | --- |
| Switch own model to plan model | you | `opencode api post /api/session/$SELF/model --data '{"model":{"providerID":"<p>","id":"<m>"}}'` (agent stays `build`) |
| Resolve model refs (step 0/3) | you | `sed 's://.*$::' models.jsonc \| jq -r --arg g "$GROUP" 'if $g=="oc" then .oc.main else .main.complex end, .[$g].balance'` |
| Per-run scratch dir (step 2) | you | `SCRATCH=/tmp/opencode/rut-${OPENCODE_SESSION_ID:-batch-$(date +%Y%m%d-%H%M%S)-$$}; mkdir -p "$SCRATCH"` — run log + payloads, never a shared fixed path |
| Create session (pinned model) | you | `opencode api post /api/session --data "$(jq -n --arg t "..." --arg d "$PROJECT_DIR" --arg m "$MODEL_JSON" '{title:$t,location:{directory:$d},model:($m\|fromjson)}')"` |
| Dispatch prompt (phase, fix round, OR rebase round) | you | `opencode api post /api/session/$SID/prompt --data "$(cat payload.json)"` |
| Check main drift (4g) | you | `git fetch origin main && git rev-list --count HEAD..origin/main` (0 = in sync) |
| Review subagent model | you | pin `model: "$BALANCE_REF"` in the subagent tool call — the chosen group's balance ref, like every dispatched session |
| Poll newest message | subagent | `opencode api session.message.list --param sessionID=$SID --param order=desc --param limit=1` |
| Done when | subagent | newest msg `type=="idle"` and `time.created > $SINCE` |
| Verify | subagent | `git log --oneline $BASE..HEAD` + `status -sb` (no `[ahead`) + `status --porcelain` + idle `outcome` |
| Final summary text | subagent | list limit=15 → first `assistant` msg → join `content[]` where `type=="text"` |
| Interrupt stalled session | you | `opencode api post /api/session/$SID/interrupt` |

## Notes

- This project's `opencode.jsonc` allows all permissions
  (`"action": "*"` / `"effect": "allow"`), so phase sessions never pause on
  permission asks — no permission handling is needed anywhere in the batch.
- Models come from `models.jsonc` at the repo root — one pair, no window:
  the orchestrator (this session) runs the chosen group's orchestrator ref
  (orchestration reasoning); every dispatched session — workers,
  plan-alignment review subagents (4d), and watch subagents — runs the
  chosen group's balance ref (`<group>.balance`). Re-resolve
  before every dispatch (`models.jsonc` can change mid-batch).
- Payload JSON must be built with `jq -n --rawfile` / `jq -n --arg` — never
  string-interpolated (phase text contains quotes and newlines).
- Scratch is PER-RUN: `$SCRATCH` (step 2) is named after the orchestrating
  session's id, so several batches on one machine never share a run log or
  payload files — never revert it to a fixed shared path.

#### Shared-index hazard (one tree, one git index)

Parallel task sessions share ONE working tree and therefore ONE git
index. A task that commits staged state can sweep a sibling's staged
files into its own commit. Rules:

- Stage by EXPLICIT PATH only (`git add <own files>`), never `git add .`
  / `git add -A` / bare `git commit -a`.
- Before committing, a task verifies its staged set contains ONLY its
  declared scope; discovering foreign paths staged is expected (a
  sibling is mid-flight) — commit around them, never include them.
- Repair protocol if a commit nevertheless swept sibling files AND is
  still unpushed: split the commit (`git reset HEAD^ -- <foreign paths>`
  then re-commit own paths), rebase only your own commit onto the
  sibling's pushed version when it lands, content-verify, then push.
  If already pushed: report to the orchestrator immediately — the
  watcher flags it as DIRTY/failure for the affected sibling to resolve.
