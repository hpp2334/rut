// The host future lane: a `host async function` is one host row whose
// signature answers `Future<T>`; the embedder registers one `async`
// handler through `rut_vm::register_async!` and the engine polls its
// Rust future. This fixture drives on the virtual clock: await ordering,
// launch-driven concurrency, the fail path's trap at the await, and the
// victim abort (the task retires; the late host answer is discarded).
// The compiled row's shape is pinned: ONE row answering `Future<str>`.

use std::cell::RefCell;
use std::rc::Rc;

use rut_driver::Pkg;
use rut_vm::interp::{HostRegistry, Limits, Vm};
use rut_vm::{oneshot, Sender, Trap, TrapKind};

/// The ink pkg as its crate carries it — the zip's members (the mount
/// the compile's declared rows read; the bodies install separately
/// through `rut_ink::pkg(..)`).
fn ink_pkgs() -> Vec<Pkg> {
    rut_driver::Bundle::parse(rut_ink::ZIP)
        .expect("a package crate's zip is the packer's own bytes")
        .pkgs()
        .to_vec()
}

// The fixture surface: three async rows whose virtual behavior is
// spelled in the argument — `key:ms` completes at +ms (`probe`),
// fails at +ms with `kaboom:key` (`boom`), or never settles on its
// own (`hang`, the abort lane's victim).
const FIXTURE_DECL: &str = "\
export host async function probe(u: str) -> str;
export host async function boom(u: str) -> str;
export host async function hang(u: str) -> str;
";

#[derive(Default)]
struct Fixture {
    /// probe: (deadline, key, sender)
    dues: RefCell<Vec<(u64, String, Sender<String>)>>,
    /// boom: (deadline, message, sender)
    fail_dues: RefCell<Vec<(u64, String, Sender<String>)>>,
    /// hang: no deadline — settles only when the test says so
    hung: RefCell<Vec<Sender<String>>>,
}

fn split_arg(u: &str) -> (String, u64) {
    match u.rsplit_once(':') {
        Some((k, ms)) => (k.to_string(), ms.parse().unwrap_or(0)),
        None => (u.to_string(), 0),
    }
}

impl Fixture {
    fn probe_start(&self, tx: Sender<String>, u: String) {
        let (key, ms) = split_arg(&u);
        self.dues.borrow_mut().push((ms, key, tx));
    }
    fn boom_start(&self, tx: Sender<String>, msg: String, ms: u64) {
        self.fail_dues.borrow_mut().push((ms, msg, tx));
    }
    fn hang_start(&self, tx: Sender<String>) {
        self.hung.borrow_mut().push(tx);
    }
    fn complete_due(&self, now: u64) -> bool {
        let mut settled = false;
        {
            let mut dues = self.dues.borrow_mut();
            let mut rest = Vec::new();
            for (d, key, tx) in dues.drain(..) {
                if d <= now {
                    let _ = tx.send(format!("done:{key}"));
                    settled = true;
                } else {
                    rest.push((d, key, tx));
                }
            }
            *dues = rest;
        }
        {
            let mut fds = self.fail_dues.borrow_mut();
            let mut rest = Vec::new();
            for (d, msg, tx) in fds.drain(..) {
                if d <= now {
                    drop(tx);
                    settled = true;
                } else {
                    rest.push((d, msg, tx));
                }
            }
            *fds = rest;
        }
        settled
    }
    fn next_due(&self) -> Option<u64> {
        self.dues
            .borrow()
            .iter()
            .map(|(d, _, _)| *d)
            .chain(self.fail_dues.borrow().iter().map(|(d, _, _)| *d))
            .min()
    }
    fn has_pending(&self) -> bool {
        self.next_due().is_some()
    }
    fn settle_hung(&self, v: &str) {
        for tx in self.hung.borrow_mut().drain(..) {
            let _ = tx.send(v.to_string());
        }
    }
}

/// Mount the world, register the fixture rows through `register_async!`
/// (the plain form — this fixture covers the victim abort + the late
/// result's discard; the host row's cancel arm lives in rut-vm's
/// fixture tests), and pass the boot join: `expected_host_fns` must
/// have EXPANDED the async rows into their families, or the verify
/// panics here.
/// The pkgs as one program — the demand-side reads and the compile all
/// compose over the same program value.
fn program_of(pkgs: &[Pkg]) -> rut_driver::Bundle {
    pkgs.iter()
        .cloned()
        .fold(rut_driver::Bundle::builder().root("app"), |b, p| b.pkg(p))
        .build()
}

