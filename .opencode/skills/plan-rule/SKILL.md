---
name: Plan Rule
description: The rules for writing a plan in this repo — apply whenever a plan is being authored or revised (a "plan X" / "design X" / "how should we do X" ask, a design discussion converging on a decision, or any document meant to drive implementation later). A plan is a LAW plus its derived changes, never a patch list — find the mechanism that makes the problem a non-issue, cite ground truth verified this session (file:line), supersede the old law outright with NO backward compat (shims, dual paths, and kept-for-safety code are forbidden; pinned tests update in the same change), and package it as a self-contained swarm execution graph — waves of independent tasks with disjoint file scopes and prompt-ready briefs — that parallel subagents can schedule and execute without this conversation. Every plan describes the current situation (core logic, data flow, folded core code fragments), the expected behaviour, and the user journey with concrete user code usage.
---

# Plan Rule

A plan is a **contract for implementers who were not in this conversation** —
fresh subagent sessions, reviewers, colleagues, or you next week. Whatever
executes a task sees only the plan text, never the discussion that produced
it. Write for that reader, and write so the work can be **swarmed**: every
wave is a parallel fan-out of independent tasks with disjoint file scopes.
A saved plan is a proposal: nothing runs until the user says so.

## The first rule: a plan states a law, not a list of edits

The systematic move is always the same shape:

1. **Diagnose the current law** that produced the observed behavior — the old
   rule, precedent, or table that MAKES the symptom the natural output of the
   system. A behavior with no owner is a bug in the diagnosis, not a freedom.
