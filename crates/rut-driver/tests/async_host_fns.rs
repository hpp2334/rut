// The host future lane (phase 4): `pub host async fn` weaves its call
// sites into COLD engine-woven Future frames whose state field holds a
// HOST cell — the Completer box `__start` answers. Every fixture
// future here registers through `rut_vm::register_async!` (the ONE
// closure law) and drives on the virtual clock: await ordering,
// launch-driven concurrency, the fail path's trap at the await, the
// cancel arm (the frame's cancelled flag) with late results
// discarded, and the direct row marshal (`__start`/`__yield`/`__take`).

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use rut_driver::Mode;
use rut_driver::Pkg;
use rut_vm::interp::{HostRegistry, Limits, Vm};
use rut_vm::Completer;

const INK_HOST_DECL: &str = include_str!("../../../rut/ink_host/src/ink_host.d.rut");

// The fixture surface: three async rows whose virtual behavior is
// spelled in the argument — `key:ms` completes at +ms (`probe`),
// fails at +ms with `kaboom:key` (`boom`), or never settles on its
// own (`hang`, the cancel lane's victim).
const FIXTURE_DECL: &str = "\
pub host async fn probe(u: str) -> str;
pub host async fn boom(u: str) -> str;
pub host async fn hang(u: str) -> str;
";

#[derive(Default)]
struct Fixture {
    /// probe: (deadline, key, completer)
    dues: RefCell<Vec<(u64, String, Completer<String>)>>,
    /// boom: (deadline, message, completer)
    fail_dues: RefCell<Vec<(u64, String, Completer<String>)>>,
    /// hang: no deadline — settles only when the test says so
    hung: RefCell<Vec<Completer<String>>>,
    /// the cancel arm's receipts
    cancels: Cell<usize>,
}

fn split_arg(u: &str) -> (String, u64) {
    match u.rsplit_once(':') {
        Some((k, ms)) => (k.to_string(), ms.parse().unwrap_or(0)),
        None => (u.to_string(), 0),
    }
}

