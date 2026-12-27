// the async/await landing: the parked-stack law. An async body is an
// ordinary function, `await` is one op, the driving loop runs tasks
// (one parked call stack each) — the launch is spelled by `builtin`
// alone. Trigger→completion is observed through the ink logger's
// recording native — the fmt batch's semantic-test pattern;
// diagnostics are pinned per message.

use std::cell::RefCell;
use std::rc::Rc;

use rut_driver::Pkg;
use rut_vm::interp::{HostRegistry, Limits, Vm};

/// The ink pkg as its crate carries it — the zip's members (the mount
/// the compile's declared rows read; the bodies install separately
/// through `rut_ink::pkg(..)`).
fn ink_pkgs() -> Vec<Pkg> {
    rut_driver::Bundle::parse(rut_ink::ZIP)
        .expect("a package crate's zip is the packer's own bytes")
        .pkgs()
        .to_vec()
}

/// The pkgs as one program — the demand-side reads and the compile all
/// compose over the same program value.
fn program_of(pkgs: &[Pkg]) -> rut_driver::Bundle {
    pkgs.iter()
        .cloned()
        .fold(rut_driver::Bundle::builder().root("app"), |b, p| b.pkg(p))
        .build()
}

fn setup(src: &str) -> (Vm, Rc<RefCell<Vec<String>>>) {
    let mut pkgs: Vec<Pkg> = ink_pkgs();
    // the root DECLARES its uses structurally (the ink rows)
    pkgs.push(
        rut_driver::Pkg::builder("app", src)
            .manifest(rut_driver::Manifest::lib("app", &["ink"]))
            .build(),
    );
    let expected = program_of(&pkgs).expected_host_fns();
    let compiled = rut_driver::Session::builder()
        .bundle(program_of(&pkgs))
        .build()
        .compile()
        .unwrap();
    assert!(
        compiled.graph.diags.is_empty(),
        "diags: {:?}",
        compiled.graph.diags
    );
    let prog = compiled.graph.program.expect("linked program");
    let flat = prog;
    let sink = Rc::new(RefCell::new(Vec::<String>::new()));
    let sink2 = sink.clone();
    let plan = program_of(&pkgs).host_plan();
    let ctx = plan.context();
    let mut hosts = HostRegistry::new();
    plan.install_engine(&mut hosts);
    for h in rut_ink::pkg(move |m| sink2.borrow_mut().push(m.to_string())).hosts {
        plan.install_pkg(&mut hosts, &ctx, h);
    }
    hosts.verify_against(&expected);
    let limits = Limits {
        fuel: Some(4_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let vm = Vm::builder()
        .program(Rc::new(flat))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm");
    (vm, sink)
}

/// The linked program over the same pkgs `setup` walks — the ABI pins
/// read the compiled tables directly, the VM never boots.
fn linked(src: &str) -> rut_ir::program::Program {
    let mut pkgs: Vec<Pkg> = ink_pkgs();
    // the root DECLARES its uses structurally (the ink rows)
    pkgs.push(
        rut_driver::Pkg::builder("app", src)
            .manifest(rut_driver::Manifest::lib("app", &["ink"]))
            .build(),
    );
    let compiled = rut_driver::Session::builder()
        .bundle(program_of(&pkgs))
        .build()
        .compile()
        .unwrap();
    assert!(
        compiled.graph.diags.is_empty(),
        "diags: {:?}",
        compiled.graph.diags
    );
    compiled.graph.program.expect("linked program")
}

/// The host loop: drain the ready queue, wake
/// timers by advancing the virtual clock. Capped, so a stalled loop
/// fails instead of hanging.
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

/// [`Self::run_loop`]'s trap-propagating twin: the first trap's
/// message, captured (the loop caps out with the pending count).
fn run_loop_err(vm: &mut Vm, cap: usize) -> Option<String> {
    for _ in 0..cap {
        if let Err(t) = vm.run_ready() {
            return Some(t.msg);
        }
        match vm.next_deadline() {
            Some(d) => vm.set_now(d),
            None => {
                if vm.pending_tasks() == 0 {
                    return None;
                }
            }
        }
    }
    panic!(
        "the driving loop stalled: {} task(s) pending",
        vm.pending_tasks()
    );
}

// ---- the driving loop runs ----

#[test]
fn launch_runs_to_completion() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future } from "builtin";

async function work(log: opaque, n: u32) -> nil {
    logger_log(log, 2, "begin");
    logger_log(log, 2, f"n={n}");
    logger_log(log, 2, "end");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(work(log, 7));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 100);
    assert_eq!(*sink.borrow(), vec!["begin", "n=7", "end"]);
}

// ---- park/resume through the sleep pender ----

#[test]
fn park_and_resume_through_sleep() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, sleep } from "builtin";

async function tick(log: opaque) -> nil {
    for (let i = 0; i < 3; i += 1) {
        logger_log(log, 2, f"tick{i}");
        await sleep(10);
    }
    logger_log(log, 2, "done");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(tick(log));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 100);
    assert_eq!(*sink.borrow(), vec!["tick0", "tick1", "tick2", "done"]);
    // the clock advanced: three 10ms sleeps
    assert_eq!(vm.now_ms(), 30);
}

