---
name: User Journey Test
description: Simulated-user exploratory testing of a language/toolchain — run N real-user explorers against the built CLI (valid and intentionally mistaken code, iterative development, multi-package projects, host/provider packages), collect evidence, analyze root causes, then write law-based fix plans. Use when the user asks for user-journey-test, simulated-user testing, exploratory user-journey testing, or a bug-hunting campaign with follow-up fix plans.
---

# User Journey Test

Run a **simulated-user user-journey-test campaign** against the toolchain, then
turn the evidence into systemic fix plans. This skill is for finding what
real users actually hit — not for running the existing test suite, and not
for fixing code during exploration.

The campaign has four phases:

1. **Explore** — N simulated users exercise the built CLI and toolchain.
2. **Analyze** — root-cause every serious finding and cluster the findings.
3. **Plan** — write one or more English fix plans from the systemic analysis,
   following the repo's plan rules.
4. **Report** — summarize evidence, root causes, and saved plans for the user.

**Do not modify the repository during phases 1–2.** Explorers and analysts
are read-only consumers of the repo and the prebuilt CLI. All scratch work,
reports, and analysis live in a persistent findings root (never `/tmp`).

---

## Parameters

- **N = 80** total experimenters by default (10 rounds × 8 explorer slots).
  Honor a user-supplied N.
- **C = 4** concurrent experimenters by default. Honor a user-supplied
  concurrency. Keep C explorer subagents active: start C immediately, and
  whenever one finishes, launch the next queued assignment **without waiting
  for the rest of its round**. Round labels are an organizational device,
  not a barrier.
- **Persistent root**: `$HOME/.opencode/user-sim/` by default (or the path
  the user names). Never store reports/fixtures in `/tmp`. Suggested layout:
  - `BRIEF.md` — the shared explorer brief below
  - `STATE.md` — launched/completed/active counters and current assignment
  - `FINDINGS.md` — merged ledger of findings
  - `r<RR>-a<A>/` — one explorer's scratch packages and `report.md`
  - `analysis/` — read-only root-cause reports and minimal repros
  - `summary.md` — final campaign synthesis
- **CLI under test**: build it once up front from the current tree (e.g.
  `cargo build -p <cli-package> --bin <bin>`) and give explorers the binary
  path. Explorers must not rebuild the workspace.
- **Analysis subagents do not count toward C.** They run in parallel with
  explorers whenever serious findings appear.

---

## Phase 1 — Explore

### Shared explorer brief

Before dispatching, write `BRIEF.md` in the persistent root. Every explorer
reads it first. It must include:

1. **Role and constraints**
   - You are a simulated user doing black-box exploratory testing of the
     language/toolchain, using only the built CLI plus read-only inspection
     of docs/examples/manifests.
   - Never edit the repository, never run git/cargo build/test inside it,
     never use the network, and never spawn more agents.
   - Work only in your assigned scratch directory under the persistent root.
   - Wrap every CLI invocation with a timeout (e.g. `timeout 30 …`).
2. **What makes a valid test project**
   - Minimal project/manifest shape, root module location, how path deps to
     repo packages are written, where docs/examples live, and which helper
     commands exist (`run`, `fmt`, `dump`, `pack`, `new`, `install`,
     `publish`, …).
3. **How much to probe**
   - At least **8 distinct probes** per assignment unless the assignment says
     otherwise: **≥4 valid** programs/cases, **≥3 knowingly wrong/mistaken**
     user edits (typos, missing types/semicolons/braces, wrong argument or
     field types, bad imports, illegal statements, bad manifests, invalid
     wire input, etc.), plus **≥1 edge case**.
   - Separate “the user made a mistake” (tool should diagnose cleanly with a
     nonzero exit) from “the tool is wrong” (panic, ICE/backtrace, hang,
     wrong result, valid documented program rejected, invalid code silently
     accepted, missing/wrong source location).