impl Fixture {
    fn probe_start(&self, c: Completer<String>, u: String) {
        let (key, ms) = split_arg(&u);
        self.dues.borrow_mut().push((ms, key, c));
    }
    fn boom_start(&self, c: Completer<String>, u: String) {
        let (key, ms) = split_arg(&u);
        let msg = format!("kaboom:{key}");
        self.fail_dues.borrow_mut().push((ms, msg, c));
    }
    fn hang_start(&self, c: Completer<String>, _u: String) {
        self.hung.borrow_mut().push(c);
    }
    fn bump_cancel(&self) {
        self.cancels.set(self.cancels.get() + 1);
    }
    fn cancel_count(&self) -> usize {
        self.cancels.get()
    }
    fn complete_due(&self, now: u64) -> bool {
        let mut settled = false;
        {
            let mut dues = self.dues.borrow_mut();
            for (d, key, c) in dues.iter() {
                if *d <= now {
                    c.complete(format!("done:{key}"));
                    settled = true;
                }
            }
            dues.retain(|(d, _, _)| *d > now);
        }
        {
            let mut fds = self.fail_dues.borrow_mut();
            for (d, msg, c) in fds.iter() {
                if *d <= now {
                    c.fail(msg.clone());
                    settled = true;
                }
            }
            fds.retain(|(d, _, _)| *d > now);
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
        for c in self.hung.borrow().iter() {
            c.complete(v.to_string());
        }
        self.hung.borrow_mut().clear();
    }
}

/// Mount the world, register the fixture rows through `register_async!`
/// (both macro forms — `hang` carries the abort closure), and pass the
/// boot join: `expected_host_fns` must have EXPANDED the async
/// rows into their families, or the verify panics here.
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
    let ink_host = Pkg::host_surface("ink_host", INK_HOST_DECL, "ink_host.d.rut", BTreeMap::new())
        .expect("the ink_host surface is valid")
        .build();
    let fixture = Pkg::host_surface("fixture", FIXTURE_DECL, "fixture.d.rut", BTreeMap::new())
        .expect("the fixture surface is valid")
        .build();
    let mut pkgs: Vec<Pkg> = rut_native::dir_pkgs(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rut/futures"),
    )
    .expect("the async pair walks")
    .pkgs()
    .to_vec();
    pkgs.push(ink_host);
    pkgs.push(fixture);
    pkgs.push(
        rut_driver::Pkg::builder("app", src, Mode::Impl)
            .manifest(rut_driver::Manifest::lib(
                "app",
                &["fixture", "futures", "ink_host"],
            ))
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
    let ink_host = Pkg::host_surface("ink_host", INK_HOST_DECL, "ink_host.d.rut", BTreeMap::new())
        .expect("the ink_host surface is valid")
        .build();
    let fixture = Pkg::host_surface("fixture", FIXTURE_DECL, "fixture.d.rut", BTreeMap::new())
        .expect("the fixture surface is valid")
        .build();
    let mut pkgs: Vec<Pkg> = rut_native::dir_pkgs(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rut/futures"),
    )
    .expect("the async pair walks")
    .pkgs()
    .to_vec();
    pkgs.push(ink_host);
    pkgs.push(fixture);
    // the root DECLARES its uses structurally (the async pair, the
    // lowered ink_host + fixture surfaces)
    pkgs.push(
        rut_driver::Pkg::builder("app", src, Mode::Impl)
            .manifest(rut_driver::Manifest::lib(
                "app",
                &["fixture", "futures", "ink_host"],
            ))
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
    let prog = compiled.graph.program.expect("linked program");
    let flat = rut_compiler::link::flatten(prog);
    let sink = Rc::new(RefCell::new(Vec::<String>::new()));
    let sink2 = sink.clone();
    let ctx = program_of(&pkgs).host_pkg_ctx();
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(
        &ctx,
        rut_std::logger::pkg(move |m| sink2.borrow_mut().push(m.to_string())),
    );
    hosts.install_host_pkg(&ctx, rut_std::async_host::pkg());
    let fx = Rc::new(Fixture::default());
    let fx2 = fx.clone();
    rut_vm::register_async!(hosts, "fixture::probe", (String,) -> String,
        move |c: Completer<String>, u: String| { fx2.probe_start(c, u) });
    let fx3 = fx.clone();
    rut_vm::register_async!(hosts, "fixture::boom", (String,) -> String,
        move |c: Completer<String>, u: String| { fx3.boom_start(c, u) });
    let fx4 = fx.clone();
    let fx5 = fx.clone();
    rut_vm::register_async!(hosts, "fixture::hang", (String,) -> String,
        move |c: Completer<String>, u: String| { fx4.hang_start(c, u) },
        move |_c: Completer<String>| { fx5.bump_cancel() });
    // the boot join over the EXPANDED expectations — the decl
    // grammar spells one row, the embedder binds five bodies
    hosts.verify_against(&ctx.flatten());
    let limits = Limits {
        fuel: Some(4_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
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
use ink_host::{ create_logger, logger_log };
use futures::launch_future;
use fixture::probe;

async fn job(log: opaque, u: str) -> nil {
    logger_log(log, 2, f"before:{u}");
    await probe(u);
    logger_log(log, 2, f"after:{u}");
}

entry fn main() -> nil {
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
        "the await parked until the completer settled"
    );
    assert_eq!(vm.now_ms(), 10, "the clock advanced to the fixture's due");
}

// ---- launch-driven concurrency ----

#[test]
fn two_awaits_run_concurrently_and_settle_by_deadline() {
    let src = r#"
use ink_host::{ create_logger, logger_log };
use futures::launch_future;
use fixture::probe;

async fn job(log: opaque, u: str) -> nil {
    logger_log(log, 2, f"before:{u}");
    await probe(u);
    logger_log(log, 2, f"done:{u}");
}

entry fn main() -> nil {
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
use ink_host::create_logger;
use futures::launch_future;
use fixture::probe;

entry fn main() -> nil {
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
use ink_host::{ create_logger, logger_log };
use futures::launch_future;
use fixture::boom;

async fn victim(log: opaque, u: str) -> nil {
    await boom(u);
    logger_log(log, 2, "unreachable");
}

entry fn main() -> nil {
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
    let t = trapped.expect("the failed completer traps the loop");
    assert!(
        t.msg.contains("kaboom:x"),
        "the fail message rides the trap: {}",
        t.msg
    );
    assert!(
        !sink.borrow().iter().any(|l| l == "unreachable"),
        "the await never resumes past a failure"
    );
}

// ---- cancellation: the frame's flag maps to the cancel arm ----

#[test]
fn cancel_maps_the_data_path_to_the_arm_and_discards_late_results() {
    let src = r#"
use ink_host::{ create_logger, logger_log };
use futures::{ launch_future, sleep, LaunchedFutureHandle };
use fixture::hang;

async fn victim(log: opaque) -> nil {
    let buf: ?str = "held";
    await hang("x");
    logger_log(log, 2, "unreachable");
}

async fn killer(log: opaque, h: LaunchedFutureHandle<nil>) -> nil {
    await sleep(10);
    let ok = h.abort();
    if (ok) { logger_log(log, 2, "killer:aborted"); }
}

entry fn main() -> nil {
    let log = create_logger("t");
    let v = launch_future(victim(log));
    launch_future(killer(log, v));
}
"#;
    let (mut vm, sink, fx) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    // drive until the task abort has retired the victim: the ready
    // queue and the timers drain, and only the hung host future stays
    // pending on its Completer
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
    // the task is gone; the host frame is the poll set's business —
    // cancel it through the receipt and the arm fires
    let frame = vm
        .first_host_pending()
        .expect("the hung future is reachable");
    assert!(vm.cancel(frame), "a parked host future cancels");
    vm.run_ready()
        .expect("the cancel spin drives the launched frame");
    assert_eq!(fx.cancel_count(), 1, "the abort closure fired exactly once");
    vm.run_ready()
        .expect("the next spin retires the poll set's entry");
    assert_eq!(
        vm.pending_tasks(),
        0,
        "the cancelled host frame left the set"
    );
    // the late result: the worker completes after the cancel — the
    // disclosed best-effort law says it is discarded, never trapped
    fx.settle_hung("late");
    vm.run_ready().expect("the late settle spins clean");
    assert_eq!(vm.pending_tasks(), 0);
    assert!(!sink.borrow().iter().any(|l| l == "unreachable"));
}

// ---- the ANSWER lane: await lifts the completed value ----

#[test]
fn await_delivers_the_host_answer() {
    let src = r#"
use ink_host::{ create_logger, logger_log };
use futures::launch_future;
use fixture::probe;

async fn job(log: opaque, u: str) -> nil {
    let v = await probe(u);
    logger_log(log, 2, f"got:{v}");
}

entry fn main() -> nil {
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
use ink_host::{ create_logger, logger_log };
use futures::launch_future;
use fixture::probe;

async fn inner(log: opaque, u: str) -> str {
    logger_log(log, 2, "inner:start");
    let v = await probe(u);
    logger_log(log, 2, "inner:got");
    return v;
}

async fn outer(log: opaque, u: str) -> str {
    logger_log(log, 2, "outer:start");
    let v = await inner(log, u);
    logger_log(log, 2, f"outer:{v}");
    return v;
}

async fn job(log: opaque, u: str) -> nil {
    logger_log(log, 2, "job:start");
    let v = await outer(log, u);
    logger_log(log, 2, f"job:{v}");
}

entry fn main() -> nil {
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

// ---- the ABI: the yield rows take the state cell alone ----

#[test]
fn the_host_yield_rows_take_the_state_cell_alone() {
    // law 3: the four `async_host` rows cross one opaque argument —
    // the state cell — and the sealing wrapper takes the frame alone
    let src = r#"
use futures::launch_future;
use fixture::probe;

async fn job(u: str) -> nil {
    await probe(u);
}

entry fn main() -> nil {
    launch_future(job("abi:5"));
}
"#;
    let p = linked(src);
    let name_of = |id: rut_ir::IdentId| p.interner.name(id).to_string();
    for full in [
        "fixture::probe__yield",
        "fixture::probe__take",
        "fixture::probe__cancel",
    ] {
        let f = p
            .funcs
            .iter()
            .find(|f| name_of(f.name) == full)
            .unwrap_or_else(|| panic!("`{full}` exists in the linked program"));
        assert_eq!(
            f.params,
            vec![rut_ir::types::TY_OPAQUE],
            "`{full}` takes the state cell alone"
        );
    }
    let wrap = p
        .funcs
        .iter()
        .find(|f| name_of(f.name) == "fixture::probe__yield.wrap")
        .expect("the sealing wrapper exists");
    assert_eq!(wrap.params.len(), 1, "the wrapper takes the frame alone");
}

// ---- the rows, driven directly: the marshal lane end to end ----

#[test]
fn the_rows_drive_directly_through_call_host_row() {
    let src = r#"
use futures::launch_future;
use fixture::probe;

async fn job(u: str) -> nil {
    await probe(u);
}

entry fn main() -> nil {
    launch_future(job("direct:25"));
}
"#;
    use rut_vm::Value;
    let (mut vm, _sink, fx) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    // a fresh state cell, minted straight through the start row
    let cell = vm
        .call_host_row("fixture::probe__start", &[Value::Str("k:0".into())])
        .expect("start answers the state cell");
    let Value::Opaque(cell) = cell else {
        panic!("the start row answers the state cell box, got {cell:?}");
    };
    // the resumption probe answers pending before the settle...
    let p = vm
        .call_host_row("fixture::probe__yield", &[Value::Opaque(cell.clone())])
        .expect("yield probes");
    assert_eq!(p, Value::I64(rut_vm::PENDING as i64));
    // ...and a take before the settle is the misuse trap
    let early = vm.call_host_row("fixture::probe__take", &[Value::Opaque(cell.clone())]);
    assert!(
        early
            .err()
            .map(|t| t.msg.contains("still pending"))
            .unwrap_or(false),
        "a pending take traps"
    );
    // settle through the fixture's due lane (deadline 0)
    assert!(fx.complete_due(0), "the fixture settled");
    // the probe flips to ready, the take marshals ON the VM thread
    let p = vm
        .call_host_row("fixture::probe__yield", &[Value::Opaque(cell.clone())])
        .expect("yield probes");
    assert_eq!(p, Value::I64(rut_vm::READY as i64));
    let ans = vm
        .call_host_row("fixture::probe__take", &[Value::Opaque(cell.clone())])
        .expect("take");
    assert_eq!(
        ans,
        Value::Str("done:k".into()),
        "the answer crossed through the phase-1 return lane"
    );
    // the decl row itself never runs — the weave mints the future
    let err = vm
        .call_host_row("fixture::probe", &[Value::Str("k".into())])
        .expect_err("the decl row traps");
    assert!(
        err.msg.contains("called through its decl row"),
        "the decl row is the teaching trap: {}",
        err.msg
    );
}

// ---- the thread law: a REAL worker completes across the boundary ----

#[test]
fn a_worker_thread_completes_and_the_poll_lane_drives_it() {
    // the thread row needs its own surface+registration, so build the
    // session by hand instead of `setup`. Its start closure spawns
    // std::thread — `std::thread` lives in the EMBEDDER closure only;
    // rut-vm touches atomics + the Mutex slot.
    let ink_host = Pkg::host_surface("ink_host", INK_HOST_DECL, "ink_host.d.rut", BTreeMap::new())
        .expect("ink_host")
        .build();
    let fixture = Pkg::host_surface(
        "fixture",
        &format!("{FIXTURE_DECL}pub host async fn wall(u: str) -> str;\n"),
        "fixture.d.rut",
        BTreeMap::new(),
    )
    .expect("fixture")
    .build();
    let app = r#"
use ink_host::{ create_logger, logger_log };
use futures::launch_future;
use fixture::wall;

async fn job(log: opaque, u: str) -> nil {
    logger_log(log, 2, f"wall:before:{u}");
    await wall(u);
    logger_log(log, 2, f"wall:after:{u}");
}

entry fn main() -> nil {
    let log = create_logger("t");
    launch_future(job(log, "t"));
}
"#;
    let mut pkgs: Vec<Pkg> = rut_native::dir_pkgs(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rut/futures"),
    )
    .expect("the async pair walks")
    .pkgs()
    .to_vec();
    pkgs.push(ink_host);
    pkgs.push(fixture);
    // the root declares its heads (the Q2-4a sweep's law — the uses
    // diagnostic (D5) fires for a hand root that names an undeclared
    // mounted pkg): app rides the ink_host surface + the futures pair
    pkgs.push(
        rut_driver::Pkg::builder("app", app, Mode::Impl)
            .manifest(rut_driver::Manifest::lib(
                "app",
                &["ink_host", "futures", "async_host", "fixture"],
            ))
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
    let prog = compiled.graph.program.expect("linked program");
    let flat = rut_compiler::link::flatten(prog);
    let sink = Rc::new(RefCell::new(Vec::<String>::new()));
    let sink2 = sink.clone();
    let ctx = program_of(&pkgs).host_pkg_ctx();
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(
        &ctx,
        rut_std::logger::pkg(move |m| sink2.borrow_mut().push(m.to_string())),
    );
    hosts.install_host_pkg(&ctx, rut_std::async_host::pkg());
    let fx = Rc::new(Fixture::default());
    let fx2 = fx.clone();
    rut_vm::register_async!(hosts, "fixture::probe", (String,) -> String,
        move |c: Completer<String>, u: String| { fx2.probe_start(c, u) });
    let fx3 = fx.clone();
    rut_vm::register_async!(hosts, "fixture::boom", (String,) -> String,
        move |c: Completer<String>, u: String| { fx3.boom_start(c, u) });
    let fx4 = fx.clone();
    rut_vm::register_async!(hosts, "fixture::hang", (String,) -> String,
        move |c: Completer<String>, u: String| { fx4.hang_start(c, u) });
    rut_vm::register_async!(hosts, "fixture::wall", (String,) -> String,
    move |c: Completer<String>, u: String| {
        let w = c.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(30));
            w.complete(format!("walled:{u}"));
        });
    });
    hosts.verify_against(&ctx.flatten());
    let limits = Limits {
        fuel: Some(4_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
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
// `entry fn main() { launch_future(work()); }` with a delayed
// `register_async!` row — the user's bug shape. The pre-lane consumer
// loop (a capped non-parking spin) burned out and exited 0 with the
// output missing; `run_until_idle(Block)` parks on the machine's wake
// cell until the worker's settle, so the output lands and the run
// reports idle. (Verified against the pre-lane parent: the same
// program over the old loop shape lost the output — the scratch
// worktree check in this commit's body.)

/// The threaded session the run-waits tests ride (the wall test's
/// hand build, shared): ink_host + a ONE-row fixture surface (`slow`
/// — a real worker that sleeps ~100 ms of wall time before
/// completing), the logger sink, and the same limits the fixture
/// harness uses. The test calls `main`; the drive to idle is the
/// protocol's own door ([`rut_vm::interp::Wait::Block`] — the CLI
/// consumer's exact path).
fn threaded_session(app: &str) -> (Vm, Rc<RefCell<Vec<String>>>) {
    let ink_host = Pkg::host_surface("ink_host", INK_HOST_DECL, "ink_host.d.rut", BTreeMap::new())
        .expect("ink_host")
        .build();
    let fixture = Pkg::host_surface(
        "fixture",
        "pub host async fn slow(u: str) -> str;\n",
        "fixture.d.rut",
        BTreeMap::new(),
    )
    .expect("fixture")
    .build();
    let mut pkgs: Vec<Pkg> = rut_native::dir_pkgs(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rut/futures"),
    )
    .expect("the async pair walks")
    .pkgs()
    .to_vec();
    pkgs.push(ink_host);
    pkgs.push(fixture);
    // the root declares its heads (the D5 law — a hand root that names
    // an undeclared mounted pkg refuses); `async_host` rides with the
    // futures pair
    pkgs.push(
        rut_driver::Pkg::builder("app", app, Mode::Impl)
            .manifest(rut_driver::Manifest::lib(
                "app",
                &["ink_host", "futures", "async_host", "fixture"],
            ))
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
    let prog = compiled.graph.program.expect("linked program");
    let flat = rut_compiler::link::flatten(prog);
    let sink = Rc::new(RefCell::new(Vec::<String>::new()));
    let sink2 = sink.clone();
    let ctx = program_of(&pkgs).host_pkg_ctx();
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(
        &ctx,
        rut_std::logger::pkg(move |m| sink2.borrow_mut().push(m.to_string())),
    );
    hosts.install_host_pkg(&ctx, rut_std::async_host::pkg());
    // the delayed row: a REAL worker thread sleeps ~100 ms of wall
    // time, then completes — long enough that the pre-lane burnout
    // loop (no park) could never catch it
    rut_vm::register_async!(hosts, "fixture::slow", (String,) -> String,
    move |c: Completer<String>, u: String| {
        let w = c.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            w.complete(format!("slow:{u}"));
        });
    });
    hosts.verify_against(&ctx.flatten());
    let limits = Limits {
        fuel: Some(4_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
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
/// user's `mod.rut` — `entry fn main() { launch_future(work()); }`
/// with `work` awaiting the delayed row and writing observable
/// output. The output must LAND and the run must report idle. This
/// test FAILS on the pre-lane code: the old consumer loop never
/// parked, burned out its cap, and exited 0 with `slow:after` never
/// logged.
#[test]
fn the_run_waits_for_a_delayed_worker_and_reports_idle() {
    let app = r#"
use ink_host::{ create_logger, logger_log };
use futures::launch_future;
use fixture::slow;

async fn work(log: opaque, u: str) -> nil {
    logger_log(log, 2, f"slow:before:{u}");
    await slow(u);
    logger_log(log, 2, f"slow:after:{u}");
}

entry fn main() -> nil {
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
use ink_host::{ create_logger, logger_log };
use futures::launch_future;
use fixture::slow;

async fn second(log: opaque) -> nil {
    logger_log(log, 2, "chain:second");
    await slow("2nd");
    logger_log(log, 2, "chain:second:after");
}

async fn work(log: opaque) -> nil {
    await slow("1st");
    logger_log(log, 2, "chain:first");
    launch_future(second(log));
}

entry fn main() -> nil {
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