// ---- nested awaits ----

#[test]
fn nested_awaits() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, sleep } from "builtin";

async function inner(log: opaque, tag: str) -> nil {
    logger_log(log, 2, f"{tag}:enter");
    await sleep(5);
    logger_log(log, 2, f"{tag}:exit");
}

async function outer(log: opaque) -> nil {
    await inner(log, "a");
    await inner(log, "b");
    logger_log(log, 2, "outer:done");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(outer(log));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 200);
    assert_eq!(
        *sink.borrow(),
        vec!["a:enter", "a:exit", "b:enter", "b:exit", "outer:done"]
    );
}

// ---- cancellation: an unwind of a parked stack ----
//
// The full arc, orchestrated in-rut (the receipt lives in rut): the
// victim parks on a 60ms sleep; the killer waits 10ms, aborts the
// victim's receipt, and re-aborts. The parked stack unwinds at its
// park (its future settles Cancelled); the second abort answers
// false (the future already settled).

#[test]
fn abort_after_park_runs_the_drop_path_then_reports_false() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, sleep, LaunchedFutureHandle } from "builtin";

async function victim(log: opaque) -> nil {
    let buf: ?str = "held";
    logger_log(log, 2, "victim:park");
    await sleep(60);
    logger_log(log, 2, "victim:unreachable");
}

async function killer(log: opaque, h: LaunchedFutureHandle<nil>) -> nil {
    await sleep(10);
    let ok = h.abort();
    if (ok) { logger_log(log, 2, "killer:aborted"); }
    // let the loop drive the flagged victim: its drop path retires it
    await sleep(5);
    let ok2 = h.abort();
    if (ok2) { logger_log(log, 2, "killer:twice"); } else { logger_log(log, 2, "killer:second-false"); }
}

offer function main() -> nil {
    let log = create_logger("t");
    let v = launch_future(victim(log));
    launch_future(killer(log, v));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 200);
    assert_eq!(
        *sink.borrow(),
        vec!["victim:park", "killer:aborted", "killer:second-false",]
    );
    // the second abort answering false IS the cancellation
    // observation: the victim's future settled `Cancelled` at its
    // park before the killer's next wake. The abandoned sleep's armed
    // timer still owns its map entry — the wake settles an orphan —
    // and the loop's final advance lands on that last deadline
    // (the killer's tail sleep armed after the clock had jumped to 60)
    assert_eq!(vm.now_ms(), 65);
}

// ---- disposal at the cancel ----

/// A `[disposal]`-marked local that logs through the ink logger when
/// the engine releases it — the disposal analog of the old on_drop
/// observation closures.
const DROPLOG: &str = r#"
struct DropLog { log: opaque; 
    function new(log: opaque) -> Self { return Self { log: log }; }

    [disposal] function dispose_log(self, cx: DisposalContext) {
        logger_log(self.log, 2, "dropped:buf");
    }
}

struct DropTag { log: opaque; tag: str; 
    function new(log: opaque, tag: str) -> Self { return Self { log: log, tag: tag }; }

    [disposal] function dispose_tag(self, cx: DisposalContext) {
        logger_log(self.log, 2, self.tag);
    }
}
"#;

#[test]
fn abort_after_park_disposes_locals_at_the_checkpoint() {
    let src = format!(
        r#"{DROPLOG}
import {{ DisposalContext, launch_future, sleep, LaunchedFutureHandle }} from "builtin";
import {{ create_logger, logger_log }} from "ink";

async function victim(log: opaque) -> nil {{
    let buf = DropLog::new(log);
    logger_log(log, 2, "victim:park");
    await sleep(60);
    logger_log(log, 2, "victim:unreachable");
}}

async function killer(log: opaque, h: LaunchedFutureHandle<nil>) -> nil {{
    await sleep(10);
    let ok = h.abort();
    if (ok) {{ logger_log(log, 2, "killer:aborted"); }}
    // let the loop unwind the flagged victim: the parked stack's
    // drain releases the local and runs its dispose
    await sleep(5);
    let ok2 = h.abort();
    if (ok2) {{ logger_log(log, 2, "killer:twice"); }} else {{ logger_log(log, 2, "killer:second-false"); }}
}}

offer function main() -> nil {{
    let log = create_logger("t");
    let v = launch_future(victim(log));
    launch_future(killer(log, v));
}}
"#
    );
    let (mut vm, sink) = setup(&src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 200);
    assert_eq!(
        *sink.borrow(),
        vec![
            "victim:park",
            "killer:aborted",
            "dropped:buf", // the dispose drives before the killer's next wake
            "killer:second-false",
        ]
    );
}