/// The linked program over the same pkgs `setup` walks — the ABI pins
/// read the compiled tables directly, the VM never boots.
fn linked(src: &str) -> rut_ir::program::Program {
    let fixture = Pkg::builder("fixture", FIXTURE_DECL).build();
    let mut pkgs: Vec<Pkg> = ink_pkgs();
    pkgs.push(fixture);
    pkgs.push(
        rut_driver::Pkg::builder("app", src)
            .manifest(rut_driver::Manifest::lib("app", &["fixture", "ink"]))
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

fn setup(src: &str) -> (Vm, Rc<RefCell<Vec<String>>>, Rc<Fixture>) {
    let fixture = Pkg::builder("fixture", FIXTURE_DECL).build();
    let mut pkgs: Vec<Pkg> = ink_pkgs();
    pkgs.push(fixture);
    // the root DECLARES its uses structurally (the fixture + ink rows)
    pkgs.push(
        rut_driver::Pkg::builder("app", src)
            .manifest(rut_driver::Manifest::lib("app", &["fixture", "ink"]))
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
    let plan = compiled.host_plan().clone();
    let prog = compiled.graph.program.expect("linked program");
    let flat = prog;
    let sink = Rc::new(RefCell::new(Vec::<String>::new()));
    let sink2 = sink.clone();
    let ctx = plan.context();
    let mut hosts = HostRegistry::new();
    plan.install_engine(&mut hosts);
    for h in rut_ink::pkg(move |m| sink2.borrow_mut().push(m.to_string())).hosts {
        let bound = plan.bind_pkg(h);
        hosts.install_host_pkg(&ctx, bound);
    }
    let fx = Rc::new(Fixture::default());
    let fx2 = fx.clone();
    rut_vm::register_async!(hosts, plan.binding_id("fixture", "index.rut", "probe").expect("fixture row"), (String,) -> String,
    move |u: String| {
        let (tx, rx) = oneshot::<String>();
        fx2.probe_start(tx, u);
        async move {
            rx.await.map_err(|_| Trap::new(TrapKind::Invalid, "probe sender dropped"))
        }
    });
    let fx3 = fx.clone();
    rut_vm::register_async!(hosts, plan.binding_id("fixture", "index.rut", "boom").expect("fixture row"), (String,) -> String,
    move |u: String| {
        let (tx, rx) = oneshot::<String>();
        let (key, ms) = split_arg(&u);
        let msg = format!("kaboom:{key}");
        fx3.boom_start(tx, msg.clone(), ms);
        async move {
            match rx.await {
                Ok(v) => Ok(v),
                Err(_) => Err(Trap::new(TrapKind::Invalid, msg)),
            }
        }
    });
    let fx4 = fx.clone();
    rut_vm::register_async!(hosts, plan.binding_id("fixture", "index.rut", "hang").expect("fixture row"), (String,) -> String,
    move |_u: String| {
        let (tx, rx) = oneshot::<String>();
        fx4.hang_start(tx);
        async move {
            rx.await.map_err(|_| Trap::new(TrapKind::Invalid, "hang sender dropped"))
        }
    });
    // the boot join over the EXPANDED expectations — the decl
    // grammar spells one row, the embedder binds five bodies
    hosts.verify_against(&ctx.flatten());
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
    (vm, sink, fx)
}

/// The host loop over the virtual clock: drain
/// the ready queue, settle the fixture's due completions, advance to
/// the next due/deadline. Capped, so a stalled loop fails instead of
/// hanging.
fn run_loop(vm: &mut Vm, fx: &Fixture, cap: usize) {
    for _ in 0..cap {
        vm.run_ready().expect("run_ready");
        if vm.pending_tasks() == 0 && !fx.has_pending() {
            return;
        }
        // settle anything due at the current clock; a settle spins the
        // poll without advancing (the next run_ready sees it)
        if fx.complete_due(vm.now_ms()) {
            continue;
        }
        let next = [fx.next_due(), vm.next_deadline()]
            .into_iter()
            .flatten()
            .filter(|&d| d > vm.now_ms())
            .min();
        match next {
            Some(d) => vm.set_now(d),
            None => vm.set_now(vm.now_ms() + 1),
        }
    }
    panic!(
        "the driving loop stalled: {} task(s) pending",
        vm.pending_tasks()
    );
}

// ---- await ordering ----

#[test]
fn await_orders_after_completion() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future } from "builtin";
import { probe } from "fixture";

async function job(log: opaque, u: str) -> nil {
    logger_log(log, 2, f"before:{u}");
    await probe(u);
    logger_log(log, 2, f"after:{u}");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(job(log, "a:10"));
}
"#;
    let (mut vm, sink, fx) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, &fx, 100);
    assert_eq!(
        *sink.borrow(),
        vec!["before:a:10", "after:a:10"],
        "the await parked until the handler future settled"
    );
    assert_eq!(vm.now_ms(), 10, "the clock advanced to the fixture's due");
}

