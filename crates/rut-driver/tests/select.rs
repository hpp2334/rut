// The structured-competition surface (the select/completer landing):
// `select2` / `select_all` (first-ready over engine-minted race frames;
// the losers cancelled by library law) and `completer` (the
// manually-resolvable future primitive). Runs observe through the ink
// logger's recording native — the async_basics pattern; every race
// drives through the standard host loop (ready queue + virtual clock).

use std::cell::RefCell;
use std::rc::Rc;

use rut_vm::interp::{HostRegistry, Limits, Vm};

fn setup(src: &str) -> (Vm, Rc<RefCell<Vec<String>>>) {
    setup_with(src, &[])
}

/// setup's shape plus extra compiled packages (the cross-unit pattern:
/// a dep pkg with its own manifest riding the bundle beside the app).
/// The app's manifest declares every package in the fold, so an extra
/// pkg is one argument away from being imported.
fn setup_with(src: &str, extra_pkgs: &[rut_driver::Pkg]) -> (Vm, Rc<RefCell<Vec<String>>>) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut pkgs: Vec<rut_driver::Pkg> = rut_native::dir_pkgs(&root.join("rut/ink"))
        .expect("mount ink")
        .pkgs()
        .to_vec();
    pkgs.extend(
        rut_native::dir_pkgs(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rut/futures"),
        )
        .expect("the async pair walks")
        .pkgs()
        .iter()
        .cloned(),
    );
    let mut deps: Vec<&str> = vec!["futures", "ink"];
    deps.extend(extra_pkgs.iter().map(|p| p.name()));
    pkgs.extend(extra_pkgs.iter().cloned());
    // the root DECLARES its uses structurally (the async pair + the
    // ink world it logs through + any extra dep packages)
    pkgs.push(
        rut_driver::Pkg::builder("app", src)
            .manifest(rut_driver::Manifest::lib("app", &deps))
            .build(),
    );
    let expected = pkgs
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p))
        .build()
        .expected_host_fns();
    let compiled = rut_driver::Session::builder()
        .bundle(
            pkgs.iter()
                .cloned()
                .fold(rut_driver::Bundle::builder().root("app"), |b, p| b.pkg(p))
                .build(),
        )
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
    let ctx = pkgs
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p))
        .build()
        .host_pkg_ctx();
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

// ---- select2 ----

#[test]
fn select2_answers_the_first_ready() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, sleep, select2, Either2 } from "futures";

async function slow(log: opaque) -> str {
    await sleep(500);
    return "slow";
}

async function quick(log: opaque) -> str {
    await sleep(5);
    return "quick";
}

async function raced(log: opaque) -> nil {
    let winner = await select2(slow(log), quick(log));
    if (winner.is_a()) {
        logger_log(log, 2, f"slow: {winner.a_value()}");
    } else {
        logger_log(log, 2, f"quick: {winner.b_value()}");
    }
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(raced(log));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 100);
    assert_eq!(*sink.borrow(), vec!["quick: quick"]);
    // the race answered at the winner's deadline; the loser's far timer
    // drains afterwards, so the clock ends at the loser's deadline
    assert_eq!(vm.now_ms(), 500);
}

#[test]
fn select2_types_the_two_sides_distinctly() {
    // `select2<str, nil>`: the timeout side answers nil — the winner's
    // type is the fn signature's Either2<T, U>, no casts anywhere.
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, sleep, select2, Either2 } from "futures";

async function fetch(log: opaque) -> str {
    await sleep(500);
    return "payload";
}

async function fetch_or_timeout(log: opaque) -> nil {
    let winner = await select2(fetch(log), sleep(50));
    if (winner.is_a()) {
        logger_log(log, 2, f"got {winner.a_value()}");
    } else {
        logger_log(log, 2, "timeout");
    }
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(fetch_or_timeout(log));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 100);
    assert_eq!(*sink.borrow(), vec!["timeout"]);
}