#[test]
fn dispose_locals_fire_in_reverse_order_at_the_checkpoint() {
    let src = format!(
        r#"{DROPLOG}
import {{ DisposalContext, launch_future, sleep, LaunchedFutureHandle }} from "builtin";
import {{ create_logger, logger_log }} from "ink";

async function victim(log: opaque) -> nil {{
    let a = DropTag::new(log, "drop:a");
    let b = DropTag::new(log, "drop:b");
    await sleep(60);
    logger_log(log, 2, "unreachable");
}}

async function killer(log: opaque, h: LaunchedFutureHandle<nil>) -> nil {{
    await sleep(30);
    let ok = h.abort();
    if (ok) {{ logger_log(log, 2, "killer:aborted"); }} else {{ logger_log(log, 2, "killer:late"); }}
}}

offer function main() -> nil {{
    let log = create_logger("t");
    let v = launch_future(victim(log));
    launch_future(killer(log, v));
}}
"#
    );
    let (mut vm, sink) = setup(&src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 200);
    // `a` is declared before `b`, so at the cancel unwind `b`
    // releases first (reverse binding order) and the LIFO drain runs its
    // dispose first — after the victim crossed its park
    let lines = sink.borrow().clone();
    let pa = lines
        .iter()
        .position(|l| l == "drop:a")
        .expect("drop:a ran");
    let pb = lines
        .iter()
        .position(|l| l == "drop:b")
        .expect("drop:b ran");
    assert!(
        pb < pa,
        "reverse declaration order: b before a, got {lines:?}"
    );
    assert!(!lines.iter().any(|l| l == "unreachable"));
    assert!(lines.iter().any(|l| l == "killer:aborted"));
}

// ---- a fresh (never driven) task aborts before its body runs ----

#[test]
fn abort_before_first_drive_never_runs_the_body() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, LaunchedFutureHandle } from "builtin";

async function job(log: opaque) -> nil {
    logger_log(log, 2, "body-ran");
}

offer function main() -> nil {
    let log = create_logger("t");
    let h: LaunchedFutureHandle<nil> = launch_future(job(log));
    let ok = h.abort();
    if (ok) { logger_log(log, 2, "aborted"); }
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    // the abort is in-rut: the handle flagged the fresh task before any
    // drive — main logged the receipt, the queue still holds the victim
    vm.run_ready().expect("drive the flagged task");
    assert_eq!(
        *sink.borrow(),
        vec!["aborted"],
        "the handle's abort answered true; the flagged body never ran"
    );
    assert!(
        !sink.borrow().iter().any(|l| l == "body-ran"),
        "the body never ran"
    );
}

// ---- a bound timer future drives, parks, and aborts ----

// `sleep`'s mint is the engine's own cell (`Future<nil>`): a binding
// holds it, `await` parks on it, the abort cancels it — and the
// cancelled timer's deadline leaves the clock lane (the wake never
// fires a cancelled future).

#[test]
fn a_bound_sleep_future_drives_and_aborts() {
    let src = r#"
import { Future, launch_future, sleep, LaunchedFutureHandle } from "builtin";
import { create_logger, logger_log } from "ink";

async function parker(log: opaque) -> nil {
    // the annotated binding: the mint's `Future<nil>` cell, held
    let s: Future<nil> = sleep(40);
    logger_log(log, 2, "parked");
    await s;
    logger_log(log, 2, "unreachable");
}

async function killer(log: opaque, h: LaunchedFutureHandle<nil>) -> nil {
    await sleep(10);
    let ok = h.abort();
    if (ok) { logger_log(log, 2, "aborted-the-parked"); }
}

offer function main() -> nil {
    let log = create_logger("t");
    let h = launch_future(parker(log));
    launch_future(killer(log, h));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 200);
    assert_eq!(
        *sink.borrow(),
        vec!["parked", "aborted-the-parked"],
        "the bound sleep future parked; the abort fired before the 40ms wake"
    );
    // the abandoned sleep's armed timer still owns its map entry — the
    // wake settles an orphan future (no listeners, a no-op) — and the
    // loop's final advance lands on that last deadline
    assert_eq!(vm.now_ms(), 40);
}

// ---- fuel accounting per drive step ----

#[test]
fn fuel_is_charged_per_drive_step() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future } from "builtin";

async function work(log: opaque) -> nil {
    logger_log(log, 2, "ran");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(work(log));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    let before = vm.fuel_used();
    vm.run_ready().expect("the drive");
    let after = vm.fuel_used();
    assert!(
        after > before,
        "a drive step charges fuel: {before} -> {after}"
    );
    assert_eq!(*sink.borrow(), vec!["ran"]);
}

#[test]
fn async_local_captured_by_closure_shares_its_slot() {
    // the capture law in an async frame: a local that a lambda both
    // captures and reassigns promotes to a shared-slot cell — the
    // rebind inside the closure is visible in the async body after the
    // call (and across the park, since the cell rides the frame)
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, sleep } from "builtin";

struct Box2 { public v: i32 }

async function work(log: opaque, seed: i32) -> nil {
    let r = Box2 { v: seed };
    let touch = function() -> bool { r = Box2 { v: 5 }; return true; };
    await sleep(2);
    touch();
    logger_log(log, 2, f"r={r.v}");
}

offer function main() -> nil {
    let log = create_logger("cap");
    launch_future(work(log, 1));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 100);
    assert_eq!(*sink.borrow(), vec!["r=5"]);
}

// ---- the crossed-export lane: `export async function` ----