// ---- launch-driven concurrency ----

#[test]
fn two_awaits_run_concurrently_and_settle_by_deadline() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future } from "builtin";
import { probe } from "fixture";

async function job(log: opaque, u: str) -> nil {
    logger_log(log, 2, f"before:{u}");
    await probe(u);
    logger_log(log, 2, f"done:{u}");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(job(log, "b:5"));
    launch_future(job(log, "a:20"));
}
"#;
    let (mut vm, sink, fx) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, &fx, 100);
    assert_eq!(
        *sink.borrow(),
        vec!["before:b:5", "before:a:20", "done:b:5", "done:a:20"],
        "both bodies launched before either settled; completions land by deadline"
    );
    assert_eq!(vm.now_ms(), 20);
}

// ---- fire and forget: a launched host future settles, answer discarded ----

#[test]
fn a_launched_host_future_settles_without_an_awaiter() {
    let src = r#"
import { create_logger } from "ink";
import { launch_future } from "builtin";
import { probe } from "fixture";

offer function main() -> nil {
    let _log = create_logger("t");
    launch_future(probe("ff:15"));
}
"#;
    let (mut vm, _sink, fx) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, &fx, 100);
    assert_eq!(
        vm.now_ms(),
        15,
        "the launched frame drove to its completion"
    );
    assert_eq!(vm.pending_tasks(), 0, "the retired frame left the poll set");
}

// ---- the fail path: the completer's message traps at the await ----

#[test]
fn a_failed_completer_traps_with_its_message() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future } from "builtin";
import { boom } from "fixture";

async function victim(log: opaque, u: str) -> nil {
    await boom(u);
    logger_log(log, 2, "unreachable");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(victim(log, "x:7"));
}
"#;
    let (mut vm, sink, fx) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    let mut trapped = None;
    for _ in 0..100 {
        if let Err(t) = vm.run_ready() {
            trapped = Some(t);
            break;
        }
        fx.complete_due(vm.now_ms());
        match fx.next_due() {
            Some(d) if d > vm.now_ms() => vm.set_now(d),
            _ => vm.set_now(vm.now_ms() + 1),
        }
    }
    let t = trapped.expect("the failed handler future traps the loop");
    assert!(
        t.msg.contains("kaboom:x"),
        "the fail message rides the handler's trap: {}",
        t.msg
    );
    assert!(
        !sink.borrow().iter().any(|l| l == "unreachable"),
        "the await never resumes past a failure"
    );
}

// ---- victim abort: the retired task's late host answer is discarded ----

#[test]
fn aborting_the_victim_retires_it_and_discards_the_late_host_result() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, sleep, LaunchedFutureHandle } from "builtin";
import { hang } from "fixture";

async function victim(log: opaque) -> nil {
    let buf: ?str = "held";
    await hang("x");
    logger_log(log, 2, "unreachable");
}

async function killer(log: opaque, h: LaunchedFutureHandle<nil>) -> nil {
    await sleep(10);
    let ok = h.abort();
    if (ok) { logger_log(log, 2, "killer:aborted"); }
}

