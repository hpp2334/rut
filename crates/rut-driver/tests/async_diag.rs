mod common;
use common::interp::{Limits, Vm};
// the async/await landing: the legality diagnostics. Every pinned
// message is the contract — `await` is legal only inside an async body
// over a `Future<T>`, the receipt is not a Future, and the parked-stack
// law's relaxations (a generic async fn, an async method) compile.

use rut_driver::Pkg;

/// The ink pkg as its crate carries it — the zip's members (the mount
/// reads the declared host rows and the package's committed provider
/// artifacts).
fn ink_pkgs() -> Vec<Pkg> {
    common::zip_pkgs("ink")
}

fn graph_diags(src: &str) -> Vec<rut_driver::Diag> {
    let program = rut_driver::Bundle::builder()
        .pkg(
            rut_driver::Pkg::builder("app", src)
                .manifest(rut_driver::Manifest::lib("app", &[]))
                .build(),
        )
        .root("app")
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .unwrap();
    common::GraphOutput::from_compiled(compiled.clone()).diags
}

fn diags_of(src: &str) -> Vec<String> {
    graph_diags(src).iter().map(|d| d.message.clone()).collect()
}

fn one_diag(src: &str) -> String {
    let d = diags_of(src);
    assert_eq!(d.len(), 1, "expected exactly one diagnostic, got {d:?}");
    d[0].clone()
}