#[test]
fn a_crossed_async_fn_runs_from_its_consumer() {
    // a `pub async fn` crossing packages is an ordinary export row
    // whose ret IS `Future<T>`: the importing call is an ordinary
    // cross-package `Op::Call`, the exported body mints the future,
    // and only the body-driven task can produce the observed answer —
    // the log line names the awaited value, and the white-box asserts
    // the row crossed with NO start wrapper (the parked-stack law: the
    // row IS the body)
    const KIT: &str = r#"
import { sleep } from "builtin";

export async function fetch(x: i32) -> i32 {
    await sleep(3);
    return x + 1;
}
"#;
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future } from "builtin";
import { fetch } from "kit";

async function go(log: opaque) -> nil {
    let v = await fetch(41);
    logger_log(log, 2, f"fetched {v}");
}

offer function main() -> nil {
    let log = create_logger("kit");
    launch_future(go(log));
}
"#;
    // setup's shape plus the kit pkg: the kit (its own manifest
    // declares no package deps — the async surface is builtin's),
    // ink's rows, app
    let mut pkgs: Vec<Pkg> = ink_pkgs();
    pkgs.push(
        rut_driver::Pkg::builder("kit", KIT)
            .manifest(rut_driver::Manifest::lib("kit", &[]))
            .build(),
    );
    pkgs.push(
        rut_driver::Pkg::builder("app", src)
            .manifest(rut_driver::Manifest::lib("app", &["ink", "kit"]))
            .build(),
    );
    let expected = program_of(&pkgs).expected_host_fns();
    let compiled = rut_driver::Session::builder()
        .bundle(program_of(&pkgs))
        .build()
        .compile()
        .unwrap();
    assert!(
        compiled.graph.diags.is_empty(),
        "diags: {:?}",
        compiled.graph.diags
    );
    let prog = compiled.graph.program.expect("linked program");
    let flat = prog;
    // white-box: the export row is the body's own — `fetch` carries
    // its declared signature, and NO start wrapper rode the kit's fn
    // table (the parked-stack law: there is no crossing machinery)
    assert!(
        !flat.funcs.iter().any(|f| f.name().starts_with("#start@")),
        "no start wrapper crossed the link"
    );
    let fetch = flat
        .funcs
        .iter()
        .find(|f| f.name() == "fetch")
        .expect("the kit's own body");
    assert_eq!(
        fetch.params(),
        vec![rut_ir::types::TY_I32],
        "the row is the body's own"
    );
    match flat.types.kind(fetch.ret()) {
        rut_ir::types::TyKind::Future { elem } => {
            assert_eq!(*elem, rut_ir::types::TY_I32, "the ret is Future<i32>");
        }
        other => panic!("the async decl answers Future<i32>, got {other:?}"),
    }
    assert!(
        fetch
            .code()
            .iter()
            .any(|op| matches!(op, rut_ir::ops::Op::MakeFuture { .. })),
        "the exported body mints the future"
    );
    let child = flat
        .funcs
        .iter()
        .find(|f| f.name().starts_with("async@"))
        .expect("the desugared async body row");
    assert_eq!(child.params(), vec![rut_ir::types::TY_I32], "the capture");
    assert_eq!(child.ret(), rut_ir::types::TY_I32);
    assert!(
        child
            .code()
            .iter()
            .any(|op| matches!(op, rut_ir::ops::Op::Await { .. })),
        "the body is an ordinary function with one await op"
    );
    let sink = Rc::new(RefCell::new(Vec::<String>::new()));
    let sink2 = sink.clone();
    let plan = program_of(&pkgs).host_plan();
    let ctx = plan.context();
    let mut hosts = HostRegistry::new();
    plan.install_engine(&mut hosts);
    for h in rut_ink::pkg(move |m| sink2.borrow_mut().push(m.to_string())).hosts {
        plan.install_pkg(&mut hosts, &ctx, h);
    }
    hosts.verify_against(&expected);
    let limits = Limits {
        fuel: Some(4_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut vm = Vm::builder()
        .program(Rc::new(flat))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm");
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 100);
    // the observable only the body-driven task produces: the crossed
    // future parked on the kit's own `await sleep(3)` and answered 42
    assert_eq!(*sink.borrow(), vec!["fetched 42"]);
    assert_eq!(vm.now_ms(), 3, "the kit's own await advanced the clock");
}

// ---- the parked stack survives a park: registers live on the stack ----

#[test]
fn staging_temp_survives_the_park() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, sleep } from "builtin";

async function one() -> i32 {
    await sleep(10);
    return 1;
}

async function walk(log: opaque) -> nil {
    let a = 10;
    let b = 20;
    let p = a * b;
    await sleep(10);
    logger_log(log, 2, f"p={p}");
    let q = a * b + await one();
    logger_log(log, 2, f"q={q}");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(walk(log));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 200);
    assert_eq!(*sink.borrow(), vec!["p=200", "q=201"]);
}

#[test]
fn staged_arguments_survive_the_park() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, sleep } from "builtin";

async function one() -> i32 {
    await sleep(10);
    return 1;
}

function pair(log: opaque, x: i32, y: i32) -> nil {
    logger_log(log, 2, f"x={x} y={y}");
}

async function walk(log: opaque) -> nil {
    let a = 10;
    let b = 20;
    pair(log, a * b, await one());
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(walk(log));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 200);
    assert_eq!(*sink.borrow(), vec!["x=200 y=1"]);
}