offer function main() -> nil {
    let log = create_logger("t");
    let v = launch_future(victim(log));
    launch_future(killer(log, v));
}
"#;
    let (mut vm, sink, fx) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    // drive until the task abort has retired the victim: the ready
    // queue and the timers drain, and only the hung host future stays
    // pending on its handler future
    for _ in 0..200 {
        vm.run_ready().expect("run_ready");
        if vm.pending_tasks() == 1 {
            break;
        }
        match vm.next_deadline() {
            Some(d) if d > vm.now_ms() => vm.set_now(d),
            _ => vm.set_now(vm.now_ms() + 1),
        }
    }
    assert!(
        sink.borrow().iter().any(|l| l == "killer:aborted"),
        "the killer ran: {:?}",
        sink.borrow()
    );
    assert_eq!(
        vm.pending_tasks(),
        1,
        "the victim retired; the hung host future is the one still parked"
    );
    // the late result: the worker completes after the victim is gone —
    // the disclosed best-effort law says the answer is written to a
    // frame nobody resumes past the await: discarded, never trapped.
    // Observed without a poll-set receipt — the poll set drains on the
    // emptying lots alone.
    fx.settle_hung("late");
    vm.run_until_idle(rut_vm::interp::Wait::Block)
        .expect("the late settle drains");
    assert_eq!(vm.pending_tasks(), 0);
    assert!(
        sink.borrow().iter().any(|l| l == "killer:aborted"),
        "the killer's receipt survives the drain: {:?}",
        sink.borrow()
    );
    assert!(!sink.borrow().iter().any(|l| l == "unreachable"));
}

// ---- the ANSWER lane: await lifts the completed value ----

#[test]
fn await_delivers_the_host_answer() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future } from "builtin";
import { probe } from "fixture";

async function job(log: opaque, u: str) -> nil {
    let v = await probe(u);
    logger_log(log, 2, f"got:{v}");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(job(log, "k:10"));
}
"#;
    let (mut vm, sink, fx) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, &fx, 100);
    assert_eq!(
        *sink.borrow(),
        vec!["got:done:k"],
        "the await lifted the completed frame's answer"
    );
}

#[test]
fn await_delivers_through_user_frames_and_type_checks() {
    // the rgh shape: a user async fn awaits another user async fn whose
    // body awaits the HOST row — the value crosses two answer lanes
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future } from "builtin";
import { probe } from "fixture";

async function inner(log: opaque, u: str) -> str {
    logger_log(log, 2, "inner:start");
    let v = await probe(u);
    logger_log(log, 2, "inner:got");
    return v;
}

async function outer(log: opaque, u: str) -> str {
    logger_log(log, 2, "outer:start");
    let v = await inner(log, u);
    logger_log(log, 2, f"outer:{v}");
    return v;
}

async function job(log: opaque, u: str) -> nil {
    logger_log(log, 2, "job:start");
    let v = await outer(log, u);
    logger_log(log, 2, f"job:{v}");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(job(log, "n:5"));
}
"#;
    let (mut vm, sink, fx) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, &fx, 100);
    assert_eq!(
        *sink.borrow(),
        vec![
            "job:start",
            "outer:start",
            "inner:start",
            "inner:got",
            "outer:done:n",
            "job:done:n"
        ],
        "the answer crossed the user frame's answer lane, then the outer's"
    );
}

// ---- the ABI: one row answering `Future<str>` ----

#[test]
fn the_host_async_row_is_one_row_answering_future() {
    let src = r#"
import { launch_future } from "builtin";
import { probe } from "fixture";

async function job(u: str) -> nil {
    await probe(u);
}

offer function main() -> nil {
    launch_future(job("abi:5"));
}
"#;
    let p = linked(src);
    assert!(
        p.funcs
            .iter()
            .all(|f| !f.name().contains("__start") && !f.name().contains("__yield")),
        "no host family rows appear"
    );
    let fid = p
        .funcs
        .iter()
        .position(|f| {
            f.as_host()
                .is_some_and(|h| h.label.as_ref() == "fixture:probe")
        })
        .expect("the one host row exists");
    let probe = &p.funcs[fid];
    assert_eq!(probe.params(), vec![rut_ir::types::TY_STR]);
    match p.types.kind(probe.ret()) {
        rut_ir::types::TyKind::Future { elem } => {
            assert_eq!(*elem, rut_ir::types::TY_STR, "the ret is Future<str>");
        }
        other => panic!("the host async row answers Future<str>, got {other:?}"),
    }
    let job = p
        .funcs
        .iter()
        .find(|f| f.name() == "job")
        .expect("the app body");
    let child = p
        .funcs
        .iter()
        .find(|f| f.name().starts_with("async@"))
        .expect("the desugared async body");
    assert!(
        job.code()
            .iter()
            .any(|op| matches!(op, rut_ir::ops::Op::MakeFuture { .. })),
        "the declaration body mints its async block"
    );
    assert!(
        child
            .code()
            .iter()
            .any(|op| matches!(op, rut_ir::ops::Op::Call { func, .. } if *func == fid as u32)),
        "the call site is ONE Op::Call at the row's thunk"
    );
}