#[test]
fn select2_cancels_the_loser_through_its_drop_path() {
    // the loser's frame is cancelled at its checkpoint: its locals
    // release in reverse binding order, the Disposal hook fires, and
    // the loser's continuation NEVER runs.
    let src = r#"
import { DisposalContext } from "builtin";
import { Logger } from "ink";
import { create_logger, logger_log } from "ink";
import { launch_future, sleep, select2, Either2 } from "futures";

struct Tracked {
    n: i32 = 0;

    [disposal] function dispose_tracked(self, cx: DisposalContext) {
        Logger::new("t").info(f"gone {self.n}");
    }
}

async function loser(log: opaque, n: i32) -> nil {
    let t = Tracked { n: n };
    await sleep(60_000);
    logger_log(log, 2, "loser finished");   // must never run
}

async function winner(log: opaque) -> nil {
    await sleep(5);
    logger_log(log, 2, "won");
}

async function raced(log: opaque) -> nil {
    let w = await select2(loser(log, 7), winner(log));
    logger_log(log, 2, "raced done");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(raced(log));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 100);
    // the loser's drop fires (its cancelled probe runs the Disposal
    // hook), the race continues, and the loser's own continuation is
    // never reached. The drop's position relative to the continuation
    // is queue timing, not a law — presence is.
    let lines = sink.borrow().clone();
    assert!(lines.contains(&"gone 7".to_string()), "lines: {lines:?}");
    assert!(lines.contains(&"won".to_string()), "lines: {lines:?}");
    assert!(
        lines.contains(&"raced done".to_string()),
        "lines: {lines:?}"
    );
    assert!(
        !lines.contains(&"loser finished".to_string()),
        "lines: {lines:?}"
    );
}

// ---- select2 composition (the chained/crossed key law) ----

#[test]
fn select2_over_select2_composes_the_composite() {
    // the nested race: the outer child IS a select frame, so the key
    // derivation chains — the compiler keys the outer frame on the
    // child select frame's ANSWER lane (`Either2<str, u32>` sealed by
    // the inner wrapper's own instantiation) and the engine re-derives
    // the same composite off the inner frame's answer-lane type at
    // runtime. Distinct answer types on every lane pin the whole
    // spelling: `Either2<Either2<str, u32>, nil>`.
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, sleep, select2, Either2 } from "futures";

async function slow(log: opaque) -> str {
    await sleep(50);
    return "a";
}

async function quick(log: opaque) -> u32 {
    await sleep(10);
    return 7;
}

async function far(log: opaque) -> nil {
    await sleep(500);
}

async function raced(log: opaque) -> nil {
    let w = await select2(select2(slow(log), quick(log)), far(log));
    if (w.is_a()) {
        let inner = w.a_value();
        if (inner.is_a()) {
            let v = inner.a_value();
            logger_log(log, 2, f"a {v}");
        } else {
            let v = inner.b_value();
            logger_log(log, 2, f"b {v}");
        }
    } else {
        logger_log(log, 2, "outer-b");
    }
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(raced(log));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 100);
    // the inner race answers b (u32) first; the outer reads the inner
    // select frame as ITS a-side. Both loser timers drain afterwards,
    // so the clock ends at the far loser's deadline.
    assert_eq!(*sink.borrow(), vec!["b 7"]);
    assert_eq!(vm.now_ms(), 500);
}

#[test]
fn select2_races_a_dep_unit_future() {
    // the crossed race: the child future is woven from ANOTHER unit
    // (the dep's own `#frame@dep_fetch` driven half), so the compile
    // key (the app's `sealed_answer_ty` on the imported call's sealed
    // future) and the engine key (the woven frame's answer lane read
    // at mint time) must agree ACROSS units for the composite frame
    // the compiler minted to be the one `find_ty` finds.
    const DEP: &str = r#"
import { sleep } from "futures";

export async function dep_fetch() -> str {
    await sleep(5);
    return "payload";
}
"#;
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, sleep, select2, Either2 } from "futures";
import { dep_fetch } from "lib";

async function raced(log: opaque) -> nil {
    let w = await select2(dep_fetch(), sleep(50));
    if (w.is_a()) {
        let v = w.a_value();
        logger_log(log, 2, f"dep {v}");
    } else {
        logger_log(log, 2, "timeout");
    }
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(raced(log));
}
"#;
    let dep = rut_driver::Pkg::builder("lib", DEP)
        .manifest(rut_driver::Manifest::lib("lib", &["futures"]))
        .build();
    let (mut vm, sink) = setup_with(src, &[dep]);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 100);
    // the dep future wins at its own await; the timeout side loses and
    // its timer drains afterwards.
    assert_eq!(*sink.borrow(), vec!["dep payload"]);
    assert_eq!(vm.now_ms(), 50);
}