#[test]
fn for_of_runs_every_iteration_across_the_park() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, sleep } from "builtin";

async function walk(log: opaque) -> nil {
    for (let x of [10, 20, 30]) {
        logger_log(log, 2, f"before x={x}");
        await sleep(10);
        logger_log(log, 2, f"after  x={x}");
    }
    logger_log(log, 2, "done");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(walk(log));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 200);
    assert_eq!(
        *sink.borrow(),
        vec![
            "before x=10",
            "after  x=10",
            "before x=20",
            "after  x=20",
            "before x=30",
            "after  x=30",
            "done",
        ]
    );
    assert_eq!(vm.now_ms(), 30);
}

#[test]
fn for_of_variable_keeps_its_value_after_the_park() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, sleep } from "builtin";

async function walk(log: opaque) -> nil {
    let sum = 0;
    for (let x of [10, 20, 30]) {
        await sleep(10);
        sum += x;
    }
    logger_log(log, 2, f"sum={sum}");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(walk(log));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 200);
    assert_eq!(*sink.borrow(), vec!["sum=60"]);
}

#[test]
fn nested_awaits_stage_the_outer_registers() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, sleep } from "builtin";

async function one() -> i32 {
    await sleep(10);
    return 1;
}

async function add(x: i32, y: i32) -> i32 {
    await sleep(10);
    return x + y;
}

async function walk(log: opaque) -> nil {
    let a = 10;
    let b = 20;
    let r = a * b + await add(await one(), await one());
    logger_log(log, 2, f"r={r}");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(walk(log));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 200);
    assert_eq!(*sink.borrow(), vec!["r=202"]);
}

#[test]
fn a_cancelled_task_releases_its_temporaries() {
    let src = format!(
        r#"{DROPLOG}
import {{ DisposalContext, launch_future, sleep, LaunchedFutureHandle }} from "builtin";
import {{ create_logger, logger_log }} from "ink";

function take(log: opaque, d: DropTag, v: nil) -> nil {{
    logger_log(log, 2, "take");
}}

async function victim(log: opaque) -> nil {{
    logger_log(log, 2, "victim:park");
    take(log, DropTag::new(log, "dropped:tmp"), await sleep(60));
    logger_log(log, 2, "victim:unreachable");
}}

async function killer(log: opaque, h: LaunchedFutureHandle<nil>) -> nil {{
    await sleep(10);
    let ok = h.abort();
    if (ok) {{ logger_log(log, 2, "killer:aborted"); }}
    await sleep(5);
    let ok2 = h.abort();
    if (ok2) {{ logger_log(log, 2, "killer:twice"); }} else {{ logger_log(log, 2, "killer:second-false"); }}
}}

offer function main() -> nil {{
    let log = create_logger("t");
    let v = launch_future(victim(log));
    launch_future(killer(log, v));
}}
"#
    );
    let (mut vm, sink) = setup(&src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 200);
    assert_eq!(
        *sink.borrow(),
        vec![
            "victim:park",
            "killer:aborted",
            "dropped:tmp",
            "killer:second-false",
        ]
    );
    // the abandoned sleep's armed timer still owns its map entry — the
    // wake settles an orphan — and the loop's final advance lands on
    // the last deadline (the killer's tail sleep armed after the clock
    // had jumped to 60)
    assert_eq!(vm.now_ms(), 65);
}

// ---- the parked-stack law's new surface ----

/// The ABI pin: an async declaration is a function returning an async
/// block — `job` has params [opaque], ret `Future<nil>`, and its code
/// mints the child `async@` row then returns; the `async@` row has
/// params [opaque] (the capture), ret nil, ONE `Op::Await`, no field
/// ops; `main` has ZERO `MakeFuture` and ONE `Call { func: job_fid }`.
#[test]
fn an_async_decl_is_a_function_returning_an_async_block() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, sleep } from "builtin";