// ---- the thread law: a REAL worker completes across the boundary ----

#[test]
fn a_worker_thread_completes_and_the_poll_lane_drives_it() {
    // the thread row needs its own surface+registration, so build the
    // session by hand instead of `setup`. Its start closure spawns
    // std::thread — `std::thread` lives in the EMBEDDER closure only;
    // rut-vm touches atomics + the Mutex slot.
    let fixture = Pkg::builder(
        "fixture",
        &format!("{FIXTURE_DECL}export host async function wall(u: str) -> str;\n"),
    )
    .build();
    let app = r#"
import { create_logger, logger_log } from "ink";
import { launch_future } from "builtin";
import { wall } from "fixture";

async function job(log: opaque, u: str) -> nil {
    logger_log(log, 2, f"wall:before:{u}");
    await wall(u);
    logger_log(log, 2, f"wall:after:{u}");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(job(log, "t"));
}
"#;
    let mut pkgs: Vec<Pkg> = ink_pkgs();
    pkgs.push(fixture);
    // the root declares its heads (the Q2-4a sweep's law — the uses
    // diagnostic (D5) fires for a hand root that names an undeclared
    // mounted pkg): app rides the ink + fixture rows
    pkgs.push(
        rut_driver::Pkg::builder("app", app)
            .manifest(rut_driver::Manifest::lib("app", &["ink", "fixture"]))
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
    let plan = compiled.host_plan().clone();
    let prog = compiled.graph.program.expect("linked program");
    let flat = prog;
    let sink = Rc::new(RefCell::new(Vec::<String>::new()));
    let sink2 = sink.clone();
    let ctx = plan.context();
    let mut hosts = HostRegistry::new();
    plan.install_engine(&mut hosts);
    for h in rut_ink::pkg(move |m| sink2.borrow_mut().push(m.to_string())).hosts {
        let bound = plan.bind_pkg(h);
        hosts.install_host_pkg(&ctx, bound);
    }
    let fx = Rc::new(Fixture::default());
    let fx2 = fx.clone();
    rut_vm::register_async!(hosts, plan.binding_id("fixture", "index.rut", "probe").expect("fixture row"), (String,) -> String,
    move |u: String| {
        let (tx, rx) = oneshot::<String>();
        fx2.probe_start(tx, u);
        async move {
            rx.await.map_err(|_| Trap::new(TrapKind::Invalid, "probe sender dropped"))
        }
    });
    let fx3 = fx.clone();
    rut_vm::register_async!(hosts, plan.binding_id("fixture", "index.rut", "boom").expect("fixture row"), (String,) -> String,
    move |u: String| {
        let (tx, rx) = oneshot::<String>();
        let (key, ms) = split_arg(&u);
        let msg = format!("kaboom:{key}");
        fx3.boom_start(tx, msg.clone(), ms);
        async move {
            match rx.await {
                Ok(v) => Ok(v),
                Err(_) => Err(Trap::new(TrapKind::Invalid, msg)),
            }
        }
    });
    let fx4 = fx.clone();
    rut_vm::register_async!(hosts, plan.binding_id("fixture", "index.rut", "hang").expect("fixture row"), (String,) -> String,
    move |_u: String| {
        let (tx, rx) = oneshot::<String>();
        fx4.hang_start(tx);
        async move {
            rx.await.map_err(|_| Trap::new(TrapKind::Invalid, "hang sender dropped"))
        }
    });
    rut_vm::register_async!(hosts, plan.binding_id("fixture", "index.rut", "wall").expect("fixture row"), (String,) -> String,
    move |u: String| {
        let (tx, rx) = oneshot::<String>();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(30));
            let _ = tx.send(format!("walled:{u}"));
        });
        async move {
            rx.await.map_err(|_| Trap::new(TrapKind::Invalid, "wall sender dropped"))
        }
    });
    hosts.verify_against(&ctx.flatten());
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
    // wall-clock polling: the embedder loop spins; the worker thread
    // settles the completer from another thread
    for _ in 0..200 {
        vm.run_ready().expect("run_ready");
        if sink.borrow().iter().any(|l| l == "wall:after:t") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(
        *sink.borrow(),
        vec!["wall:before:t", "wall:after:t"],
        "the worker thread's completion woke the await through the poll lane"
    );
}

