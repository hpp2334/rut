// the async/await landing: the Future-only vocabulary.
// The weave (checkpoint brtable, the await expansion, the cancelled
// probe → drop path), the driving loop (ready + timer queues,
// drive / next_deadline / cancel), and the standard host set
// (async_host + futures). Trigger→completion is observed through
// the ink_host logger's recording native — the fmt batch's semantic-test
// pattern; diagnostics are pinned per message.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use rut_driver::Mode;
use rut_driver::Pkg;
use rut_vm::interp::{HostRegistry, Limits, Vm};

const INK_HOST_DECL: &str = include_str!("../../../rut/ink_host/src/ink_host.d.rut");

/// The pkgs as one program — the demand-side reads and the compile all
/// compose over the same program value.
fn program_of(pkgs: &[Pkg]) -> rut_driver::Bundle {
    pkgs.iter()
        .cloned()
        .fold(rut_driver::Bundle::builder().root("app"), |b, p| b.pkg(p))
        .build()
}

fn setup(src: &str) -> (Vm, Rc<RefCell<Vec<String>>>) {
    let ink_host = Pkg::host_surface("ink_host", INK_HOST_DECL, "ink_host.d.rut", BTreeMap::new())
        .expect("the ink_host surface is valid")
        .build();
    let mut pkgs: Vec<Pkg> = rut_native::dir_pkgs(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rut/futures"),
    )
    .expect("the async pair walks")
    .pkgs()
    .to_vec();
    pkgs.push(ink_host);
    // the root DECLARES its uses structurally (the async pair + the
    // lowered ink_host surface)
    pkgs.push(
        rut_driver::Pkg::builder("app", src, Mode::Impl)
            .manifest(rut_driver::Manifest::lib("app", &["futures", "ink_host"]))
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
    hosts.verify_against(&expected);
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

/// The linked program over the same pkgs `setup` walks — the ABI pins
/// read the compiled tables directly, the VM never boots.
fn linked(src: &str) -> rut_ir::program::Program {
    let ink_host = Pkg::host_surface("ink_host", INK_HOST_DECL, "ink_host.d.rut", BTreeMap::new())
        .expect("the ink_host surface is valid")
        .build();
    let mut pkgs: Vec<Pkg> = rut_native::dir_pkgs(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rut/futures"),
    )
    .expect("the async pair walks")
    .pkgs()
    .to_vec();
    pkgs.push(ink_host);
    // the root DECLARES its uses structurally (the async pair + the
    // lowered ink_host surface)
    pkgs.push(
        rut_driver::Pkg::builder("app", src, Mode::Impl)
            .manifest(rut_driver::Manifest::lib("app", &["futures", "ink_host"]))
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

// ---- the weave runs ----

#[test]
fn launch_runs_to_completion() {
    let src = r#"
use ink_host::{ create_logger, logger_log };
use futures::launch_future;

async fn work(log: opaque, n: u32) -> nil {
    logger_log(log, 2, "begin");
    logger_log(log, 2, f"n={n}");
    logger_log(log, 2, "end");
}

entry fn main() -> nil {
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
use ink_host::{ create_logger, logger_log };
use futures::{ launch_future, sleep };

async fn tick(log: opaque) -> nil {
    for (let i = 0; i < 3; i += 1) {
        logger_log(log, 2, f"tick{i}");
        await sleep(10);
    }
    logger_log(log, 2, "done");
}

entry fn main() -> nil {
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
use ink_host::{ create_logger, logger_log };
use futures::{ launch_future, sleep };

async fn inner(log: opaque, tag: str) -> nil {
    logger_log(log, 2, f"{tag}:enter");
    await sleep(5);
    logger_log(log, 2, f"{tag}:exit");
}

async fn outer(log: opaque) -> nil {
    await inner(log, "a");
    await inner(log, "b");
    logger_log(log, 2, "outer:done");
}

entry fn main() -> nil {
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

// ---- cancellation: abort → the probe at the checkpoint → the drop path ----
//
// The full arc, orchestrated in-rut (the receipt lives in rut): the
// victim parks on a 60ms sleep; the killer waits 10ms, aborts the
// victim's receipt, and re-aborts. The victim's resumed probe fires
// the drop path; the second abort answers false (the state retired).

#[test]
fn abort_after_park_runs_the_drop_path_then_reports_false() {
    let src = r#"
use ink_host::{ create_logger, logger_log };
use futures::{ launch_future, sleep, LaunchedFutureHandle };

async fn victim(log: opaque) -> nil {
    let buf: ?str = "held";
    logger_log(log, 2, "victim:park");
    await sleep(60);
    logger_log(log, 2, "victim:unreachable");
}

async fn killer(log: opaque, h: LaunchedFutureHandle<nil>) -> nil {
    await sleep(10);
    let ok = h.abort();
    if (ok) { logger_log(log, 2, "killer:aborted"); }
    // let the loop drive the flagged victim: its drop path retires it
    await sleep(5);
    let ok2 = h.abort();
    if (ok2) { logger_log(log, 2, "killer:twice"); } else { logger_log(log, 2, "killer:second-false"); }
}

entry fn main() -> nil {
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
    // the second abort answering false IS the drop-path observation:
    // the victim's state retired at its checkpoint's drop path before
    // the killer's next wake. The victim's 60ms sleep and the killer's
    // 10ms + 5ms sleeps all armed; the loop's final advance lands on
    // the last deadline (the killer's tail sleep armed after the clock
    // had jumped to 60)
    assert_eq!(vm.now_ms(), 65);
}

// ---- disposal at the cancellation checkpoint ----

/// A `[disposal]`-marked local that logs through the ink_host logger when
/// the engine releases it — the disposal analog of the old on_drop
/// observation closures.
const DROPLOG: &str = r#"
struct DropLog { log: opaque; 
    fn new(log: opaque) -> Self { return Self { log: log }; }

    [disposal] fn dispose_log(self, cx: DisposalContext) {
        logger_log(self.log, 2, "dropped:buf");
    }
}

struct DropTag { log: opaque; tag: str; 
    fn new(log: opaque, tag: str) -> Self { return Self { log: log, tag: tag }; }

    [disposal] fn dispose_tag(self, cx: DisposalContext) {
        logger_log(self.log, 2, self.tag);
    }
}
"#;

#[test]
fn abort_after_park_disposes_locals_at_the_checkpoint() {
    let src = format!(
        r#"{DROPLOG}
use builtin::{{ DisposalContext }};
use ink_host::{{ create_logger, logger_log }};
use futures::{{ launch_future, sleep, LaunchedFutureHandle }};

async fn victim(log: opaque) -> nil {{
    let buf = DropLog::new(log);
    logger_log(log, 2, "victim:park");
    await sleep(60);
    logger_log(log, 2, "victim:unreachable");
}}

async fn killer(log: opaque, h: LaunchedFutureHandle<nil>) -> nil {{
    await sleep(10);
    let ok = h.abort();
    if (ok) {{ logger_log(log, 2, "killer:aborted"); }}
    // let the loop drive the flagged victim: its checkpoint drop path
    // releases the local, and the drive-end drain runs its dispose
    await sleep(5);
    let ok2 = h.abort();
    if (ok2) {{ logger_log(log, 2, "killer:twice"); }} else {{ logger_log(log, 2, "killer:second-false"); }}
}}

entry fn main() -> nil {{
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
use builtin::{{ DisposalContext }};
use ink_host::{{ create_logger, logger_log }};
use futures::{{ launch_future, sleep, LaunchedFutureHandle }};

async fn victim(log: opaque) -> nil {{
    let a = DropTag::new(log, "drop:a");
    let b = DropTag::new(log, "drop:b");
    await sleep(60);
    logger_log(log, 2, "unreachable");
}}

async fn killer(log: opaque, h: LaunchedFutureHandle<nil>) -> nil {{
    await sleep(30);
    let ok = h.abort();
    if (ok) {{ logger_log(log, 2, "killer:aborted"); }} else {{ logger_log(log, 2, "killer:late"); }}
}}

entry fn main() -> nil {{
    let log = create_logger("t");
    let v = launch_future(victim(log));
    launch_future(killer(log, v));
}}
"#
    );
    let (mut vm, sink) = setup(&src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 200);
    // `a` is declared before `b`, so at the resume arm's drop path `b`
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
use ink_host::{ create_logger, logger_log };
use futures::{ launch_future, LaunchedFutureHandle };

async fn job(log: opaque) -> nil {
    logger_log(log, 2, "body-ran");
}

entry fn main() -> nil {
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

// ---- the yield ABI: the frame alone ----

#[test]
fn the_yield_abi_carries_the_frame_alone() {
    // law 3: every yield row and wrapper takes the frame and nothing
    // else, the woven body has no second argv register, the Future<T>
    // slot carries no explicit params, and no `RunContext` row
    // survives anywhere in the tables
    let src = r#"
use futures::{ completer, Completer, Either2, launch_future, select2, select_all, sleep };

async fn job() -> nil {
    await select2(sleep(5), sleep(6));
    await select_all([sleep(1), sleep(2)]);
    let (f, done) = completer<i32>();
    done.resolve(7);
    await f;
    await sleep(3);
}

entry fn main() -> nil {
    launch_future(job());
}
"#;
    let p = linked(src);
    let name_of = |id: rut_ir::IdentId| p.interner.name(id).to_string();
    // the eight engine-thunk FuncCodes: the four rows and their .wrap
    // twins
    for full in [
        "async_host::__sleep_yield",
        "async_host::__sleep_yield.wrap",
        "async_host::__select2_yield",
        "async_host::__select2_yield.wrap",
        "async_host::__select_all_yield",
        "async_host::__select_all_yield.wrap",
        "async_host::__completer_yield",
        "async_host::__completer_yield.wrap",
    ] {
        let f = p
            .funcs
            .iter()
            .find(|f| name_of(f.name) == full)
            .unwrap_or_else(|| panic!("`{full}` exists in the linked program"));
        assert_eq!(f.params.len(), 1, "`{full}` takes the frame alone");
    }
    // the woven body: the frame is its only param
    let job = p
        .funcs
        .iter()
        .find(|f| name_of(f.name) == "job")
        .expect("the woven job exists");
    assert_eq!(job.params.len(), 1, "the woven body takes the frame alone");
    // every `Future<..>` slot: one member, no explicit params (the
    // frame rides the vtable ABI as argv[0])
    for iface in &p.ifaces {
        if name_of(iface.name).starts_with("Future<") {
            assert_eq!(iface.methods.len(), 1, "a Future slot has one member");
            assert!(
                iface.methods[0].params.is_empty(),
                "the yield slot carries no explicit params: {:?}",
                iface.methods[0].params
            );
        }
    }
    // the cx record is gone: no type row names `RunContext` bare or as
    // a `::`-tail
    for t in p.types.blocks.iter().flatten().flat_map(|b| b.rows.iter()) {
        let n = name_of(t.name);
        assert!(
            n != "RunContext" && !n.ends_with("::RunContext"),
            "no `RunContext` row survives: {n}"
        );
    }
}

// ---- the sealed mint recovers as a live Future ----

// The mint crosses SEALED (`__sleep -> opaque`): the rut face's
// `opaque::downcast<Future<nil>>` recovers it, and the recovered frame
// drives, parks, resumes, and aborts like any other.

#[test]
fn a_bound_sleep_future_drives_and_aborts_through_the_box() {
    let src = r#"
use builtin::{ Future };
use ink_host::{ create_logger, logger_log };
use futures::{ launch_future, sleep, LaunchedFutureHandle };

async fn parker(log: opaque) -> nil {
    // the annotated binding: the downcast's `?Future<nil>` answer
    // derefs into a `Future<nil>` binding — the one-consume surface
    let s: Future<nil> = sleep(40);
    logger_log(log, 2, "parked");
    await s;
    logger_log(log, 2, "unreachable");
}

async fn killer(log: opaque, h: LaunchedFutureHandle<nil>) -> nil {
    await sleep(10);
    let ok = h.abort();
    if (ok) { logger_log(log, 2, "aborted-the-parked"); }
}

entry fn main() -> nil {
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
        "the recovered sleep future parked; the abort fired before the 40ms wake"
    );
    // the clock's final position is the victim's armed 40ms deadline:
    // the abort retired the frame at 10ms, but the park's armed timer
    // still owns its map entry — the wake fires and drives a retired
    // frame (a no-op), exactly the abort_after_park law
    assert_eq!(vm.now_ms(), 40);
}

// ---- fuel accounting per drive step ----

#[test]
fn fuel_is_charged_per_drive_step() {
    let src = r#"
use ink_host::{ create_logger, logger_log };
use futures::launch_future;

async fn work(log: opaque) -> nil {
    logger_log(log, 2, "ran");
}

entry fn main() -> nil {
    let log = create_logger("t");
    launch_future(work(log));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    let before = vm.fuel_used;
    vm.run_ready().expect("the drive");
    let after = vm.fuel_used;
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
use ink_host::{ create_logger, logger_log };
use futures::{ launch_future, sleep };

struct Box2 { pub v: i32 }

async fn work(log: opaque, seed: i32) -> nil {
    let r = Box2 { v: seed };
    let touch = fn() -> bool { r = Box2 { v: 5 }; return true; };
    await sleep(2);
    touch();
    logger_log(log, 2, f"r={r.v}");
}

entry fn main() -> nil {
    let log = create_logger("cap");
    launch_future(work(log, 1));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 100);
    assert_eq!(*sink.borrow(), vec!["r=5"]);
}

// ---- the crossed-export lane (plan10 phase 3): `pub async fn` ----

#[test]
fn crossed_async_runs_through_the_kit_wrapper() {
    // criterion 2: a `pub async fn` crossing packages goes
    // through the KIT's async wrapper. The exporter materializes the
    // crossing eagerly — the woven body roots like every `pub fn` and
    // the export row (real `is_async`, ANSWER ret) carries the
    // `#start@fetch` wrapper as `local` — so the importer's call is
    // the ordinary cross-package Call into the wrapper, and only the
    // wrapper-driven weave can produce the observed answer: the log
    // line names the awaited value, the ABI proof rides verify (a call
    // into the WOVEN body instead of the wrapper would carry the
    // declared arity into the frame-only ABI and fail), and the
    // white-box asserts the KIT's frame + wrapper crossed the link
    const KIT: &str = r#"
use futures::{ sleep };

pub async fn fetch(x: i32) -> i32 {
    await sleep(3);
    return x + 1;
}
"#;
    let src = r#"
use ink_host::{ create_logger, logger_log };
use futures::{ launch_future };
use kit::{ fetch };

async fn go(log: opaque) -> nil {
    let v = await fetch(41);
    logger_log(log, 2, f"fetched {v}");
}

entry fn main() -> nil {
    let log = create_logger("kit");
    launch_future(go(log));
}
"#;
    // setup's shape plus the kit pkg: the async pair, the kit (its own
    // manifest declaring the futures dep), the lowered ink_host, app
    let ink_host = Pkg::host_surface("ink_host", INK_HOST_DECL, "ink_host.d.rut", BTreeMap::new())
        .expect("the ink_host surface is valid")
        .build();
    let mut pkgs: Vec<Pkg> = rut_native::dir_pkgs(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rut/futures"),
    )
    .expect("the async pair walks")
    .pkgs()
    .to_vec();
    pkgs.push(
        rut_driver::Pkg::builder("kit", KIT, Mode::Impl)
            .manifest(rut_driver::Manifest::lib("kit", &["futures"]))
            .build(),
    );
    pkgs.push(ink_host);
    pkgs.push(
        rut_driver::Pkg::builder("app", src, Mode::Impl)
            .manifest(rut_driver::Manifest::lib(
                "app",
                &["futures", "ink_host", "kit"],
            ))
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
    let flat = rut_compiler::link::flatten(prog);
    // white-box: the KIT's frame row (the wrapper mints its cells) is
    // in the merged table with a FILLED Future yield slot (the woven
    // driven half), and the `#start@fetch` wrapper rode the fn table.
    // The id law: the vtable nests by scope, and the kit's frame pair
    // is read straight off the wrapper's own mint — the importer's
    // await weaves a `#frame@fetch` row of its own, so a name walk
    // cannot tell the two apart (scope order is not compile order).
    assert!(
        flat.funcs
            .iter()
            .any(|f| flat.interner.name(f.name) == "#start@fetch"),
        "the start wrapper rode the kit's fn table"
    );
    let start = flat
        .funcs
        .iter()
        .find(|f| flat.interner.name(f.name) == "#start@fetch")
        .expect("the start wrapper");
    let frame_row = start
        .code
        .iter()
        .find_map(|op| match op {
            rut_ir::ops::Op::NewCell { ty, .. } => Some(*ty),
            _ => None,
        })
        .expect("the wrapper mints the kit's frame");
    assert!(
        flat.vtables[frame_row.scope_id() as usize][frame_row.local_id() as usize]
            .iter()
            .any(|f| f.is_some()),
        "the driven half fills the kit frame's yield slot"
    );
    let sink = Rc::new(RefCell::new(Vec::<String>::new()));
    let sink2 = sink.clone();
    let ctx = program_of(&pkgs).host_pkg_ctx();
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(
        &ctx,
        rut_std::logger::pkg(move |m| sink2.borrow_mut().push(m.to_string())),
    );
    hosts.install_host_pkg(&ctx, rut_std::async_host::pkg());
    hosts.verify_against(&expected);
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
    run_loop(&mut vm, 100);
    // the observable only the wrapper-driven weave produces: the
    // crossed future parked on the kit's own `await sleep(3)` (a
    // multi-state weave, resumed by the timer) and answered 42
    assert_eq!(*sink.borrow(), vec!["fetched 42"]);
    assert_eq!(vm.now_ms(), 3, "the kit's own await advanced the clock");
}