async function job(log: opaque) -> nil {
    logger_log(log, 2, "job");
    await sleep(5);
    logger_log(log, 2, "done");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(job(log));
}
"#;
    let p = linked(src);
    // no synthesized engine row: every type row is one of
    // the surviving kinds (the walker's answer — the retired kind no
    // longer exists, so the match here is the compile's own)
    for t in &p.types.rows {
        assert!(
            // the engine-machinery names carried `@` (the engine's
            // identity vocabulary); the survivors — user rows, the
            // placeholders (`#T`), the anonymous families — spell none
            !t.name.text.contains("@"),
            "no synthesized engine row survives: {}",
            t.name.text
        );
    }
    // job's FuncCode: params [opaque], ret Future<nil>, code
    // [MakeFuture { func: async@.. }, Ret]
    let job = p
        .funcs
        .iter()
        .find(|f| f.name() == "job")
        .expect("the async decl");
    assert_eq!(job.params(), vec![rut_ir::types::TY_OPAQUE]);
    match p.types.kind(job.ret()) {
        rut_ir::types::TyKind::Future { elem } => {
            assert_eq!(*elem, rut_ir::types::TY_NIL, "the ret is Future<nil>");
        }
        other => panic!("the async decl answers Future<nil>, got {other:?}"),
    }
    let child_fid = p
        .funcs
        .iter()
        .position(|f| f.name().starts_with("async@"))
        .expect("the desugared async body row") as u32;
    assert_eq!(
        job.code()
            .iter()
            .filter(
                |op| matches!(op, rut_ir::ops::Op::MakeFuture { func, .. } if *func == child_fid)
            )
            .count(),
        1,
        "job mints the async block's future once: {:?}",
        job.code()
    );
    assert!(
        !job.code().iter().any(|op| matches!(
            op,
            rut_ir::ops::Op::Await { .. }
                | rut_ir::ops::Op::Call { .. }
                | rut_ir::ops::Op::CallI { .. }
        )),
        "job's body mints and returns — the await lives in async@"
    );
    assert!(matches!(
        job.code().last(),
        Some(rut_ir::ops::Op::Ret { .. })
    ));
    // the `async@` row: params [opaque] (the capture), ret nil, ONE
    // Await, no GetF/SetF (a park copies no register anywhere)
    let child = &p.funcs[child_fid as usize];
    assert_eq!(child.params(), vec![rut_ir::types::TY_OPAQUE]);
    assert_eq!(child.ret(), rut_ir::types::TY_NIL);
    assert_eq!(
        child
            .code()
            .iter()
            .filter(|op| matches!(op, rut_ir::ops::Op::Await { .. }))
            .count(),
        1,
        "the body carries one await op"
    );
    assert!(
        !child.code().iter().any(|op| matches!(
            op,
            rut_ir::ops::Op::GetF { .. } | rut_ir::ops::Op::SetF { .. }
        )),
        "no field ops — a park copies no register anywhere"
    );
    // main's call shape: ZERO MakeFuture and ONE Call naming job's fid
    let job_fid = p
        .funcs
        .iter()
        .position(|f| f.name() == "job")
        .expect("job's fid") as u32;
    let main = p.funcs.iter().find(|f| f.name() == "main").expect("main");
    assert!(
        !main
            .code()
            .iter()
            .any(|op| matches!(op, rut_ir::ops::Op::MakeFuture { .. })),
        "the call site mints nothing"
    );
    let calls: Vec<_> = main
        .code()
        .iter()
        .filter_map(|op| match op {
            rut_ir::ops::Op::Call { func, .. } if *func == job_fid => Some(*func),
            _ => None,
        })
        .collect();
    assert_eq!(calls, vec![job_fid], "main calls job once");
    // no engine-minted yield thunks anywhere (the ink rows' own host
    // fns are the embedder's declared surface, not the async family).
    // The absence is pinned BY NAME — `__yield`/`__start` — not by
    // `host: None` on every FuncCode: the async program legitimately
    // carries host rows (the ink logger's), only none of the async
    // family.
    assert!(
        p.funcs
            .iter()
            .all(|f| !f.name().contains("__yield") && !f.name().contains("__start")),
        "no engine-minted thunk survives"
    );
}

#[test]
fn an_async_fn_value_runs() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future } from "builtin";

async function job(log: opaque, x: i32) -> nil {
    logger_log(log, 2, f"v={x}");
}

offer function main() -> nil {
    let log = create_logger("t");
    let f = job;
    launch_future(f(log, 3));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 100);
    assert_eq!(*sink.borrow(), vec!["v=3"]);
}

#[test]
fn an_async_method_value_runs() {
    let src = r#"
import { Future, launch_future, sleep } from "builtin";

struct Cnt { n: u32;
    public function new(n: u32) -> Self { return Self { n: n }; }
    public async function tick(self) -> u32 {
        await sleep(1);
        return self.n;
    }
}

offer function main() -> nil {
    let c = Cnt::new(7);
    let k: function(Cnt) -> Future<u32> = Cnt::tick;
    launch_future(k(c));
}
"#;
    let (mut vm, _sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 100);
    assert_eq!(vm.now_ms(), 1, "the method value's future ran its sleep");
}