// ---- select_all ----

#[test]
fn select_all_answers_the_winner_index_and_value() {
    let src = r#"
import { Future, DisposalContext } from "builtin";
import { Logger } from "ink";
import { create_logger, logger_log } from "ink";
import { launch_future, sleep, select_all } from "futures";

struct Tracked {
    tag: str;

    [disposal] function dispose_tracked(self, cx: DisposalContext) {
        Logger::new("t").info(f"cancelled {self.tag}");
    }
}

async function worker(log: opaque, ms: u32, tag: str) -> str {
    let t = Tracked { tag: tag };
    await sleep(ms);
    return tag;
}

async function raced(log: opaque) -> nil {
    let workers: [Future<str>] = [worker(log, 300, "a"), worker(log, 10, "b"), worker(log, 200, "c")];
    let (i, v) = await select_all(workers);
    logger_log(log, 2, f"winner {i}:{v}");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(raced(log));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 100);
    // the winner's index is 1 (worker "b") and its value rides the
    // tuple; the two losers' drop paths fire. The cancel order relative
    // to the woken continuation is queue timing, not a law.
    let lines = sink.borrow().clone();
    assert!(
        lines.contains(&"winner 1:b".to_string()),
        "lines: {lines:?}"
    );
    assert!(
        lines.contains(&"cancelled a".to_string()),
        "lines: {lines:?}"
    );
    assert!(
        lines.contains(&"cancelled c".to_string()),
        "lines: {lines:?}"
    );
}

// ---- the completer ----

#[test]
fn completer_resolves_a_parked_awaiter() {
    // the manual mint: the awaiter parks on the cold future; the
    // resolution right settles it from "callback" side; stability on a
    // second resolve (false — already retired).
    let src = r#"
import { Future } from "builtin";
import { create_logger, logger_log } from "ink";
import { launch_future, sleep, completer, Completer } from "futures";

async function waiter(log: opaque, f: Future<str>) -> nil {
    let v = await f;
    logger_log(log, 2, f"got {v}");
}

async function settle_later(log: opaque, done: Completer<str>) -> nil {
    await sleep(10);
    let first = done.resolve("settled");
    let second = done.resolve("again");
    logger_log(log, 2, f"resolve {first} then {second}");
}

offer function main() -> nil {
    let log = create_logger("t");
    let (f, done) = completer<str>();
    launch_future(waiter(log, f));
    launch_future(settle_later(log, done));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 100);
    assert_eq!(
        *sink.borrow(),
        vec!["resolve true then false", "got settled"]
    );
}

#[test]
fn completer_answers_before_the_await() {
    // already-done at the probe: the await falls straight through
    let src = r#"
import { Future } from "builtin";
import { create_logger, logger_log } from "ink";
import { launch_future, completer, Completer } from "futures";

async function waiter(log: opaque, f: Future<u32>, done: Completer<u32>) -> nil {
    done.resolve(41);
    let v = await f;
    logger_log(log, 2, f"answer {v}");
}

offer function main() -> nil {
    let log = create_logger("t");
    let (f, done) = completer<u32>();
    launch_future(waiter(log, f, done));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 100);
    assert_eq!(*sink.borrow(), vec!["answer 41"]);
}

#[test]
fn completer_feeds_a_select_race() {
    // the callback→async composition: a PLAIN fn returning a Future
    // (no async block), raced against a sleep through select2.
    let src = r#"
import { Future } from "builtin";
import { create_logger, logger_log } from "ink";
import { launch_future, sleep, select2, completer, Completer, Either2 } from "futures";

// the callback side: settle the future when the "response" arrives
function fake_fetch(tag: str) -> Future<str> {
    let (f, done) = completer<str>();
    launch_future(settle_later(done, tag));
    return f;
}

async function settle_later(done: Completer<str>, tag: str) -> nil {
    await sleep(10);
    done.resolve(tag);
}

async function fetch_or_timeout(log: opaque) -> nil {
    let winner = await select2(fake_fetch("payload"), sleep(5_000));
    if (winner.is_a()) {
        logger_log(log, 2, f"got {winner.a_value()}");
    } else {
        logger_log(log, 2, "timeout");
    }
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(fetch_or_timeout(log));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 100);
    assert_eq!(*sink.borrow(), vec!["got payload"]);
}

// ---- the async-row registry's producer half ----