// ---- the run-waits lane: the driving protocol over REAL workers ----
//
// `offer function main() { launch_future(work()); }` with a delayed
// `register_async!` row — the user's bug shape. The pre-lane consumer
// loop (a capped non-parking spin) burned out and exited 0 with the
// output missing; `run_until_idle(Block)` parks on the machine's wake
// cell until the worker's settle, so the output lands and the run
// reports idle. (Verified against the pre-lane parent: the same
// program over the old loop shape lost the output — the scratch
// worktree check in this commit's body.)

/// The threaded session the run-waits tests ride (the wall test's
/// hand build, shared): ink + a ONE-row fixture pkg (`slow`
/// — a real worker that sleeps ~100 ms of wall time before
/// completing), the logger sink, and the same limits the fixture
/// harness uses. The test calls `main`; the drive to idle is the
/// protocol's own door ([`rut_vm::interp::Wait::Block`] — the CLI
/// consumer's exact path).
fn threaded_session(app: &str) -> (Vm, Rc<RefCell<Vec<String>>>) {
    let fixture = Pkg::builder(
        "fixture",
        "export host async function slow(u: str) -> str;\n",
    )
    .build();
    let mut pkgs: Vec<Pkg> = ink_pkgs();
    pkgs.push(fixture);
    // the root declares its heads (the D5 law — a hand root that names
    // an undeclared mounted pkg refuses)
    pkgs.push(
        rut_driver::Pkg::builder("app", app)
            .manifest(rut_driver::Manifest::lib("app", &["ink", "fixture"]))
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
    let plan = compiled.host_plan().clone();
    let prog = compiled.graph.program.expect("linked program");
    let flat = prog;
    let sink = Rc::new(RefCell::new(Vec::<String>::new()));
    let sink2 = sink.clone();
    let ctx = plan.context();
    let mut hosts = HostRegistry::new();
    plan.install_engine(&mut hosts);
    for h in rut_ink::pkg(move |m| sink2.borrow_mut().push(m.to_string())).hosts {
        let bound = plan.bind_pkg(h);
        hosts.install_host_pkg(&ctx, bound);
    }
    // the delayed row: a REAL worker thread sleeps ~100 ms of wall
    // time, then completes — long enough that the pre-lane burnout
    // loop (no park) could never catch it
    rut_vm::register_async!(hosts, plan.binding_id("fixture", "index.rut", "slow").expect("fixture row"), (String,) -> String,
    move |u: String| {
        let (tx, rx) = oneshot::<String>();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            let _ = tx.send(format!("slow:{u}"));
        });
        async move {
            rx.await.map_err(|_| Trap::new(TrapKind::Invalid, "slow sender dropped"))
        }
    });
    hosts.verify_against(&ctx.flatten());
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

/// The regression of record: the program shaped exactly like the
/// user's `index.rut` — `offer function main() { launch_future(work()); }`
/// with `work` awaiting the delayed row and writing observable
/// output. The output must LAND and the run must report idle. This
/// test FAILS on the pre-lane code: the old consumer loop never
/// parked, burned out its cap, and exited 0 with `slow:after` never
/// logged.
#[test]
fn the_run_waits_for_a_delayed_worker_and_reports_idle() {
    let app = r#"
import { create_logger, logger_log } from "ink";
import { launch_future } from "builtin";
import { slow } from "fixture";

async function work(log: opaque, u: str) -> nil {
    logger_log(log, 2, f"slow:before:{u}");
    await slow(u);
    logger_log(log, 2, f"slow:after:{u}");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(work(log, "t"));
}
"#;
    let (mut vm, sink) = threaded_session(app);
    vm.call::<_, ()>("main", ()).expect("main");
    let idle = vm
        .run_until_idle(rut_vm::interp::Wait::Block)
        .expect("clean run");
    assert_eq!(idle, rut_vm::interp::Idle::Drained, "the run reports idle");
    assert_eq!(
        *sink.borrow(),
        vec!["slow:before:t", "slow:after:t"],
        "the output lands — the protocol waited out the real worker"
    );
}