4. **Develop iteratively — not one-shot**
   - Build every project in **≥4–6 visible iterations**, running the CLI
     after each: skeleton → first feature → second feature/module → split
     into packages → realistic refactor/edit → test data / error cases.
   - Include edits a real user makes while growing the project (rename/add a
     field, change a type, break then fix a call, add an import/dep) and keep
     some genuinely mistaken edits as probes.
   - Keep an **Iteration log** in `report.md` (iteration, change, command,
     result) and name which iteration exposed each finding.
5. **Evidence and report format**
   - `report.md` sections: Summary; Iteration log; Probes table (expected,
     actual, verdict); Findings details; Passed/verified-good list.
   - Every finding needs: exact repro path (with manifest/source snippet or
     input bytes), exact command, exit code, verbatim actual output, expected
     behavior, and a severity:
     - **P0** — panic/ICE/backtrace, hang/timeout, wrong runtime result on a
       valid program, documented valid program rejected, invalid code
       silently accepted with wrong behavior, memory/validation crash.
     - **P1** — wrong/misleading diagnostic, missing span/location, serious
       doc-vs-behavior mismatch, broken normal-user CLI workflow, real
       security/visibility/API-contract violation.
     - **P2** — minor wording, caret, UX, or doc nit.
   - Verify suspicions with a minimal repro; never report speculation. Say
     what passed cleanly too.
   - Final explorer response must use the **exact mandatory template** (same
     keys/labels/order for every explorer; no headings/extra prose; repeat
     `- [P#] ...` bullets; `- none` when empty; full detail belongs in
     `report.md`):

     ```text
     ROUND: <R> AGENT: <A> — <assignment title>
     PROBES: <N> (valid <V>, invalid <I>)
     FINDINGS: P0 <n>, P1 <n>, P2 <n>
     REPORT: <absolute path to report.md>
     HEADLINE: <one-line summary>
     FINDINGS_LIST:
     - [P2] <short finding title>
     - [P1] <short finding title>
     ```

     Every finding bullet MUST begin with its severity tag (`[P0]`, `[P1]`, or `[P2]`);
     assignment prompts must explicitly require this template, and
     the orchestrator normalizes any already-finished report into the same
     schema before aggregation.
6. **Assignment theme and scratch/report paths**
   - One assignment per explorer from the campaign schedule below.

### Assignment diversity (10 rounds × 8 archetypes = 80)

Mix **valid programs and wrong user code**; include **multi-package projects**
from the start once basics are covered. A recommended schedule:

- **Round 1 — Language basics & error UX**
  1. hello-world/imports/duplicate declarations; 2. primitive types/casts/
     arithmetic/traps; 3. functions/closures/recursion/call errors;
  4. control flow (`if`/`while`/`for`/`break`/`continue`/`when`);
  5. strings/escapes/unicode/f-strings; 6. arrays/indexing/iteration/OOB;
  7. maps/optionals/`?T`/`!`/`nil`; 8. malformed syntax/manifests/garbage.
- **Round 2 — Data modeling, modules, real multi-package projects**
  1. structs/record literals/field visibility/methods; 2. interfaces/dispatch/
     generics; 3. enums/payloads/exhaustive `when`; 4. multi-package
     workspace imports/re-exports/visibility; 5. host-package declarations &
     manifest validation; 6. multi-package Markdown parser; 7. protobuf-like
     wire codec; 8. small edge-function scheduler.
- **Round 3 — Realistic multi-package systems**
  Markdown parser variants (2), protobuf codec variants (2), edge scheduler
  variants (2), library+app/CLI projects (2) — each developed incrementally
  with realistic bugs/mistakes and malformed external inputs.
- **Round 4 — Runtime semantics & data structures**
  collections/aliasing, maps/sets, strings/bytes/UTF-8, numeric boundaries
  & checked/wrapping/div-zero, traps/panics/nil asserts/OOB, recursion and
  stack limits, disposal/`[disposal]`/weak/opaque, generics/monomorphization.