/// The run loop's fixtures for the legal-now pins: a booted VM over the
/// ink logger's recording native and the clock lane.
fn setup(src: &str) -> (Vm, std::rc::Rc<std::cell::RefCell<Vec<String>>>) {
    use std::cell::RefCell;
    use std::rc::Rc;
    let mut pkgs: Vec<Pkg> = ink_pkgs();
    pkgs.push(
        Pkg::builder("app", src)
            .manifest(rut_driver::Manifest::lib("app", &["ink"]))
            .build(),
    );
    let program = pkgs
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder().root("app"), |b, p| b.pkg(p))
        .build();
    let sink = Rc::new(RefCell::new(Vec::<String>::new()));
    let limits = Limits {
        fuel: Some(4_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let vm = common::boot_program(program, limits, Some(sink.clone()));
    (vm, sink)
}

/// The driving loop: drain the tasks, wake the timer futures by
/// advancing the virtual clock — capped, so a stalled loop fails.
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

#[test]
fn await_outside_an_async_fn_diagnoses() {
    let msg = one_diag(
        r#"
import { sleep } from "builtin";

offer function main() -> nil {
    await sleep(5);
}
"#,
    );
    assert!(
        msg.contains("`await` outside an async function"),
        "got: {msg}"
    );
}

#[test]
fn await_on_a_non_future_diagnoses() {
    let msg = one_diag(
        r#"
async function work() -> nil {
    await 7;
}

offer function main() -> nil {
    let _ = work();
}
"#,
    );
    assert!(msg.contains("`await` needs a Future"), "got: {msg}");
    assert!(msg.contains("int32"), "got: {msg}");
}

#[test]
fn await_on_a_user_type_diagnoses() {
    // futures are engine-minted only: awaiting a user struct value
    // diagnoses with the plain not-a-Future verdict. The kind law
    // (a future cell is the engine's own kind, never a record's
    // name) — a user struct is a `Struct`, not a raw frame, so the
    // frame-law message belongs to the engine's own rows alone; no
    // source spelling can reach it (`#` is unspellable)
    let msg = one_diag(
        r#"
struct NotWoven {
    n: int32 = 0;
}

async function work(f: NotWoven) -> nil {
    await f;
}

offer function main() -> nil {
    let _ = work(NotWoven { });
}
"#,
    );
    assert!(
        msg.contains("`await` needs a Future") && msg.contains("`NotWoven` is not one"),
        "got: {msg}"
    );
}

#[test]
fn await_on_the_receipt_diagnoses_with_the_join_law() {
    let msg = one_diag(
        r#"
import { launch_future, LaunchedFutureHandle } from "builtin";

async function work() -> nil { }

async function awaiter(h: LaunchedFutureHandle<nil>) -> nil {
    await h;
}

offer function main() -> nil {
    let _ = awaiter(launch_future(work()));
}
"#,
    );
    assert!(
        msg.contains("cannot `await` a LaunchedFutureHandle")
            && msg.contains("cannot be re-launched"),
        "got: {msg}"
    );
}

#[test]
fn relaunching_the_receipt_is_a_type_error() {
    // ruling 6: `launch_future(launch_future(f))` — the receipt is not
    // a Future; the arrow fails to type, never a runtime check
    let msg = one_diag(
        r#"
import { launch_future } from "builtin";

async function work() -> nil { }

offer function main() -> nil {
    launch_future(launch_future(work()));
}
"#,
    );
    assert!(
        msg.contains("argument 1 is `LaunchedFutureHandle<nil>`")
            && msg.contains("`Future<nil>` expected")
            && msg.contains("not a Future")
            && msg.contains("cannot be re-launched")
            && !msg.contains("cannot infer"),
        "got: {msg}"
    );
}

#[test]
fn discarded_async_call_statement_diagnoses() {
    let msg = one_diag(
        r#"
async function work() -> nil { }

offer function main() -> nil {
    work();
}
"#,
    );
    assert!(msg.contains("discarded"), "got: {msg}");
    assert!(msg.contains("Future<nil>"), "got: {msg}");
    assert!(msg.contains("await"), "got: {msg}");
    assert!(msg.contains("launch_future"), "got: {msg}");
    assert!(msg.contains("let _ ="), "got: {msg}");
}

#[test]
fn discarded_fn_value_statement_diagnoses() {
    let msg = one_diag(
        r#"
async function work() -> nil { }

offer function main() -> nil {
    let f = work;
    f();
}
"#,
    );
    assert!(
        msg.contains("discarded") && msg.contains("Future<nil>"),
        "got: {msg}"
    );
}

#[test]
fn discarded_sleep_and_async_block_statements_diagnose() {
    for src in [
        r#"
import { sleep } from "builtin";

offer function main() -> nil {
    sleep(5);
}
"#,
        r#"
offer function main() -> nil {
    async { };
}
"#,
    ] {
        let msg = one_diag(src);
        assert!(
            msg.contains("discarded") && msg.contains("await") && msg.contains("launch_future"),
            "got: {msg}"
        );
    }
}

#[test]
fn discarded_future_in_statement_block_tail_diagnoses() {
    let msg = one_diag(
        r#"
async function work() -> nil { }

offer function main() -> nil {
    if (true) {
        work()
    }
}
"#,
    );
    assert!(
        msg.contains("discarded") && msg.contains("Future<nil>"),
        "got: {msg}"
    );
}

#[test]
fn discarded_future_in_when_statement_arm_diagnoses() {
    let msg = one_diag(
        r#"
async function work() -> nil { }

offer function main() -> nil {
    when (true) {
        true -> work(),
        else -> nil,
    }
    let x = 0;
}
"#,
    );
    assert!(
        msg.contains("discarded") && msg.contains("Future<nil>"),
        "got: {msg}"
    );
}

#[test]
fn future_discard_controls_are_silent() {
    let srcs = [
        r#"
async function work() -> nil { }

offer function main() -> nil {
    let _ = work();
}
"#,
        r#"
import { launch_future } from "builtin";

async function work() -> nil { }

offer function main() -> nil {
    let f = work();
    launch_future(f);
}
"#,
        r#"
import { launch_future } from "builtin";

async function work() -> nil { }

async function run() -> nil {
    await work();
}

offer function main() -> nil {
    launch_future(run());
}
"#,
        r#"
import { sleep, select2 } from "builtin";

async function work() -> nil { }

offer function main() -> nil {
    let _ = select2(work(), sleep(1));
}
"#,
    ];
    for src in srcs {
        let ds = graph_diags(src);
        assert!(ds.is_empty(), "expected zero diagnostics, got {ds:?}");
    }
}

#[test]
fn returning_a_future_diagnoses_with_the_hint() {
    let msg = one_diag(
        r#"
async function work() -> nil { }

offer function main() -> nil {
    return work();
}
"#,
    );
    assert!(!msg.contains("TypeId("), "got: {msg}");
    assert!(msg.contains("return type mismatch"), "got: {msg}");
    assert!(
        msg.contains(
            "`Future<nil>` is a cold future; `await` it to get `nil`, or `launch_future` it"
        ),
        "got: {msg}"
    );
}

#[test]
fn future_let_initializer_diagnoses_with_the_hint() {
    let msg = one_diag(
        r#"
async function work() -> nil { }

offer function main() -> nil {
    let x: nil = work();
}
"#,
    );
    assert!(
        msg.contains(
            "let `x` is `nil` but the initializer is `Future<nil>` — `Future<nil>` is a cold future; `await` it to get `nil`, or `launch_future` it"
        ),
        "got: {msg}"
    );
}

#[test]
fn mixing_a_future_in_arithmetic_diagnoses_with_the_hint() {
    let msg = one_diag(
        r#"
async function work() -> int32 { return 1; }

offer function main() -> nil {
    let x = 1 + work();
}
"#,
    );
    assert!(msg.contains("operands cannot mix"), "got: {msg}");
    assert!(!msg.contains("equal width"), "got: {msg}");
    assert!(
        msg.contains("await") && msg.contains("launch_future"),
        "got: {msg}"
    );
}

#[test]
fn launch_future_of_a_non_future_is_an_argument_mismatch() {
    let msg = one_diag(
        r#"
import { launch_future } from "builtin";

offer function main() -> nil {
    launch_future(42);
}
"#,
    );
    assert!(msg.contains("argument 1 is `int32`"), "got: {msg}");
    assert!(msg.contains("`Future<..>` expected"), "got: {msg}");
    assert!(!msg.contains("cannot infer"), "got: {msg}");
}

#[test]
fn an_async_fn_parameter_named_cx_is_an_ordinary_value() {
    // law 2: no binding is injected into an async body — `cx` is an
    // ordinary free name, and an async fn parameter may be called `cx`
    let src = r#"
async function work(cx: int32) -> int32 { return cx + 1; }

offer function main() -> nil {
    let _ = work(7);
}
"#;
    let ds = graph_diags(src);
    assert!(
        ds.is_empty(),
        "an async fn parameter named `cx` is an ordinary value: {ds:?}"
    );
}

#[test]
fn an_async_body_has_no_cx_binding() {
    // `cx` is an ordinary free name — inside an async body it resolves
    // like any other unbound identifier, and the miss is the ordinary
    // unknown-name diagnostic, not a coined cx message
    let with_cx = one_diag(
        r#"
async function work() -> nil {
    let x = cx.bogus();
}

offer function main() -> nil {
    let _ = work();
}
"#,
    );
    let with_other = one_diag(
        r#"
async function work() -> nil {
    let x = nosuchname.bogus();
}

offer function main() -> nil {
    let _ = work();
}
"#,
    );
    let cx_named = with_cx.replace("cx", "nosuchname");
    assert_eq!(
        cx_named, with_other,
        "the miss is the ordinary unknown-name diag"
    );
}

#[test]
fn use_builtin_run_context_is_an_unknown_import() {
    // the RunContext type is gone from builtin's surface — the import
    // misses exactly like any other name builtin never declared, and
    // no message is coined for it
    let run_context =
        one_diag("import { RunContext } from \"builtin\";\noffer function main() -> nil { }\n");
    let no_such =
        one_diag("import { ZzNoSuch } from \"builtin\";\noffer function main() -> nil { }\n");
    assert_eq!(
        run_context.replace("RunContext", "ZzNoSuch"),
        no_such,
        "the import miss is the ordinary unknown-import diag"
    );
}

// ---- the parked-stack law's relaxations: a generic async fn and an
// async method compile — dead or called, zero diagnostics ----

#[test]
fn a_generic_async_fn_runs() {
    // a generic async fn is legal now (the parked-stack law): a
    // launched `g::<str>("x")` logs the awaited answer after a sleep
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, sleep } from "builtin";

async function g<T>(x: T) -> T {
    await sleep(5);
    return x;
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(run(log));
}

async function run(log: opaque) -> nil {
    let v = await g::<string>("x");
    logger_log(log, 2, v);
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 200);
    assert_eq!(*sink.borrow(), vec!["x"]);
}