#[test]
fn an_imported_async_fn_has_a_value() {
    const KIT: &str = r#"
import { sleep } from "builtin";

export async function fetch(x: i32) -> i32 {
    await sleep(1);
    return x + 1;
}
"#;
    let src = r#"
import { create_logger, logger_log } from "ink";
import { Future, launch_future } from "builtin";
import { fetch } from "kit";

async function go(log: opaque) -> nil {
    let f: function(i32) -> Future<i32> = fetch;
    let v = await f(41);
    logger_log(log, 2, f"fetched {v}");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(go(log));
}
"#;
    let mut pkgs: Vec<Pkg> = ink_pkgs();
    pkgs.push(
        rut_driver::Pkg::builder("kit", KIT)
            .manifest(rut_driver::Manifest::lib("kit", &[]))
            .build(),
    );
    pkgs.push(
        rut_driver::Pkg::builder("app", src)
            .manifest(rut_driver::Manifest::lib("app", &["ink", "kit"]))
            .build(),
    );
    let expected = program_of(&pkgs).expected_host_fns();
    let compiled = rut_driver::Session::builder()
        .bundle(program_of(&pkgs))
        .build()
        .compile()
        .unwrap();
    assert!(
        compiled.graph.diags.is_empty(),
        "diags: {:?}",
        compiled.graph.diags
    );
    let prog = compiled.graph.program.expect("linked program");
    let sink = Rc::new(RefCell::new(Vec::<String>::new()));
    let sink2 = sink.clone();
    let plan = program_of(&pkgs).host_plan();
    let ctx = plan.context();
    let mut hosts = HostRegistry::new();
    plan.install_engine(&mut hosts);
    for h in rut_ink::pkg(move |m| sink2.borrow_mut().push(m.to_string())).hosts {
        plan.install_pkg(&mut hosts, &ctx, h);
    }
    hosts.verify_against(&expected);
    let limits = Limits {
        fuel: Some(4_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut vm = Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm");
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 100);
    assert_eq!(*sink.borrow(), vec!["fetched 42"]);
}

/// The final launcher law: the seven raw launcher rows are
/// `builtin`'s package-private implementation rows — `builtin` does
/// not export a `launcher` namespace, so importing it is the plain
/// missing-export miss.
#[test]
fn raw_launcher_rows_are_not_exported_by_builtin() {
    let src = r#"
import { launcher } from "builtin";
offer function main() -> nil { }
"#;
    let compiled = rut_driver::Session::builder()
        .bundle(
            rut_driver::BundleBuilder::module("app", src)
                .manifest(rut_driver::Manifest::lib("app", &[]))
                .build(),
        )
        .build()
        .compile()
        .unwrap();
    let msgs: Vec<String> = compiled.graph.diags.iter().map(|d| d.msg.clone()).collect();
    assert_eq!(
        msgs,
        vec!["`launcher` is not exported by `builtin`"],
        "the one diagnostic is the prelude's missing-export miss: {msgs:?}"
    );
}

/// Join: the launch drives it, the await waits for it.
#[test]
fn awaiting_a_launched_future_joins_it() {
    let src = r#"
import { Future, launch_future, sleep } from "builtin";
import { create_logger, logger_log } from "ink";

async function echoed(f: Future<str>, log: opaque) -> str {
    let h = launch_future(f);
    let v = await f;
    logger_log(log, 2, f"joined {v}");
    return v;
}

async function produce(log: opaque) -> str {
    await sleep(10);
    return "echo";
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(echoed(produce(log), log));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 200);
    assert_eq!(*sink.borrow(), vec!["joined echo"]);
}

/// Direct regression: a foreign generic whose parameter is spelled
/// `Future<T>` (`launch_future`) must bind its carried placeholder row
/// through the wrapper shape and infer the future's element for both
/// non-nil and nil answers.
#[test]
fn launch_future_infers_the_future_element_through_its_carried_wrapper() {
    let src = r#"
import { Future, launch_future, LaunchedFutureHandle, sleep } from "builtin";

async function produce() -> str {
    return "ok";
}

offer function main() -> nil {
    let a: LaunchedFutureHandle<str> = launch_future(produce());
    let b: LaunchedFutureHandle<nil> = launch_future(sleep(1));
    let _ = a;
    let _ = b;
}
"#;
    let pkg = Pkg::builder("app", src)
        .manifest(rut_driver::Manifest::lib("app", &[]))
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(rut_driver::Bundle::builder().pkg(pkg).root("app").build())
        .build()
        .compile()
        .expect("the wrapper inference compiles");
    assert!(
        compiled.graph.diags.is_empty(),
        "Future<T> wrapper inference writes no diagnostics: {:?}",
        compiled.graph.diags
    );
    let program = compiled.graph.program.expect("linked program");
    let names: Vec<&str> = program
        .types
        .rows
        .iter()
        .map(|r| r.name.text.as_ref())
        .collect();
    assert!(
        names.contains(&"LaunchedFutureHandle<str>"),
        "the inferred str handle row exists: {names:?}"
    );
    assert!(
        names.contains(&"LaunchedFutureHandle<nil>"),
        "the inferred nil handle row exists: {names:?}"
    );
}

/// One driver: a second launch traps.
#[test]
fn launching_a_driven_future_traps() {
    let src = r#"
import { Future, launch_future, sleep, LaunchedFutureHandle } from "builtin";
import { create_logger, logger_log } from "ink";

async function tick() -> nil {
    await sleep(10);
}

async function driver(log: opaque, f: Future<nil>) -> nil {
    let a = await f;
    launch_future(f);
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(driver(log, tick()));
}
"#;
    let (mut vm, _sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    let err = run_loop_err(&mut vm, 200).expect("the loop trapped");
    assert!(
        err.contains("the future is already driven or settled"),
        "the trap names the law: {err}"
    );
}

/// `sleep(0)` is `sleep(1)` — a real yield.
#[test]
fn sleep_zero_parks_one_tick() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, sleep } from "builtin";

async function tick(log: opaque) -> nil {
    await sleep(0);
    logger_log(log, 2, "resumed");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(tick(log));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 100);
    assert_eq!(*sink.borrow(), vec!["resumed"]);
    assert_eq!(vm.now_ms(), 1, "sleep(0) armed at now + 1");
}

