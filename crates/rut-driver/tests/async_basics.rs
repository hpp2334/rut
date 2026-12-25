// the async/await landing: the Future-only vocabulary.
// The weave (checkpoint brtable, the await expansion, the cancelled
// probe → drop path), the driving loop (ready + timer queues,
// drive / next_deadline / cancel), and the standard host set
// (futures' own rows). Trigger→completion is observed through
// the ink logger's recording native — the fmt batch's semantic-test
// pattern; diagnostics are pinned per message.

use std::cell::RefCell;
use std::rc::Rc;

use rut_driver::Pkg;
use rut_vm::interp::{HostRegistry, Limits, Vm};

const INK_SRC: &str = include_str!("../../../rut/ink/src/index.rut");

/// The pkgs as one program — the demand-side reads and the compile all
/// compose over the same program value.
fn program_of(pkgs: &[Pkg]) -> rut_driver::Bundle {
    pkgs.iter()
        .cloned()
        .fold(rut_driver::Bundle::builder().root("app"), |b, p| b.pkg(p))
        .build()
}

fn setup(src: &str) -> (Vm, Rc<RefCell<Vec<String>>>) {
    let ink = Pkg::builder("ink", INK_SRC).build();
    let mut pkgs: Vec<Pkg> = rut_native::dir_pkgs(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rut/futures"),
    )
    .expect("the futures pkg walks")
    .pkgs()
    .to_vec();
    pkgs.push(ink);
    // the root DECLARES its uses structurally (futures + the ink rows)
    pkgs.push(
        rut_driver::Pkg::builder("app", src)
            .manifest(rut_driver::Manifest::lib("app", &["futures", "ink"]))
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
    let ctx = program_of(&pkgs).host_pkg_ctx();
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(
        &ctx,
        rut_std::ink::pkg(move |m| sink2.borrow_mut().push(m.to_string())),
    );
    hosts.install_host_pkg(&ctx, rut_std::futures::pkg());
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
    let ink = Pkg::builder("ink", INK_SRC).build();
    let mut pkgs: Vec<Pkg> = rut_native::dir_pkgs(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rut/futures"),
    )
    .expect("the futures pkg walks")
    .pkgs()
    .to_vec();
    pkgs.push(ink);
    // the root DECLARES its uses structurally (futures + the ink rows)
    pkgs.push(
        rut_driver::Pkg::builder("app", src)
            .manifest(rut_driver::Manifest::lib("app", &["futures", "ink"]))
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
import { create_logger, logger_log } from "ink";
import { launch_future } from "futures";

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
import { launch_future, sleep } from "futures";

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
import { launch_future, sleep } from "futures";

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

// ---- cancellation: abort → the probe at the checkpoint → the drop path ----
//
// The full arc, orchestrated in-rut (the receipt lives in rut): the
// victim parks on a 60ms sleep; the killer waits 10ms, aborts the
// victim's receipt, and re-aborts. The victim's resumed probe fires
// the drop path; the second abort answers false (the state retired).

#[test]
fn abort_after_park_runs_the_drop_path_then_reports_false() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, sleep, LaunchedFutureHandle } from "futures";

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
    // the second abort answering false IS the drop-path observation:
    // the victim's state retired at its checkpoint's drop path before
    // the killer's next wake. The victim's 60ms sleep and the killer's
    // 10ms + 5ms sleeps all armed; the loop's final advance lands on
    // the last deadline (the killer's tail sleep armed after the clock
    // had jumped to 60)
    assert_eq!(vm.now_ms(), 65);
}

// ---- disposal at the cancellation checkpoint ----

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
import {{ DisposalContext }} from "builtin";
import {{ create_logger, logger_log }} from "ink";
import {{ launch_future, sleep, LaunchedFutureHandle }} from "futures";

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
    // let the loop drive the flagged victim: its checkpoint drop path
    // releases the local, and the drive-end drain runs its dispose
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
import {{ DisposalContext }} from "builtin";
import {{ create_logger, logger_log }} from "ink";
import {{ launch_future, sleep, LaunchedFutureHandle }} from "futures";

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
import { create_logger, logger_log } from "ink";
import { launch_future, LaunchedFutureHandle } from "futures";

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

// ---- the yield ABI: the frame alone ----

#[test]
fn the_yield_abi_carries_the_frame_alone() {
    // law 3: every yield row and wrapper takes the frame and nothing
    // else, the woven body has no second argv register, the Future<T>
    // slot carries no explicit params, and no `RunContext` row
    // survives anywhere in the tables
    let src = r#"
import { completer, Completer, Either2, launch_future, select2, select_all, sleep } from "futures";

async function job() -> nil {
    await select2(sleep(5), sleep(6));
    await select_all([sleep(1), sleep(2)]);
    let (f, done) = completer<i32>();
    done.resolve(7);
    await f;
    await sleep(3);
}

offer function main() -> nil {
    launch_future(job());
}
"#;
    let p = linked(src);
    // the eight engine-thunk FuncCodes: the four rows and their .wrap
    // twins
    for full in [
        "futures::__sleep_yield",
        "futures::__sleep_yield.wrap",
        "futures::__select2_yield",
        "futures::__select2_yield.wrap",
        "futures::__select_all_yield",
        "futures::__select_all_yield.wrap",
        "futures::__completer_yield",
        "futures::__completer_yield.wrap",
    ] {
        let f = p
            .funcs
            .iter()
            .find(|f| f.name.as_ref() == full)
            .unwrap_or_else(|| panic!("`{full}` exists in the linked program"));
        assert_eq!(f.params.len(), 1, "`{full}` takes the frame alone");
    }
    // the woven body: the frame is its only param
    let job = p
        .funcs
        .iter()
        .find(|f| f.name.as_ref() == "job")
        .expect("the woven job exists");
    assert_eq!(job.params.len(), 1, "the woven body takes the frame alone");
    // every `Future<..>` slot: one member, no explicit params (the
    // frame rides the vtable ABI as argv[0])
    for iface in &p.ifaces {
        if iface.name.text.starts_with("Future<") {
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
    for t in p.types.rows.iter() {
        let n = t.name.text.as_ref();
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
import { Future } from "builtin";
import { create_logger, logger_log } from "ink";
import { launch_future, sleep, LaunchedFutureHandle } from "futures";

async function parker(log: opaque) -> nil {
    // the annotated binding: the downcast's `?Future<nil>` answer
    // derefs into a `Future<nil>` binding — the one-consume surface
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
import { create_logger, logger_log } from "ink";
import { launch_future } from "futures";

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
import { launch_future, sleep } from "futures";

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
import { sleep } from "futures";

export async function fetch(x: i32) -> i32 {
    await sleep(3);
    return x + 1;
}
"#;
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future } from "futures";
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
    // setup's shape plus the kit pkg: futures, the kit (its own
    // manifest declaring the futures dep), ink's rows, app
    let ink = Pkg::builder("ink", INK_SRC).build();
    let mut pkgs: Vec<Pkg> = rut_native::dir_pkgs(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rut/futures"),
    )
    .expect("the futures pkg walks")
    .pkgs()
    .to_vec();
    pkgs.push(
        rut_driver::Pkg::builder("kit", KIT)
            .manifest(rut_driver::Manifest::lib("kit", &["futures"]))
            .build(),
    );
    pkgs.push(ink);
    pkgs.push(
        rut_driver::Pkg::builder("app", src)
            .manifest(rut_driver::Manifest::lib("app", &["futures", "ink", "kit"]))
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
    // white-box: the KIT's frame row (the wrapper mints its cells) is
    // in the merged table with a FILLED Future yield slot (the woven
    // driven half), and the `#start@fetch` wrapper rode the fn table.
    // The id law: the vtable nests by scope, and the kit's frame pair
    // is read straight off the wrapper's own mint — the importer's
    // await weaves a `#frame@fetch` row of its own, so a name walk
    // cannot tell the two apart (scope order is not compile order).
    assert!(
        flat.funcs.iter().any(|f| f.name.as_ref() == "#start@fetch"),
        "the start wrapper rode the kit's fn table"
    );
    let start = flat
        .funcs
        .iter()
        .find(|f| f.name.as_ref() == "#start@fetch")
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
        flat.vtables[frame_row.as_bits() as usize]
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
        rut_std::ink::pkg(move |m| sink2.borrow_mut().push(m.to_string())),
    );
    hosts.install_host_pkg(&ctx, rut_std::futures::pkg());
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
    // the observable only the wrapper-driven weave produces: the
    // crossed future parked on the kit's own `await sleep(3)` (a
    // multi-state weave, resumed by the timer) and answered 42
    assert_eq!(*sink.borrow(), vec!["fetched 42"]);
    assert_eq!(vm.now_ms(), 3, "the kit's own await advanced the clock");
}

// ---- the total park-spill law: every register in use rides the frame ----

#[test]
fn staging_temp_survives_the_park() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, sleep } from "futures";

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
import { launch_future, sleep } from "futures";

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
import { launch_future, sleep } from "futures";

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
import { launch_future, sleep } from "futures";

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
import { launch_future, sleep } from "futures";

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
fn cancelled_run_releases_the_park_spill_at_the_drop() {
    let src = format!(
        r#"{DROPLOG}
import {{ DisposalContext }} from "builtin";
import {{ create_logger, logger_log }} from "ink";
import {{ launch_future, sleep, LaunchedFutureHandle }} from "futures";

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
    assert_eq!(vm.now_ms(), 65);
}