#[test]
fn an_async_method_compiles_dead_or_called() {
    // an async method is an ordinary body now: a dead private member
    // and a dead exported one compile clean (the private member is a
    // dead-code root, the exported one roots beside its struct)
    let srcs = [
        "struct Wob { n: int32 ;\n\n               \x20   async function tick(self) -> nil { }\n               }\n                              offer function main() -> nil { }\n",
        "struct Wob { n: int32 ;\n\n               \x20   public async function tick(self) -> nil { }\n               }\n                              offer function main() -> nil { }\n",
    ];
    for src in srcs {
        let ds = graph_diags(src);
        assert!(ds.is_empty(), "zero diagnostics, got {ds:?}");
    }
}

#[test]
fn nullable_future_answer_does_not_widen_to_non_nullable() {
    let ds = diags_of(
        r#"
import { Future, select_all, completer, Completer, launch_future } from "builtin";

async function drive_plain(f: Future<(uint32, string)>) -> int32 {
    let v = await f;
    return v.1.length();
}

offer function main() -> nil {
    let (fa, da) = completer::<?string>();
    let s = select_all([fa]);
    launch_future(drive_plain(s));
    let ok = da.resolve(nil);
}
"#,
    );
    assert!(
        ds.iter().any(|d| d.contains("`Future<(uint32, ?string)>`")
            && d.contains("`Future<(uint32, string)>` expected")),
        "the nullable element is distinct from the non-nullable one: {ds:?}"
    );
}