- **Round 5 — Async, futures, errors**
  `async`/`await`/`sleep`, cold futures/join/drive, `launch_future`/abort,
  error-pair `(T, err)` workflows, panics inside futures, async generic/
  loops, concurrent-ish scheduling via futures, misuse (await outside async,
  awaiting non-future, cancellation/timeout edge cases).
- **Round 6 — Host packages & provider implementations**
  TCP/WebSocket-style host APIs built with `host function` + `opaque` +
  provider manifests; custom provider crates in the repo's Rust/WASI 0.3/
  web-wasm provider shapes where feasible; direct cargo provider rebuild
  recipes/flags and committed-artifact validation (there is no CLI
  provider-artifact build/check subcommand), descriptor/registration/boot
  errors, missing artifacts/grants/imports, async rows, malformed packets.
- **Round 7 — CLI & workflow**
  `new` scaffolding, `fmt` (valid/invalid/idempotence/`--check`), `pack`
  determinism + run from zip, `install`/lock/offline failures, `dump`
  (package-aware and loose-file), `publish` argument/auth/offline refusal,
  path/manifest/unknown-command errors (including that no provider
  artifact-build/check command exists).
- **Round 8 — Adversarial & parser/type-system edges**
  deep nesting, huge/unicode literals, BOM/CRLF/malformed UTF-8, empty/
  imports-only files, duplicate declarations/shadowing, generic arity/
  mismatch, visibility/interface conflicts, malformed dependency graphs,
  cycle/self-dependency inputs.
- **Round 9 — Composed multi-package apps & interop**
  Projects consuming repo packages (`ink`, `flow`, `json`, `sse`, `http`,
  etc.) alongside local libraries/apps; cross-package type contracts,
  re-exports, feature composition, realistic user refactors and errors.
- **Round 10 — Regression & mixed adversarial**
  Retest every P0/P1 found in Rounds 1–9 (exact repros, expect status/
  explanation if still broken), plus fresh mixed valid/invalid real-user
  work and adversarial edge cases.

Adapt assignments to the actual project under test (language syntax,
package model, supported host/provider features); keep both valid and wrong
user code in every batch.

### Orchestration loop

- Write `BRIEF.md`, `STATE.md`, and the assignment queue before launching.
- Launch assignments as `subagent` calls with a short prompt: read
  `BRIEF.md`, assignment title, scratch/report paths, and any extra focus.
- Keep **C explorers active**: when a result arrives, record its completion
  in `STATE.md`, copy any report written elsewhere into the persistent root,
  and immediately launch the next queued assignment if active < C and total
  launched < N.
- **Do not wait for a whole round to finish** before launching the next
  round's assignments. Stop launching once N have been started.
- Do not poll or sleep for subagents; rely on completion notifications.
- Copy reports from old paths if an explorer was mispointed; never lose
  evidence.

---

## Phase 2 — Root-cause analysis

For every **P0 and P1** finding (and clustered P2s), dispatch a read-only
**analysis subagent** (these are outside the explorer concurrency limit):

- It must not edit the repository or run destructive commands.
- Reproduce the issue with the prebuilt CLI in
  `persistent-root/analysis/<topic>/`.
- Find the **root cause** in source with `file:line`: the owning function,
  state, invariant, diagnostic path, parser recovery/emitter/runtime code.
  Fold/quoted key snippets into the analysis.
- Explain the current law/mechanism that makes the behavior natural, the
  intended law from docs/tests, existing test coverage/gaps, and the
  minimal principled fix + regression test location(s).
- Map any documentation mismatch to the exact doc page/line.
- Write `analysis/<topic>.md`; final response ≤15 lines (root cause,
  `file:line`, fix scope, report path).

Dispatch analyses as soon as serious findings arrive (do not wait for all N
to finish). If two findings share a suspected mechanism, analyze them
together. When a new related finding arrives after an analysis finished,
send that analyst a follow-up or dispatch a delta analysis covering the new
repro and whether the same root cause explains it.