/// Async methods: called directly, through an interface, and across a
/// package.
#[test]
fn an_async_method_runs_directly_through_an_interface_and_across_a_package() {
    const KIT: &str = r#"
import { sleep } from "builtin";

export struct Clock { n: u32;
    public function new(n: u32) -> Self { return Self { n: n }; }

    public async function tick(self) -> u32 {
        await sleep(10);
        return self.n;
    }
}
"#;
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, sleep } from "builtin";
import { Clock } from "kit";

interface Ticker {
    async function tick(self) -> u32;
}

struct KitClock implement Ticker { inner: Clock;
    function new(inner: Clock) -> Self { return Self { inner: inner }; }

    public async function tick(self) -> u32 {
        return await self.inner.tick();
    }
}

async function go(log: opaque) -> nil {
    let c = Clock::new(7);
    let a = await c.tick();
    let t: Ticker = KitClock::new(Clock::new(8));
    let b = await t.tick();
    let k = await Clock::new(9).tick();
    logger_log(log, 2, f"direct={a} iface={b} kit={k}");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(go(log));
}
"#;
    let mut pkgs: Vec<Pkg> = ink_pkgs();
    pkgs.push(
        rut_driver::Pkg::builder("kit", KIT)
            .manifest(rut_driver::Manifest::lib("kit", &[]))
            .build(),
    );
    pkgs.push(
        rut_driver::Pkg::builder("app", src)
            .manifest(rut_driver::Manifest::lib("app", &["ink", "kit"]))
            .build(),
    );
    let expected = program_of(&pkgs).expected_host_fns();
    let compiled = rut_driver::Session::builder()
        .bundle(program_of(&pkgs))
        .build()
        .compile()
        .unwrap();
    assert!(
        compiled.graph.diags.is_empty(),
        "diags: {:?}",
        compiled.graph.diags
    );
    let prog = compiled.graph.program.expect("linked program");
    let sink = Rc::new(RefCell::new(Vec::<String>::new()));
    let sink2 = sink.clone();
    let plan = program_of(&pkgs).host_plan();
    let ctx = plan.context();
    let mut hosts = HostRegistry::new();
    plan.install_engine(&mut hosts);
    for h in rut_ink::pkg(move |m| sink2.borrow_mut().push(m.to_string())).hosts {
        plan.install_pkg(&mut hosts, &ctx, h);
    }
    hosts.verify_against(&expected);
    let limits = Limits {
        fuel: Some(4_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut vm = Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm");
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 200);
    assert_eq!(*sink.borrow(), vec!["direct=7 iface=8 kit=9"]);
    assert_eq!(vm.now_ms(), 30, "three 10ms sleeps");
}

/// Phase 1 pin: a nested body is its parent's env minus the locals — an
/// `async { }` block inside a method and a lambda inside a method keep
/// the enclosing `Self`, owner struct and generic bounds.
#[test]
fn an_async_block_in_a_method_sees_self_owner_and_bounds() {
    // (a) the async block sees the method's `Self` and its `self`
    let src_a = r#"
import { create_logger, logger_log } from "ink";
import { launch_future } from "builtin";

struct Boxed { public n: i32;
    public async function go(self) -> Self {
        let f = async { let c: Self = self; return c; };
        return await f;
    }
}

async function drive(log: opaque) -> nil {
    let b = Boxed { n: 7 };
    let r = await b.go();
    logger_log(log, 2, f"a={r.n}");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(drive(log));
}
"#;
    let (mut vm, sink) = setup(src_a);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 200);
    assert_eq!(
        *sink.borrow(),
        vec!["a=7"],
        "the async block carries Self and self"
    );

    // (b) the async block sees a method generic's interface bound
    let src_b = r#"
import { create_logger, logger_log } from "ink";
import { launch_future } from "builtin";

interface Shape { function area(self) -> i32; }

struct Sq implement Shape { public s: i32;
    public function area(self) -> i32 { return self.s * self.s; }
}

struct Holder { public k: i32;
    public async function sum<T requires Shape>(self, x: T) -> i32 {
        let f = async { return x.area(); };
        return await f;
    }
}

async function drive(log: opaque) -> nil {
    let h = Holder { k: 1 };
    let s = await h.sum(Sq { s: 6 });
    logger_log(log, 2, f"b={s}");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(drive(log));
}
"#;
    let (mut vm, sink) = setup(src_b);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 200);
    assert_eq!(
        *sink.borrow(),
        vec!["b=36"],
        "the async block carries the method bound"
    );

    // (c) the lambda twin in a method sees `Self`
    let src_c = r#"
import { create_logger, logger_log } from "ink";

struct LamBox { public n: i32;
    public function keep(self) -> Self {
        let g = (c: Self) -> Self => { let d: Self = c; return d; };
        return g(self);
    }
}

offer function main() -> nil {
    let log = create_logger("t");
    let b = LamBox { n: 3 };
    let r = b.keep();
    logger_log(log, 2, f"c={r.n}");
}
"#;
    let (mut vm, sink) = setup(src_c);
    vm.call::<_, ()>("main", ()).expect("main");
    assert_eq!(*sink.borrow(), vec!["c=3"], "the lambda carries Self");
}
