//! End-to-end acceptance pins for the async state-and-ownership law:
//! live-across-await state + init_bits, runtime child ownership and
//! recursive cancellation, completer answer ownership, one-shot abort,
//! priority/FIFO scheduling, and the numeric sign-range diagnostic.

mod common;
use common as rut_vm;

use std::cell::RefCell;
use std::rc::Rc;

use rut_driver::Pkg;
use rut_vm::interp::{Limits, Vm};

/// The ink pkg as its crate carries it — the zip's members (the mount
/// reads the declared host rows and the package's committed provider
/// artifacts).
fn ink_pkgs() -> Vec<Pkg> {
    common::zip_pkgs("ink")
}

fn program_of(pkgs: &[Pkg]) -> rut_driver::Bundle {
    pkgs.iter()
        .cloned()
        .fold(rut_driver::Bundle::builder().root("app"), |b, p| b.pkg(p))
        .build()
}

fn setup(src: &str) -> (Vm, Rc<RefCell<Vec<String>>>) {
    let mut pkgs: Vec<Pkg> = ink_pkgs();
    pkgs.push(
        Pkg::builder("app", src)
            .manifest(rut_driver::Manifest::lib("app", &["ink"]))
            .build(),
    );
    let sink = Rc::new(RefCell::new(Vec::<String>::new()));
    let limits = Limits {
        fuel: Some(4_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let vm = common::boot_program(program_of(&pkgs), limits, Some(sink.clone()));
    (vm, sink)
}

/// The host loop: drain the ready queue, wake timers by advancing the
/// virtual clock. Capped, so a stalled loop fails instead of hanging.
fn run_loop(vm: &mut Vm, cap: usize) {
    for _ in 0..cap {
        vm.run_ready().expect("run_ready");
        match vm.next_deadline() {
            Some(d) => vm.set_now(d),
            None => {
                if vm.pending_tasks() == 0 {
                    return;
                }
            }
        }
    }
    panic!(
        "the driving loop stalled: {} task(s) pending",
        vm.pending_tasks()
    );
}

fn run_main(src: &str, cap: usize) -> (Vm, Vec<String>) {
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, cap);
    let lines = sink.borrow().clone();
    (vm, lines)
}

fn count(lines: &[String], wanted: &str) -> usize {
    lines.iter().filter(|l| l.as_str() == wanted).count()
}

fn compile_app(src: &str) -> rut_driver::CompiledRun {
    rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", src).build())
        .build()
        .compile()
        .expect("the module composes")
}

/// A `[disposal]`-marked struct that logs through the ink logger when
/// the engine releases it.
const DROPLOG: &str = r#"
struct DropLog { log: opaque; tag: str;
    function new(log: opaque, tag: str) -> Self { return Self { log: log, tag: tag }; }

    [disposal] function dispose_log(self, cx: DisposalContext) {
        logger_log(self.log, 2, self.tag);
    }
}
"#;

fn with_droplog(body: &str) -> String {
    format!("{DROPLOG}{body}")
}

// ---- 1. Scratch/state ----------------------------------------------------

fn live_strings_src(n: usize) -> (String, i32) {
    let mut src = String::from(
        r#"import { create_logger, logger_log } from "ink";
import { launch_future, sleep } from "builtin";

async function report(log: opaque) -> nil {
"#,
    );
    let mut sum = 0i32;
    for i in 0..n {
        src.push_str(&format!("    let a{i} = f\"s{i}\";\n"));
        sum += format!("s{i}").len() as i32;
    }
    src.push_str("    await sleep(5);\n    let sum = 0;\n");
    for i in 0..n {
        src.push_str(&format!("    sum += a{i}.len();\n"));
    }
    src.push_str(
        "    logger_log(log, 2, f\"sum={sum}\");\n}\n\n\
offer function main() -> nil {\n    let log = create_logger(\"t\");\n    launch_future(report(log));\n}\n",
    );
    (src, sum)
}

#[test]
fn live_string_locals_across_await_scale_without_a_scratch_pool() {
    for n in [43usize, 200] {
        let (src, want) = live_strings_src(n);
        let (vm, lines) = run_main(&src, 100);
        assert_eq!(lines, vec![format!("sum={want}")], "{n} live strings");
        assert_eq!(vm.now_ms(), 5);
    }
}

#[test]
fn conditional_disposal_across_await_fires_once_at_cancel() {
    let body = r#"
import { DisposalContext, launch_future, sleep, LaunchedFutureHandle } from "builtin";
import { create_logger, logger_log } from "ink";

async function victim(log: opaque, take: bool, tag: str) -> nil {
    let d: ?DropLog = nil;
    if (take) {
        d = DropLog::new(log, tag);
    }
    logger_log(log, 2, f"park:{tag}");
    await sleep(60);
    logger_log(log, 2, f"unreachable:{tag}");
}

async function killer(log: opaque, a: LaunchedFutureHandle<nil>, b: LaunchedFutureHandle<nil>) -> nil {
    await sleep(10);
    let _ = a.abort();
    let _ = b.abort();
    await sleep(5);
    logger_log(log, 2, "killer:done");
}

offer function main() -> nil {
    let log = create_logger("t");
    let a = launch_future(victim(log, true, "drop:taken"));
    let b = launch_future(victim(log, false, "drop:never"));
    launch_future(killer(log, a, b));
}
"#;
    let (vm, lines) = run_main(&with_droplog(body), 200);
    assert_eq!(
        count(&lines, "drop:taken"),
        1,
        "initialized conditional local disposes once: {lines:?}"
    );
    assert_eq!(
        count(&lines, "drop:never"),
        0,
        "uninitialized branch must not dispose: {lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l.starts_with("unreachable:")),
        "{lines:?}"
    );
    assert!(lines.contains(&"killer:done".to_string()), "{lines:?}");
    assert_eq!(vm.now_ms(), 15, "cancelled sleep left the timer lane");
}

#[test]
fn many_dead_pre_await_temporaries_are_not_promoted_or_leaked() {
    let mut body = String::from(
        r#"import { create_logger, logger_log } from "ink";
import { launch_future, sleep } from "builtin";

function size(s: str) -> i32 { return s.len(); }

async function job(log: opaque) -> nil {
    let acc = 0;
"#,
    );
    let mut want = 0i32;
    for i in 0..160 {
        body.push_str(&format!("    acc += size(f\"dead:{i}\");\n"));
        want += format!("dead:{i}").len() as i32;
    }
    body.push_str(
        r#"    await sleep(5);
    logger_log(log, 2, f"acc={acc}");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(job(log));
}
"#,
    );
    let (mut vm, sink) = setup(&body);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 100);
    assert_eq!(
        *sink.borrow(),
        vec![format!("acc={want}")],
        "dead temporaries computed the right sum"
    );
    assert_eq!(vm.now_ms(), 5);
    let base = vm.heap_usage();
    for _ in 0..3 {
        vm.call::<_, ()>("main", ()).expect("main");
        run_loop(&mut vm, 100);
    }
    assert_eq!(
        vm.heap_usage(),
        base,
        "dead pre-await temporaries neither leak nor double-release"
    );
}

// ---- 2. Ownership/cancel -------------------------------------------------

#[test]
fn parent_abort_cancels_retained_child_and_observers_see_cancelled() {
    let body = r#"
import { DisposalContext, Future, launch_future, sleep, LaunchedFutureHandle } from "builtin";
import { create_logger, logger_log } from "ink";

struct Slot { public f: ?Future<i32>; }

async function child(log: opaque) -> i32 {
    let c = DropLog::new(log, "drop:child");
    logger_log(log, 2, "child:start");
    await sleep(60);
    logger_log(log, 2, "child:end");
    return 5;
}

async function parent(log: opaque, seen: Slot) -> nil {
    let p = DropLog::new(log, "drop:parent");
    let f = child(log);
    seen.f = f;
    logger_log(log, 2, "parent:await");
    let v = await f;
    logger_log(log, 2, f"parent:got {v}");
}

async function joiner(log: opaque, f: Future<i32>, tag: str) -> nil {
    let j = DropLog::new(log, f"drop:joiner-{tag}");
    logger_log(log, 2, f"joiner:wait:{tag}");
    let v = await f;
    logger_log(log, 2, f"joiner:got:{tag}:{v}");
}

async function killer(log: opaque, h: LaunchedFutureHandle<nil>, seen: Slot) -> nil {
    await sleep(2);
    let pre: Future<i32> = seen.f!;
    launch_future(joiner(log, pre, "pre"));
    await sleep(8);
    let ok = h.abort();
    if (ok) { logger_log(log, 2, "aborted"); }
    await sleep(5);
    let post: Future<i32> = seen.f!;
    launch_future(joiner(log, post, "post"));
    await sleep(5);
    logger_log(log, 2, "killer:done");
}

offer function main() -> nil {
    let log = create_logger("t");
    let seen = Slot { f: nil };
    let h = launch_future(parent(log, seen));
    launch_future(killer(log, h, seen));
}
"#;
    let (vm, lines) = run_main(&with_droplog(body), 400);
    assert!(lines.contains(&"aborted".to_string()), "{lines:?}");
    assert!(!lines.iter().any(|l| l == "child:end"), "{lines:?}");
    assert!(!lines.iter().any(|l| l == "parent:got 5"), "{lines:?}");
    assert!(
        !lines.iter().any(|l| l.starts_with("joiner:got:")),
        "{lines:?}"
    );
    assert_eq!(count(&lines, "drop:parent"), 1, "{lines:?}");
    assert_eq!(count(&lines, "drop:child"), 1, "{lines:?}");
    assert_eq!(count(&lines, "drop:joiner-pre"), 1, "{lines:?}");
    assert_eq!(
        count(&lines, "drop:joiner-post"),
        1,
        "later slot.f! resolves Cancelled and cancels its awaiter: {lines:?}"
    );
    let done_at = lines
        .iter()
        .position(|l| l == "killer:done")
        .unwrap_or_else(|| panic!("killer did not finish: {lines:?}"));
    for tag in [
        "drop:parent",
        "drop:child",
        "drop:joiner-pre",
        "drop:joiner-post",
    ] {
        let at = lines
            .iter()
            .position(|l| l == tag)
            .unwrap_or_else(|| panic!("{tag} missing: {lines:?}"));
        assert!(
            at < done_at,
            "{tag} disposed at the abort checkpoint, before the killer's tail: {lines:?}"
        );
    }
    assert_eq!(vm.now_ms(), 20, "child's 60ms timer was cancelled");
}

#[test]
fn externally_minted_completer_survives_awaiter_abort() {
    let body = r#"
import { DisposalContext, Future, launch_future, sleep, completer, Completer, LaunchedFutureHandle } from "builtin";
import { create_logger, logger_log } from "ink";

async function awaiter(log: opaque, f: Future<i32>) -> nil {
    let d = DropLog::new(log, "drop:awaiter");
    logger_log(log, 2, "awaiter:wait");
    let v = await f;
    logger_log(log, 2, f"awaiter:got {v}");
}

async function killer(log: opaque, h: LaunchedFutureHandle<nil>, done: Completer<i32>) -> nil {
    await sleep(10);
    let ok = h.abort();
    if (ok) { logger_log(log, 2, "aborted"); }
    await sleep(5);
    let r = done.resolve(7);
    logger_log(log, 2, f"resolve={r}");
}

offer function main() -> nil {
    let log = create_logger("t");
    let (f, done) = completer::<i32>();
    let h = launch_future(awaiter(log, f));
    launch_future(killer(log, h, done));
}
"#;
    let (vm, lines) = run_main(&with_droplog(body), 200);
    assert!(lines.contains(&"awaiter:wait".to_string()), "{lines:?}");
    assert!(lines.contains(&"aborted".to_string()), "{lines:?}");
    assert!(
        lines.contains(&"resolve=true".to_string()),
        "externally minted future stays resolvable: {lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l.starts_with("awaiter:got")),
        "{lines:?}"
    );
    assert_eq!(count(&lines, "drop:awaiter"), 1, "{lines:?}");
    assert_eq!(vm.now_ms(), 15);
}

#[test]
fn child_handed_to_launch_future_survives_parent_abort() {
    let body = r#"
import { DisposalContext, Future, launch_future, sleep, LaunchedFutureHandle } from "builtin";
import { create_logger, logger_log } from "ink";

async function child(log: opaque) -> str {
    let c = DropLog::new(log, "drop:child");
    logger_log(log, 2, "child:start");
    await sleep(40);
    logger_log(log, 2, "child:end");
    return "done";
}

async function parent(log: opaque) -> nil {
    let p = DropLog::new(log, "drop:parent");
    let f: Future<str> = child(log);
    let _h = launch_future(f);
    logger_log(log, 2, "parent:join");
    let v = await f;
    logger_log(log, 2, f"parent:got {v}");
}

async function killer(log: opaque, h: LaunchedFutureHandle<nil>) -> nil {
    await sleep(10);
    let ok = h.abort();
    if (ok) { logger_log(log, 2, "aborted"); }
}

offer function main() -> nil {
    let log = create_logger("t");
    let h = launch_future(parent(log));
    launch_future(killer(log, h));
}
"#;
    let (vm, lines) = run_main(&with_droplog(body), 400);
    assert!(lines.contains(&"aborted".to_string()), "{lines:?}");
    assert!(lines.contains(&"child:end".to_string()), "{lines:?}");
    assert_eq!(count(&lines, "drop:parent"), 1, "{lines:?}");
    assert_eq!(count(&lines, "drop:child"), 1, "{lines:?}");
    assert!(
        !lines.iter().any(|l| l.starts_with("parent:got")),
        "{lines:?}"
    );
    assert_eq!(vm.now_ms(), 40, "launched child ran its own 40ms sleep");
}

#[test]
fn completer_minted_inside_parent_is_cancelled_with_parent() {
    let body = r#"
import { DisposalContext, launch_future, sleep, completer, Completer, LaunchedFutureHandle } from "builtin";
import { create_logger, logger_log } from "ink";

struct CBox { public done: ?Completer<str>; }

async function parent(log: opaque, box: CBox) -> nil {
    let (f, done) = completer::<str>();
    box.done = done;
    logger_log(log, 2, "parent:minted");
    let v = await f;
    logger_log(log, 2, f"parent:got {v}");
}

async function killer(log: opaque, h: LaunchedFutureHandle<nil>, box: CBox) -> nil {
    await sleep(10);
    let ok = h.abort();
    if (ok) { logger_log(log, 2, "aborted"); }
    await sleep(5);
    let done: Completer<str> = box.done!;
    let r = done.resolve("late");
    logger_log(log, 2, f"resolve={r}");
}

offer function main() -> nil {
    let log = create_logger("t");
    let box = CBox { done: nil };
    let h = launch_future(parent(log, box));
    launch_future(killer(log, h, box));
}
"#;
    let (_vm, lines) = run_main(&with_droplog(body), 200);
    assert!(lines.contains(&"aborted".to_string()), "{lines:?}");
    assert!(
        lines.contains(&"resolve=false".to_string()),
        "owned completer future was cancelled with its parent: {lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l.starts_with("parent:got")),
        "{lines:?}"
    );
}

// ---- 3. Completer answer lifetime ---------------------------------------

#[test]
fn completer_answer_lifetime_survives_producer_drop_and_stays_clean() {
    let src = r#"
import { Future, launch_future, sleep, completer, Completer } from "builtin";
import { create_logger, logger_log } from "ink";

async function consumer(log: opaque, f: Future<str>, tag: str) -> nil {
    let v = await f;
    let v2 = v.len(); logger_log(log, 2, f"{tag}:got={v} len={v2}");
}

async function producer_heap(log: opaque, done: Completer<str>, tag: str) -> nil {
    await sleep(3);
    let s = f"heap:{tag}";
    let r1 = done.resolve(s);
    let r2 = done.resolve("corrupt");
    logger_log(log, 2, f"heap:resolve={r1},{r2}");
}

async function producer_direct(log: opaque, done: Completer<str>, n: i32) -> nil {
    await sleep(4);
    let r1 = done.resolve(f"direct:{n}");
    let r2 = done.resolve("corrupt");
    logger_log(log, 2, f"direct:resolve={r1},{r2}");
}

async function producer_static(log: opaque, done: Completer<str>) -> nil {
    await sleep(5);
    let r1 = done.resolve("static:lit");
    let r2 = done.resolve("corrupt");
    logger_log(log, 2, f"static:resolve={r1},{r2}");
}

offer function main() -> nil {
    let log = create_logger("t");
    let (fh, dh) = completer::<str>();
    launch_future(consumer(log, fh, "heap"));
    launch_future(producer_heap(log, dh, "d1"));
    let (fd, dd) = completer::<str>();
    launch_future(consumer(log, fd, "direct"));
    launch_future(producer_direct(log, dd, 42));
    let (fs, ds) = completer::<str>();
    launch_future(consumer(log, fs, "static"));
    launch_future(producer_static(log, ds));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 100);
    let lines = sink.borrow().clone();
    for want in [
        "heap:resolve=true,false",
        "heap:got=heap:d1 len=7",
        "direct:resolve=true,false",
        "direct:got=direct:42 len=9",
        "static:resolve=true,false",
        "static:got=static:lit len=10",
    ] {
        assert!(
            lines.iter().any(|l| l == want),
            "want {want:?} in {lines:?}"
        );
    }
    let base = vm.heap_usage();
    for _ in 0..3 {
        vm.call::<_, ()>("main", ()).expect("main");
        run_loop(&mut vm, 100);
    }
    assert_eq!(
        vm.heap_usage(),
        base,
        "completer answers neither leak nor double-release"
    );
}

// ---- 4. Abort/scheduling -------------------------------------------------

#[test]
fn abort_is_one_shot_immediate_and_after_settle_with_one_disposal() {
    let body = r#"
import { DisposalContext, launch_future, sleep, LaunchedFutureHandle } from "builtin";
import { create_logger, logger_log } from "ink";

async function quick(log: opaque) -> nil {
    await sleep(5);
    logger_log(log, 2, "quick:done");
}

async function slow(log: opaque) -> nil {
    let d = DropLog::new(log, "drop:slow");
    await sleep(60);
    logger_log(log, 2, "slow:unreachable");
}

async function killer(log: opaque, q: LaunchedFutureHandle<nil>, s: LaunchedFutureHandle<nil>) -> nil {
    await sleep(1);
    let a1 = s.abort();
    let a2 = s.abort();
    logger_log(log, 2, f"immediate={a1},{a2}");
    await sleep(10);
    let a3 = q.abort();
    logger_log(log, 2, f"after={a3}");
    await sleep(5);
}

offer function main() -> nil {
    let log = create_logger("t");
    let q = launch_future(quick(log));
    let s = launch_future(slow(log));
    launch_future(killer(log, q, s));
}
"#;
    let (vm, lines) = run_main(&with_droplog(body), 200);
    assert!(lines.contains(&"quick:done".to_string()), "{lines:?}");
    assert!(
        lines.contains(&"immediate=true,false".to_string()),
        "{lines:?}"
    );
    assert!(lines.contains(&"after=false".to_string()), "{lines:?}");
    assert_eq!(count(&lines, "drop:slow"), 1, "{lines:?}");
    assert!(!lines.iter().any(|l| l == "slow:unreachable"), "{lines:?}");
    assert_eq!(vm.now_ms(), 16, "cancelled slow timer left the clock lane");
}

#[test]
fn woken_waiter_runs_before_a_freshly_launched_fifo_task() {
    let src = r#"
import { Future, launch_future, sleep, completer, Completer } from "builtin";
import { create_logger, logger_log } from "ink";

async function waiter(log: opaque, f: Future<nil>) -> nil {
    let _ = await f;
    logger_log(log, 2, "waiter woke 1");
}

async function fresh(log: opaque) -> nil {
    logger_log(log, 2, "fresh task ran");
}

async function orchestrator(log: opaque, f: Future<nil>, done: Completer<nil>) -> nil {
    await sleep(5);
    let _ = done.resolve(nil);
    launch_future(fresh(log));
    logger_log(log, 2, "orchestrator done");
}

offer function main() -> nil {
    let log = create_logger("t");
    let (f, done) = completer::<nil>();
    launch_future(waiter(log, f));
    launch_future(orchestrator(log, f, done));
}
"#;
    let (vm, lines) = run_main(src, 100);
    let waiter_at = lines
        .iter()
        .position(|l| l == "waiter woke 1")
        .unwrap_or_else(|| panic!("waiter did not wake: {lines:?}"));
    let fresh_at = lines
        .iter()
        .position(|l| l == "fresh task ran")
        .unwrap_or_else(|| panic!("fresh task did not run: {lines:?}"));
    assert!(
        waiter_at < fresh_at,
        "woken waiter (priority) must run before fresh FIFO task: {lines:?}"
    );
    assert_eq!(vm.now_ms(), 5);
}

#[test]
fn inline_cold_child_runs_before_an_unrelated_launched_sibling() {
    let src = r#"
import { launch_future } from "builtin";
import { create_logger, logger_log } from "ink";

async function child(log: opaque) -> str {
    logger_log(log, 2, "inline child ran");
    return "ok";
}

async function parent(log: opaque) -> nil {
    let f = child(log);
    let v = await f;
    logger_log(log, 2, f"parent got {v}");
}

async function sibling(log: opaque) -> nil {
    logger_log(log, 2, "sibling ran");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(parent(log));
    launch_future(sibling(log));
}
"#;
    let (vm, lines) = run_main(src, 100);
    let child_at = lines
        .iter()
        .position(|l| l == "inline child ran")
        .unwrap_or_else(|| panic!("inline child ran: {lines:?}"));
    let sibling_at = lines
        .iter()
        .position(|l| l == "sibling ran")
        .unwrap_or_else(|| panic!("sibling ran: {lines:?}"));
    assert!(
        child_at < sibling_at,
        "inline cold child (priority) beats unrelated launched sibling: {lines:?}"
    );
    assert!(lines.contains(&"parent got ok".to_string()), "{lines:?}");
    assert_eq!(vm.now_ms(), 0, "no timer was needed");
}

// ---- 5. Diagnostics end-to-end -------------------------------------------

#[test]
fn sleep_negative_literal_is_a_compile_span_diagnostic_not_a_runtime_trap() {
    let src = r#"
import { sleep } from "builtin";
offer function main() -> nil { let _ = sleep(-5); }
"#;
    let compiled = compile_app(src);
    let diags = compiled.diags();
    assert_eq!(diags.len(), 1, "one compile diagnostic: {diags:?}");
    let d = &diags[0];
    assert!(
        d.msg.contains("does not fit `u32`"),
        "the sign-range diagnostic: {}",
        d.msg
    );
    assert!(!d.msg.contains("Overflow"), "never a runtime Overflow trap");
    assert!(!d.file.is_empty(), "the diagnostic names its file: {d:?}");
    assert!(
        d.end > d.start,
        "the diagnostic carries a source span: {d:?}"
    );
    let out = common::GraphOutput::from_compiled(compiled);
    assert!(
        out.program.is_none(),
        "the rejected program is never emitted for runtime execution"
    );
}

#[test]
fn explicit_discard_controls_compile_and_run_as_documented() {
    let discard = r#"
import { sleep } from "builtin";
offer function main() -> nil {
    let _ = sleep(5);
}
"#;
    let out = common::GraphOutput::from_compiled(compile_app(discard));
    assert!(
        out.diags.is_empty(),
        "let _ = sleep(5) is legal: {:?}",
        out.diags
    );
    assert!(out.program.is_some(), "the control emits");

    let src = r#"
import { launch_future } from "builtin";
import { create_logger, logger_log } from "ink";

async function work(log: opaque) -> nil {
    logger_log(log, 2, "work ran");
}

offer function main() -> nil {
    let log = create_logger("t");
    let _ = work(log);
    let f = work(log);
    launch_future(f);
}
"#;
    let (_vm, lines) = run_main(src, 100);
    assert_eq!(
        count(&lines, "work ran"),
        1,
        "the discarded future never runs; the launched one does: {lines:?}"
    );
}