Maintain `/home/a/.opencode/user-sim/FINDINGS.md` (or the configured root's
ledger) with: severity, title, repro path, first round/agent, command,
actual vs expected, status (duplicate/linked/root-caused), and links to
analysis reports. Merge duplicates by root cause rather than counting them
as independent bugs.

---

## Phase 3 — Systemic analysis and fix plans

After **all N = 80 experimenters complete** (and active analyses finish):

1. **Complete the ledger.** Verify every expected report exists; fill gaps;
   count probes, valid/invalid split, and P0/P1/P2 totals. Re-run the exact
   repro of each P0/P1 once from the current tree (still read-only) to
   confirm it is not a test-harness artifact.
2. **Synthesize systematically — not a bug list.**
   - Group findings by **producing mechanism/law**, not by symptom or file:
     e.g. parser recovery/error production, condition type checking,
     expression-typing/coercion, visibility resolution, package graph/
     manifest validation, codegen/emitter validation, runtime value model,
     CLI diagnostics/exit-code contract, documentation-drift law, provider
     boot/binding contracts.
   - For each cluster: name the old law/owner that makes the behavior
     natural, the evidence (repros + analysis `file:line`), blast radius
     (all affected syntax/APIs/commands), duplicate findings folded in,
     existing vacuous/missing tests, and the one mechanism that should own
     the answer.
   - Distinguish: real implementation bug; contract/doc drift; missing
     validation/diagnostic; unsafe silent acceptance; test gap/vacuous pin;
     pure UX nit. Record findings that are not worth a fix and why.
   - Write `summary.md` in the persistent root (systemic analysis, clusters,
     severity counts, affected areas, open questions, evidence links).
3. **Read the repo's plan rule before writing plans.**
   Read `.opencode/skills/plan-rule/SKILL.md` (or the repo's plan-rule
   skill) and follow it strictly. Saved plans are proposals — do **not**
   implement them unless the user later asks.
4. **Write one or more English fix plans** in the repo's plan directory
   (`$HOME/.opencode/plan/<slug>.md` by default).
   - Prefer **one law-based plan per systemic cluster**; merge clusters that
     share one mechanism. Do not emit one patch-list plan per bug. If the
     findings naturally split into independent laws/areas, write multiple
     plans with a short index in `summary.md` linking them.
   - Each plan must include: the named **law** and its derived cascade
     (with explicit deletions of old laws/checks/docs/tests, no backward
     compatibility); **Current situation** with fold-quoted core logic/data
     flow; **Expected behaviour** with acceptance criteria; **user journey
     and concrete rut/user code usage** before/after; **Ground truth**
     verified in this session (`file:line`, grep-proven call sites, test
     pins `path:line`); an **Execution graph** with phases/waves and
     disjoint task scopes that fresh subagents can implement and review;
     **gates** (related tests/clippy/fmt/docs only — never the full
     workspace test suite); and a mapping from each finding to the law/
     task/deletion that resolves or rejects it.
   - Update pinned tests conceptually in the same plan change; never add
     compatibility shims/dual paths or keep dead names/aliases.
   - Use exact verified repros as test scenarios, and note which existing
     vacuous tests must become real assertions.
5. **Pre-flight audit** every plan against the plan-rule skill's checklist
   before saving: law first, no patch tells, one home per rule, deletions
   listed, no backward compat, ground truth cited, phases all green, disjoint
   task scopes, self-contained briefs, contradiction sweep.

---

## Phase 4 — Final report

Report to the user concisely:

- Campaign totals: N launched/completed, probes run, valid vs invalid,
  P0/P1/P2 counts.
- Top systemic clusters (not just bug titles), with evidence/analysis links.
- Plans written: paths, the law each names, which findings/clusters each
  resolves, and what is explicitly rejected/deferred.
- Where all reports, analyses, ledgers, and plans live.
- Confirm the repository was not modified during exploration/analysis (only
  the saved plans in the plan directory; any skill/doc edit requested by the
  user is called out separately).

Never silently fix findings inside this skill; fixing happens only through a
later explicit implementation request (e.g. the repo's batch-plan
implementation skill).