/// The positive control: the matching nullable parameter compiles.
#[test]
fn nullable_future_answer_matches_its_own_element() {
    let ds = diags_of(
        r#"
import { Future, select_all, completer, Completer, launch_future } from "builtin";

async function drive_nullable(f: Future<(uint32, ?string)>) -> int32 {
    let v = await f;
    if (v.1 == nil) { return 0; }
    return 1;
}

offer function main() -> nil {
    let (fa, da) = completer::<?string>();
    let s = select_all([fa]);
    launch_future(drive_nullable(s));
    let ok = da.resolve(nil);
}
"#,
    );
    assert!(ds.is_empty(), "matching nullability compiles: {ds:?}");
}

/// A cancelled child never wins a race: `select2(slow_fetch(), sleep(50))`
/// where the slow side's handle is aborted before the race is driven —
/// the sleep side wins with `"timeout"`.
#[test]
fn a_cancelled_child_never_wins_a_race() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future, sleep, select2, Either2, LaunchedFutureHandle } from "builtin";

async function slow_fetch() -> string {
    await sleep(5000);
    return "payload";
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(go(log));
}

async function go(log: opaque) -> nil {
    // abort a side of the race before it is driven, then race it
    // against the sleep: the cancelled side never wins
    let cancelled = slow_fetch();
    let ch: LaunchedFutureHandle<string> = launch_future(cancelled);
    let _ = ch.abort();
    let w = await select2(sleep(50), cancelled);
    // `a` is the race's first side (the sleep): the cancelled child's
    // index never answers
    if (w.is_a()) {
        logger_log(log, 2, "timeout");
    } else {
        logger_log(log, 2, "wrong-winner");
    }
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 200);
    assert_eq!(
        *sink.borrow(),
        vec!["timeout"],
        "the cancelled child never wins: {sink:?}"
    );
}

#[test]
fn when_tail_future_arms_report_per_arm_expected_with_hint() {
    let ds = graph_diags(
        r#"
async function work() -> nil { }

offer function main() -> nil {
    when (true) {
        true -> work(),
        false -> work(),
    }
}
"#,
    );
    let ms: Vec<String> = ds.iter().map(|d| d.message.clone()).collect();
    assert_eq!(ms.len(), 2, "one row per arm, got {ms:?}");
    for m in &ms {
        assert!(
            m.contains("`when` arm is `Future<nil>`, `nil` expected"),
            "got: {m}"
        );
        assert!(
            m.contains(
                "`Future<nil>` is a cold future; `await` it to get `nil`, or `launch_future` it"
            ),
            "got: {m}"
        );
        assert!(!m.contains("arms must agree"), "got: {m}");
    }
}

#[test]
fn when_let_future_arms_report_per_arm_expected_with_hint() {
    let ds = graph_diags(
        r#"
async function work() -> nil { }

offer function main() -> nil {
    let x: nil = when (true) {
        true -> work(),
        false -> work(),
    };
    let _ = x;
}
"#,
    );
    let ms: Vec<String> = ds.iter().map(|d| d.message.clone()).collect();
    assert_eq!(ms.len(), 2, "one row per arm, got {ms:?}");
    for m in &ms {
        assert!(
            m.contains("`when` arm is `Future<nil>`, `nil` expected"),
            "got: {m}"
        );
        assert!(
            m.contains(
                "`Future<nil>` is a cold future; `await` it to get `nil`, or `launch_future` it"
            ),
            "got: {m}"
        );
        assert!(!m.contains("arms must agree"), "got: {m}");
    }
}

#[test]
fn when_statement_future_arms_report_discarded_hint() {
    let ds = graph_diags(
        r#"
async function work() -> nil { }

offer function main() -> nil {
    when (true) {
        true -> work(),
        false -> work(),
    }
    let x = 0;
}
"#,
    );
    let ms: Vec<String> = ds.iter().map(|d| d.message.clone()).collect();
    assert_eq!(ms.len(), 2, "one row per discarded arm, got {ms:?}");
    for m in &ms {
        assert!(m.contains("discarded"), "got: {m}");
        assert!(m.contains("Future<nil>"), "got: {m}");
        assert!(
            m.contains("await") && m.contains("launch_future"),
            "got: {m}"
        );
        assert!(!m.contains("arms must agree"), "got: {m}");
    }
}