#[test]
fn the_drain_records_the_minted_rows() {
    // the registry law's producer half, verified on a real compile+link:
    // the linked program carries one row per minted weave — the sleep
    // lane, the select2 race, the completer — keyed by (kind, answer
    // types), the ids the engine side looks the family up by instead of
    // re-deriving a name.
    let src = r#"
import { Future } from "builtin";
import { launch_future, sleep, select2, Either2, completer, Completer } from "futures";

async function raced() -> nil {
    let w = await select2(sleep(5), sleep(50));
    let _ = w.is_a();
}

async function waiter(f: Future<str>, done: Completer<str>) -> nil {
    done.resolve("x");
    let v = await f;
    let _ = v;
}

offer function main() -> nil {
    launch_future(raced());
    let (f, done) = completer<str>();
    launch_future(waiter(f, done));
}
"#;
    let (vm, _sink) = setup(src);
    let prog = &vm.program();
    let nil = rut_ir::types::TY_NIL;
    let str_ty = rut_ir::types::TY_STR;
    let sleep_row = prog
        .async_row(rut_ir::program::AsyncKind::Sleep, &[])
        .expect("the sleep lane's row")
        .clone();
    let sel_row = prog
        .async_row(rut_ir::program::AsyncKind::Select2, &[nil, nil])
        .expect("the select2 row over the two sleep answers")
        .clone();
    let comp_row = prog
        .async_row(rut_ir::program::AsyncKind::Completer, &[str_ty])
        .expect("the completer row over str")
        .clone();
    // the rows answer the frame lanes as ids — the mechanical field
    // read `answer_ty_of` performs engine-side: the state lane IS the
    // row's checkpoint (an enum row), the Future struct is its own row,
    // and the frame's yield slot drained into the drive table
    let state_of = |row: &rut_ir::program::AsyncRow| -> rut_ir::types::TypeId {
        match prog.types.kind(row.frame_ty) {
            rut_ir::types::TyKind::AsyncFrame { fields, .. } => {
                fields[rut_ir::async_frame::STATE_FIELD as usize].ty
            }
            other => panic!("the row's frame is not an AsyncFrame: {other:?}"),
        }
    };
    for row in [sleep_row, sel_row, comp_row] {
        assert_eq!(
            state_of(&row),
            row.ckpt_ty,
            "the state lane is the row's checkpoint"
        );
        assert!(
            matches!(
                prog.types.kind(row.ckpt_ty),
                rut_ir::types::TyKind::Enum { .. }
            ),
            "the checkpoint is an enum row"
        );
        assert!(
            row.fut_ty != row.frame_ty && row.fut_ty != row.ckpt_ty,
            "the Future struct is its own row"
        );
        assert!(
            prog.yield_slot[row.frame_ty.as_bits() as usize].is_some(),
            "the frame's yield slot drained"
        );
        // the rows name LIVE ids: a minted Future<answer> row is an
        // instantiation and its id is final at the mint. The id the
        // compiled wrapper's `downcast<Future<..>>` compares against
        // rides the `Holds` op's `ty` — it must be the row's `fut_ty`,
        // or the engine mints a cell whose id the question never
        // answers (F6's NilDeref).
        assert!(
            prog.funcs.iter().any(|f| {
                f.code
                    .iter()
                    .any(|op| matches!(op, rut_ir::ops::Op::Holds { ty, .. } if *ty == row.fut_ty))
            }),
            "the wrapper's downcast names the row's fut_ty: {row:?}"
        );
    }
    // the recorded slot aims at the vtable: a recorded slot indexes a
    // fill on its frame's row (the fill's law — the rows with no fill
    // at all are engine-internal frames no dispatch reads)
    for (t, slot) in prog.yield_slot.iter().enumerate() {
        let Some(s) = slot else { continue };
        let ty = rut_ir::TypeId::from_bits(t as u32);
        let fills: Vec<usize> = prog
            .vtables
            .get(ty.as_bits() as usize)
            .map(|r| {
                r.iter()
                    .enumerate()
                    .filter_map(|(i, f)| f.is_some().then_some(i))
                    .collect()
            })
            .unwrap_or_default();
        assert!(
            fills.is_empty() || fills.contains(&(*s as usize)),
            "{} records slot {s}, its fills are at {fills:?}",
            prog.type_name(ty)
        );
    }
}