/// The nested edge: a completion whose awaiter launches ANOTHER
/// future — derived work re-populates the lots mid-run, and Drained
/// arrives only after the whole chain settles. The log names the
/// order: the first await's continuation, the derived launch's first
/// segment, its await's continuation.
#[test]
fn a_derived_launch_settles_before_idle() {
    let app = r#"
import { create_logger, logger_log } from "ink";
import { launch_future } from "builtin";
import { slow } from "fixture";

async function second(log: opaque) -> nil {
    logger_log(log, 2, "chain:second");
    await slow("2nd");
    logger_log(log, 2, "chain:second:after");
}

async function work(log: opaque) -> nil {
    await slow("1st");
    logger_log(log, 2, "chain:first");
    launch_future(second(log));
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(work(log));
}
"#;
    let (mut vm, sink) = threaded_session(app);
    vm.call::<_, ()>("main", ()).expect("main");
    let idle = vm
        .run_until_idle(rut_vm::interp::Wait::Block)
        .expect("clean run");
    assert_eq!(
        idle,
        rut_vm::interp::Idle::Drained,
        "idle only after the chain settles"
    );
    assert_eq!(
        *sink.borrow(),
        vec!["chain:first", "chain:second", "chain:second:after"],
        "the derived launch ran to ITS idle, inside the same run"
    );
}

// ---- a host async row has a value ----

#[test]
fn a_host_async_row_has_a_value() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future } from "builtin";
import { probe } from "fixture";

async function job(log: opaque, u: str) -> nil {
    let f = probe;
    let v = await f(u);
    logger_log(log, 2, f"got:{v}");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(job(log, "val:5"));
}
"#;
    let (mut vm, sink, fx) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, &fx, 100);
    assert_eq!(
        *sink.borrow(),
        vec!["got:done:val"],
        "the host async row's value is fn(str) -> Future<str> and awaits the call"
    );
}

// ---- cancellation is a drop: a select2 loser drops the handler future ----

struct DropCounter(std::sync::Arc<std::sync::atomic::AtomicUsize>);

impl Drop for DropCounter {
    fn drop(&mut self) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

#[test]
fn a_cancel_drops_the_handler_future() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, sleep, select2 } from "builtin";
import { dropme } from "fixture";

async function job(log: opaque) -> nil {
    let w = await select2(dropme("x"), sleep(1));
    logger_log(log, 2, f"lost={w.is_b()}");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(job(log));
}
"#;
    let fixture = Pkg::builder(
        "fixture",
        "export host async function dropme(u: str) -> str;\n",
    )
    .build();
    let mut pkgs: Vec<Pkg> = ink_pkgs();
    pkgs.push(fixture);
    pkgs.push(
        rut_driver::Pkg::builder("app", src)
            .manifest(rut_driver::Manifest::lib("app", &["ink", "fixture"]))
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
    let plan = compiled.host_plan().clone();
    let prog = compiled.graph.program.expect("linked program");
    let sink = Rc::new(RefCell::new(Vec::<String>::new()));
    let sink2 = sink.clone();
    let ctx = plan.context();
    let mut hosts = HostRegistry::new();
    plan.install_engine(&mut hosts);
    for h in rut_ink::pkg(move |m| sink2.borrow_mut().push(m.to_string())).hosts {
        let bound = plan.bind_pkg(h);
        hosts.install_host_pkg(&ctx, bound);
    }
    let drops = Arc::new(AtomicUsize::new(0));
    let drops2 = drops.clone();
    let held = Rc::new(RefCell::new(Vec::<Sender<String>>::new()));
    let held2 = held.clone();
    rut_vm::register_async!(hosts, plan.binding_id("fixture", "index.rut", "dropme").expect("fixture row"), (String,) -> String,
    move |_u: String| {
        let guard = DropCounter(drops2.clone());
        let (tx, rx) = oneshot::<String>();
        held2.borrow_mut().push(tx);
        async move {
            let _guard = guard;
            rx.await.map_err(|_| Trap::new(TrapKind::Invalid, "dropped"))
        }
    });
    hosts.verify_against(&ctx.flatten());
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
    // the host read parks, the sleep(1) wins the race, the loser cancels
    for _ in 0..200 {
        vm.run_ready().expect("run_ready");
        if vm.pending_tasks() == 0 {
            break;
        }
        match vm.next_deadline() {
            Some(d) if d > vm.now_ms() => vm.set_now(d),
            _ => {}
        }
    }
    assert_eq!(*sink.borrow(), vec!["lost=true"]);
    assert_eq!(
        drops.load(Ordering::SeqCst),
        1,
        "the cancelled handler future was dropped exactly once"
    );
    assert_eq!(
        held.borrow().len(),
        1,
        "the sender was still held by the test"
    );
}