2. **Replace the law** with one mechanism, stated so a reviewer could check
   any edit against it. The new law is named and binding ("the one-name
   law", "the capsule law") — a principle, not a TODO.
3. **Derive the changes.** Every edit in the plan is a consequence of the new
   law. A reader should be able to ask "why does this file change?" and get
   the law as the answer, never "because the bug went away".

Reject the plan (yours or a draft you are reviewing) on these tells:

- **The patch tell** — a change justified only by its symptom: adds a flag,
  a special branch, an allowlist, a wrapper, a "for now". Either the new law
  demands that case (then it is derived, fine) or the change is a hack
  (then redesign until it disappears).
- **The fresh-restart test** — if this system were written from scratch
  today, with everything now known, would the planned shape be in it? If no,
  plan the removal-and-replacement, never the accommodation.
- **Additions without deletions** — a plan that only ADDS is suspect. The
  plan says what DIES: every old law, table, field, check, message, and test
  pin the new law replaces is listed for deletion in the same change.
  Supersede, never patch beside.
- **Two homes** — if two places must now be kept in sync by discipline, the
  plan is creating the next bug. Every rule gets one mechanism and one file,
  and the plan names the home.

## Revising a plan: findings are symptoms, not edits

When a plan is reviewed or a new decision lands, **do not patch the findings
one by one**. Every finding is evidence of the law/model that produced the
plan; diagnose that first:

1. **Cluster findings by their producing mechanism.** Several line-level
   findings usually share one cause: two homes for a fact (two IDs, two shape
   tables, two host registries), a stale model left beside a new one, a crate
   ownership ambiguity, or a staging move that violates no-dual-path. Name
   the producing law and fix that home.
2. **Check the whole contract set before editing.** If two plans disagree on a
   shared fact (engine split, ABI owner, manifest schema, user-facing API,
   envelope field), the missing thing is usually one authoritative ownership
   table or shared contract, not a different sentence in each plan. Add or
   correct the single home, then re-derive every affected plan section from it.
3. **Re-derive, don't append.** Rewrite the affected Current situation /
   Expected behaviour / law cascade / phases from the corrected law and
   **delete superseded prose, names and models outright**; a correction that
   leaves the old description elsewhere in the same plan set fails review.
4. **Redesign phases if a finding exposes a process violation.** A shim,
   temporary carrier, dual engine, or interim public API introduced by a
   phase is a finding against the law (no backward compat, one home, no
   dual path): merge or reorder phases or plans so the new model lands as one
   coherent cutover; never add a "for now" patch beside it.
5. **Finish with a contradiction sweep.** Before saving a revision, grep the
   plan set for retired terms/names and verify every changed fact appears in
   one home and matches in all plans; every original finding must map to a
   changed law/phase or a stated deletion (if a finding is rejected, state
   the law that makes it wrong).
6. **Small typo/line-number fixes are allowed**, but if they belong to a
   cluster with a model cause, fix the cause and sweep all occurrences, not
   the cited line alone.

## No backward compat

The repo's own law is "stale bytes re-pack, they never load back" — plans
inherit it. Not allowed in a plan: migration shims, adapters, dual code
paths, "keep the old message as a fallback", feature flags for gradual
rollover, deprecation windows, keeping dead code because a test mentions it.

- **Diagnostics texts, wire shapes, internal APIs, file layouts** — redesign
  freely. The plan states the new shape; nothing carries the old one along.
- **Pinned tests update in the same change.** The plan lists, by path:line,
  which pins flip, which die, and what each asserts NOW (keep the scenario,
  replace the expectation — see the one-name plan's test section for the
  shape).
- **Relaxations are legal outcomes.** If the new law makes an old refusal
  legal, say so plainly and pin the new legality with its own tests.
- **The only external contract is the user's own publishing acts.** When a
  change touches std surface, the plan includes the std re-cut note
  (`pack-std.cjs` → review → `publish-std.cjs`, the human acts) but designs
  no compat for old tags — old tags serve their own commits and nothing
  loads them back.

## Ground truth before design

No assumed facts. Every load-bearing claim about current code is verified in
THIS session and cited `file:line` — the plan carries a **Ground truth**
section with the evidence (or per-area citations for small plans).

- Call-site claims are grep-proven ("repo-wide grep confirmed these are the
  only two-arg call sites"), not remembered.
- Test pins are listed by path:line with what they currently assert.
- If a claim cannot be verified yet, the plan makes VERIFYING it an explicit
  phase — data first, no repo changes — never a silent assumption.
- Docs claims count too: cite the book page and line when the plan
  contradicts or relies on documented behavior.

## Describe the system, not just the diff

A plan that only names edits is not self-contained: the implementer cannot
judge whether an edit honors the law. Every plan therefore carries, before
the execution graph and task briefs:

- **Current situation** — how the system works today: the old law, where its
  home is, the core logic and the data flow that makes the symptom natural.
  Fold the load-bearing code fragments directly into the prose (small,
  verbatim, with `path:line`), not just a citation to go read the file later.
- **Data flow** — trace the actual path of the datum through each layer from
  input to observable output (e.g. source text → lexer → parser → solver →
  wire envelope → UI), naming the functions/types at each hop. The same
  trace appears for the expected shape when the change reroutes it.
- **Core logic** — the mechanism (state, invariants, decisions) stated in
  prose plus the few decisive fragments; explain why the current code
  produces the behaviour, not merely what line changes.
- **Expected behaviour** — the end state a user or caller observes, with
  acceptance criteria a reviewer can check.
- **User journey and user code usage** — walk the concrete path a user takes
  (what they type, run, click, or send) and show the actual calling code /
  input snippet before and after the change, in this repo's real syntax and
  API spellings. If the change has no user-facing surface, say so and show
  the caller-facing (internal or embedder) usage instead.
- **Fold, don't dump** — include only the fragments that carry the logic; a
  plan is still a contract, not a copy of the source tree.

## Format

Sections, in order — keep the task structure greppable, so one task's text
can be lifted out and executed by a fresh subagent alone:

1. `# <title>` — the law in one line if possible.
2. `## Goal` — what and why: the itch, and the unsystematic thing observed
   (name the old law that owns it).
3. `## Current situation` — today's mechanism: old law, core logic, data
   flow, folded core code fragments (`path:line`).
4. `## Expected behaviour` — the observable end state, acceptance criteria,
   and the concrete user journey plus user code usage (before/after
   snippets; or the caller-facing usage when there is no user surface).
5. **The law / decision cascade** — bullets, ALL binding on the implementer.
   Keep the law separate from its derived consequences; consequences are
   checkable, the law is the judge.
6. `## Ground truth` — the verified evidence (see above).
7. `## Execution graph` — **the swarm schedule**, stated before the task
   briefs. This section is what `batch-plan-impl` reads to fan out parallel
   subagent sessions; it must be schedulable without re-deriving the design:
   - a markdown table with one row per task:
     `| wave | task | title | declared file scope | depends on | relay facts |`
     (`depends on` = task IDs or `none`; `relay facts` = exact facts a
     sibling task may need mid-flight, or `none`);
   - **task IDs are stable and semantic** (`1A`, `1B`, `2A`, ...); each ID
     appears in the table and in exactly one `### Task <id> — <title>`
     brief under `## Phases`;
   - **a wave is the parallel dispatch and landing unit**: every task in
     a wave has a **disjoint declared file scope** (exact paths/globs) and
     no dependency on another task in the same wave. Two tasks that write
     the same file are in different waves (or split at a clean file
     boundary into separate tasks); a task must never consume a sibling's
     mid-flight output;
   - a task may consume a sibling's *facts* (names, signatures, pinned
     numbers) only when the plan names those facts in `relay facts`; then
     the watcher relays them without coupling the writes. Missing facts
     mean a dependency in a strictly later wave;
   - **default to parallel**: split independent concerns along file/module
     boundaries so a wave fans out 2–4 parallel subagent tasks; more than
     four needs a recorded reason in the plan. Serialize only true output
     dependencies or overlapping-file ownership; a one-task wave states
     why it is inherently serial. Do not split a single-file edit into
     artificial parallel tasks — parallelize across files/modules;
   - **each wave leaves every gate green** and is the review/landing unit
     (from `batch-plan-impl`: one watcher for the wave, one plan-alignment
     review of the landed wave in the branch-tip worktree, fix rounds
     routed per task scope); the append-only batch branch is
     squash-merged into `main` ONCE, after the last wave — never rebased
     mid-batch; parallelism never crosses waves, and each task is a
     concurrent build tree on one machine, which is why 2–4 is the width;
   - `## Phases` are dependency milestones/groupings, not automatically
     waves; if the task graph shows two phases' tasks are independent and
     touch disjoint scopes, the execution graph may pack them into the
     same wave. When a task graph is amended during execution, the
     `batch-plan-impl` orchestrator records the amendment in its run log.
8. `## Phases` — ordered milestone sections containing the task briefs;
   every task brief is **self-contained, standalone prompt-ready** and
   matches the execution graph (`### Task <id> — <title>`):
   - state the binding law excerpt/constraints the task implements (repeat
     them — a fresh subagent receives only this brief);
   - exact current behaviour / files/line references the task changes;
   - acceptance criteria (tests to add/flip, gates to run, exact
     behavior/message shapes — never vibes);
   - exact declared file scope (the same list as the graph row): the
     task may edit ONLY these paths; if it cannot complete within them,
     it stops and reports rather than editing outside;
   - what is out of scope for this task (don't anticipate other waves).
   - tasks in the same wave are independent and may be dispatched in
     parallel; tasks in later waves may rely on the planned interfaces the
     plan names, never on unstated sibling output.
9. `## Gates` — the exact commands, per AGENTS.md, and which lanes the
   change triggers: the baseline checks (`cargo fmt --all --check`,
   `cargo clippy --workspace --all-targets`) and only the targeted tests
   directly related to the change (`cargo nextest run -p <crate>
   [--test <suite>]`) — NEVER the full test suite; the wasm release lane
   when lexer/parser/`rut-lsp-wasm`/TextMate move; `mdbook build` (en +
   zh) + pot re-extract + PO folds when prose moves; `book_blocks` when
   book code moves; `pack-std.cjs --check` when std surface moves. This
   section is the whole plan's gate list: `batch-plan-impl`'s landing
   session runs exactly these commands over the merged tree before
   `main` moves.
10. `## Out of scope` — explicit non-goals, INCLUDING the human acts (std
   publish, version bumps, deploys) so no implementer drifts into them.

## Self-containment (the plan travels alone)

Zero conversation context rides with a task or wave. Therefore:

- Full paths, real identifiers, spelled-out signatures. No "as discussed",
  no "the approach we agreed on", no unresolved pronouns.
- The current situation, core logic, data flow, expected behaviour, user
  journey, and user code usage are written out in the plan itself — not
  left implicit in the diff or deferred to the repository.
- Acceptance criteria are checkable statements — test names to add/flip,
  gates to pass, exact message shapes — never vibes ("make it clean").
- Each task brief carries enough of the law, scope, and acceptance criteria
  to be dispatched alone as a subagent prompt; repeat binding constraints
  inside each brief rather than pointing back vaguely to another task.
- Names and behaviors the plan coins (a new door, a message family) are
  defined once, precisely, where they are introduced.
- Cross-task dependencies are explicit in the execution graph: either a
  later-wave dependency on landed output, or a named `relay facts` entry
  carrying the exact fact a sibling needs mid-flight. No sibling task
  guesses another task's names, signatures, or pinned values.

## Size discipline

- **Small mechanical change** → a one-wave plan: Goal / Current situation
  (with the decisive fragments and data flow) / Expected behaviour (user
  journey + usage snippet) / Changes (numbered per file, verbatim signatures
  for new code) / Gates / Out of scope. A few thousand words at most; a plan
  is overhead past its risk.
- **Systemic change** → the full shape: law + ground truth + execution graph
  (waves of disjoint parallel tasks) + prompt-ready task briefs; each wave
  leaves the gates green and states the dependency order ("Wave 2 requires
  Wave 1's interface, not polish").
- The plan is DONE when a fresh reviewer could diff the landed code against
  the plan text and every line is either honored or consciously superseded
  by the plan's own words.

## Pre-flight audit — reject your own plan before saving

Run down the list; any NO means fix the plan first:

1. Does a stated law exist, and could a reviewer check every change against it?
2. Is any edit justified only by its symptom? (derive it or kill it)
3. Does the plan say what dies? (deletions listed beside additions)
4. Would the fresh-restart design contain this shape?
5. Is anything kept for compatibility with no living consumer? (delete it)
6. Are all load-bearing facts cited from this session's reading?
7. Does the plan describe the current situation with folded core code
   fragments, core logic, and the data flow through each layer?
8. Does it state the expected behaviour, user journey, and concrete user
   code usage (or caller-facing usage when no user surface exists)?
9. Does the plan carry an `## Execution graph` table with stable task IDs,
   waves, exact file scopes, `depends on`, and `relay facts`?
10. Is every task in a wave disjoint in file scope, free of same-wave
    mid-flight dependencies, and are independent concerns split into
    parallel tasks (with a stated reason for any one-task wave)?
11. Is every `### Task <id>` brief self-contained and prompt-ready — law
    excerpt, current facts, exact scope, acceptance criteria, tests, and
    explicit out-of-scope?
12. Does each wave leave every gate green, with gates spelled as commands?
13. Could a stranger implement every task correctly from the text alone?
14. Is out-of-scope explicit, including the human acts?

## Saving

- Write to `~/.opencode/plan/<slug>.md` — the slug names the law
  (e.g. `one-name-law-and-ctor-hover.md`, `http-url-only-verbs.md`).
- Tell the user where the plan is. A saved plan is a proposal — how (and
  whether) it gets executed is the user's call, never implied by saving it.
- Landing is always the `batch-plan-impl` skill (AGENTS.md's landing
  law): workers in linked worktrees under `.worktrees/`, an append-only
  batch branch, one squash commit into `main`, then `ff main` and the
  branch's deletion. A plan is never implemented by editing the main
  checkout, and it runs when the user says so ("go", "execute the
  plan", `use batch-plan-impl`) — never merely because it was saved.
