//! Re-entrant `vm.call`: a host fn holds `&mut Vm` and may
//! call back into rut while the outer frame is mid-op. The nested call
//! runs stacked directly above the crossing's host frame under the same
//! budget; a trap unwinds only the nested frames, so the outer run stays
//! resumable whether the callee returns or traps. This is what makes the
//! borrow guard load-bearing: a host `with_mut` held across a
//! nested call blocks any other host borrow of the same box, even one
//! taken from rut code that the nested call runs.

use std::cell::Cell;
use std::rc::Rc;

use rut_vm::interp::Vm;
use rut_vm::{Opaque, OpaqueRef, Trap, TrapKind};

const SRC: &str = r#"
import { boost, borrow_conflict, borrow_read, borrow_try, catch_boom, count_spin, grind, hop_host, host_boom, resume_probe, trace_hop, widget_new } from "re";
import { DisposalContext, StackTrace, panic } from "builtin";
import { reflect } from "builtin";

// plain rut math the host calls back into
offer function inner(x: i64) -> i64 {
    return x + 1;
}

// host function nested-calls `inner`; the outer frame's local `x` must survive
// the round trip untouched
offer function outer(x: i64) -> i64 {
    let y = boost(x);
    return y * 2 + x;
}

// called from INSIDE a host `with_mut` — its `borrow_try` must see the
// guard and fail
offer function poke(b: opaque) -> i64 {
    return borrow_try(b);
}

offer function outer_borrow(b: opaque) -> i64 {
    let r = borrow_conflict(b);
    return r + borrow_read(b);
}

offer function new_widget() -> opaque {
    return widget_new();
}

offer function boom(i: i64) -> i64 {
    let xs: [i32] = [];
    return xs[i as i32] as i64;
}

offer function trigger_boom(i: i64) -> i64 {
    return host_boom(i);
}

offer function spin(n: i64) -> i64 {
    let s = 0i64;
    for (let i = 0i64; i < n; i += 1) {
        s += i;
    }
    return s;
}

offer function grind_caller(n: i64) -> i64 {
    return grind(n);
}

offer function watchdog(n: i64) -> i64 {
    return count_spin(n);
}

// the host row reached through a function VALUE (Op::CallFn)
offer function watchdog_value(n: i64) -> i64 {
    let f = count_spin;
    return f(n);
}

// ---- disposal: a dispose body that traps, two ways ----

struct Bomb {
    tag: str;
    [disposal] function blow(self, cx: DisposalContext) {
        panic(f"dispose blew tag={self.tag}");
    }
}

struct Grind {
    [disposal] function spin_out(self, cx: DisposalContext) {
        let acc = 0i64;
        for (let i = 0i64; i < 60000; i += 1) {
            acc += i;
        }
    }
}

offer function dispose_trap() -> i64 {
    let b = Bomb { tag: "boom" };
    return 0;
}

offer function dispose_fuel_trap() -> i64 {
    let g = Grind { };
    return 0;
}

// ---- the reflect-dispatch hop: a dispatched static whose body
// host-calls back into rut (a root run nested inside the dispatch) ----

export interface Kick { function go(n: i64) -> i64; }

export struct Kicker implement Kick {
    public function new() -> Kicker { return Kicker { }; }
    public function go(n: i64) -> i64 { return hop_host(n); }
}

offer function dispatch_caller() -> i64 {
    let v = reflect::Value::of<Kicker>(Kicker::new());
    let d = v.ty().dispatch(reflect::type_of<Kick>(), 0, [reflect::Value::of<i64>(20)])!;
    return d.get<i64>()!;
}
"#;

/// `n` filler statements — the checker inliner declines bodies over 24
/// top-level statements, so a padded fn stays a REAL frame (the driver's
/// stack_trace pins ride the same trick).
fn pad(n: usize) -> String {
    (0..n)
        .map(|i| format!("    let p{i} = {i} as i64;\n"))
        .collect()
}

/// The padded bodies the frame pins need, appended to [`SRC`]. They sit
/// here (not in the const) so `pad` can build them; `pos_of` reads the
/// composed text, so their layout stays free.
fn src() -> String {
    let mut s = String::from(SRC);
    // the one-stack trace pin: trace_outer -> trace_hop (HOST) -> trace_inner
    s.push_str("offer function trace_inner() -> str {\n");
    s.push_str(&pad(25));
    s.push_str("    let t = StackTrace::capture();\n");
    s.push_str(
        "    return f\"{t.len()}|{t.name(0)}|{t.name(1)}|{t.name(2)}|{t.line(1)}|{t.col(1)}#{t.render()}\";\n",
    );
    s.push_str("}\n");
    s.push_str("offer function trace_outer() -> str {\n");
    s.push_str(&pad(25));
    s.push_str("    return trace_hop();\n");
    s.push_str("}\n");
    // the leak pin: a nested call that allocates ref locals, then traps
    s.push_str("offer function leaky_boom() -> i64 {\n");
    s.push_str(&pad(25));
    s.push_str("    let s = f\"leaky n={p24}\";\n");
    s.push_str("    let xs: [i64] = [];\n");
    s.push_str("    xs.push(p24);\n");
    s.push_str("    panic(\"boom\");\n");
    s.push_str("    return 0;\n");
    s.push_str("}\n");
    s.push_str("offer function catch_caller() -> i64 {\n    return catch_boom();\n}\n");
    // the abandoned-park pin: ref locals live, then the budget dies
    s.push_str("offer function park_leaky(n: i64) -> i64 {\n");
    s.push_str(&pad(25));
    s.push_str("    let s = f\"parked n={n}\";\n");
    s.push_str("    let xs: [i64] = [];\n");
    s.push_str("    xs.push(n);\n");
    s.push_str("    let acc = 0i64;\n");
    s.push_str("    for (let i = 0i64; i < n; i += 1) {\n        acc += i;\n    }\n");
    s.push_str("    return acc;\n");
    s.push_str("}\n");
    // the mid-crossing resume refusal: the outer rut frame survives it
    s.push_str("offer function resume_caller() -> i64 {\n");
    s.push_str(&pad(25));
    s.push_str("    return resume_probe();\n");
    s.push_str("}\n");
    s
}

/// The 1-based (line, col) of a needle's first byte in `src` — the
/// position the compiler bakes for a call op (the callee ident starts
/// the call's span). ASCII-only fixture, so bytes are columns.
fn pos_of(src: &str, needle: &str) -> (u32, u32) {
    let at = src
        .find(needle)
        .expect("needle present in the fixture source");
    let line = src[..at].matches('\n').count() as u32 + 1;
    let line_start = src[..at].rfind('\n').map_or(0, |i| i + 1);
    let col = (at - line_start) as u32 + 1;
    (line, col)
}

struct Widget {
    n: i64,
}

fn session(fuel: Option<u64>, invocations: &Rc<Cell<u32>>) -> rut_vm::interp::Vm {
    let mut program = rut_driver::Bundle::builder();
    // `re` — this test's own host pkg, declared in tests/data/re
    let re = rut_native::dir_pkgs(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/re"),
    )
    .expect("mount re");
    for p in re.pkgs() {
        program = program.pkg(p.clone());
    }
    program = program.pkg(
        rut_driver::Pkg::builder("app_re", &src())
            // reflect rides this fixture too: the dispatch pin dispatches
            // through `builtin::reflect`'s `reflect::Value`
            .manifest(rut_driver::Manifest {
                builtin: rut_driver::Builtin { reflect: true },
                ..rut_driver::Manifest::lib("app_re", &["re"])
            })
            .build(),
    );
    let program = program.root("app_re").build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .unwrap();
    assert!(
        compiled.graph.diags.is_empty(),
        "{}",
        compiled
            .graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let plan = compiled.host_plan().clone();
    let prog = compiled.graph.program.expect("compile");
    let limits = rut_vm::interp::Limits {
        fuel,
        heap_limit_bytes: Some(4 * 1024 * 1024),
    };
    // bindings BEFORE the Vm: install + contract + boot
    let mut hosts = rut_vm::interp::HostRegistry::new();
    install(&mut hosts, &plan, invocations);
    plan.install_engine(&mut hosts);
    hosts.verify_against(&plan.expected()); // tests/data/re/src/index.rut ↔ the bodies

    rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .unwrap()
}

fn rid(plan: &rut_driver::HostPlan, leaf: &str) -> rut_ir::program::HostBindingId {
    plan.binding_id("re", "index.rut", leaf)
        .expect("the re row is declared")
}

fn install(
    hosts: &mut rut_vm::interp::HostRegistry,
    plan: &rut_driver::HostPlan,
    invocations: &Rc<Cell<u32>>,
) {
    let invocations = invocations.clone();
    rut_vm::register!(hosts, rid(plan, "widget_new"), () -> OpaqueRef, |vm: &mut Vm| -> Result<OpaqueRef, Trap> {
        let b = Opaque::alloc(vm, Widget { n: 0 })?;
        Ok(b.handle().clone())
    });
    rut_vm::register!(hosts, rid(plan, "boost"), (i64,) -> i64, |vm: &mut Vm, x: i64| -> Result<i64, Trap> {
        let y: i64 = vm.call("inner", (x,))?;
        Ok(y + 1)
    });
    rut_vm::register!(hosts, rid(plan, "borrow_try"), (Opaque<Widget>,) -> i64, |_vm: &mut Vm, b: Opaque<Widget>| b.with(|w| w.n));
    rut_vm::register!(hosts, rid(plan, "borrow_read"), (Opaque<Widget>,) -> i64, |_vm: &mut Vm, b: Opaque<Widget>| b.with(|w| w.n));
    rut_vm::register!(hosts, rid(plan, "borrow_conflict"), (Opaque<Widget>,) -> i64, |vm: &mut Vm, b: Opaque<Widget>| -> Result<i64, Trap> {
        // hold the mutable borrow ACROSS a nested vm.call — rut code that
        // runs inside must not be able to borrow the same box
        let r = b.with_mut(vm, |vm, w| {
            w.n += 1;
            vm.call::<_, i64>("poke", (b.handle().clone(),))
        });
        match r {
            // poke ran without touching the box (not this program's shape)
            Ok(Ok(v)) => Ok(v),
            // poke trapped on the guard — caught here, the outer rut frame
            // keeps going (marker -100)
            Ok(Err(_t)) => Ok(-100),
            // the with_mut itself failed
            Err(t) => Err(t),
        }
    });
    rut_vm::register!(hosts, rid(plan, "host_boom"), (i64,) -> i64, |vm: &mut Vm, i: i64| vm.call::<_, i64>("boom", (i,)));
    rut_vm::register!(hosts, rid(plan, "grind"), (i64,) -> i64, |vm: &mut Vm, n: i64| -> Result<i64, Trap> {
        // the catch-and-refuel pattern for nested budget traps: the host
        // owns the retry, the outer frame never sees the trap
        match vm.call::<_, i64>("spin", (n,)) {
            Ok(v) => Ok(v),
            Err(t) if t.kind == TrapKind::OutOfFuel => {
                vm.add_fuel(2_000_000);
                vm.call::<_, i64>("spin", (n,))
            }
            Err(t) => Err(t),
        }
    });
    rut_vm::register!(hosts, rid(plan, "count_spin"), (i64,) -> i64, move |vm: &mut Vm, n: i64| -> Result<i64, Trap> {
        invocations.set(invocations.get() + 1);
        vm.call::<_, i64>("spin", (n,))
    });
    // the trace hop: a rut run stacked above THIS crossing captures, so
    // the walk is trace_inner -> this crossing -> trace_outer
    rut_vm::register!(hosts, rid(plan, "trace_hop"), () -> String, |vm: &mut Vm| -> Result<String, Trap> {
        vm.call::<_, String>("trace_inner", ())
    });
    // the reflect-dispatch hop: a dispatched body recalls the host, which
    // re-enters rut — a nested root run inside the dispatch's own
    rut_vm::register!(hosts, rid(plan, "hop_host"), (i64,) -> i64, |vm: &mut Vm, n: i64| -> Result<i64, Trap> {
        vm.call::<_, i64>("inner", (n,))
    });
    // the leak probe: the host CATCHES the nested trap (its frames already
    // unwound) and answers a marker, so the outer run never sees it
    rut_vm::register!(hosts, rid(plan, "catch_boom"), () -> i64, |vm: &mut Vm| -> Result<i64, Trap> {
        match vm.call::<_, i64>("leaky_boom", ()) {
            Ok(v) => Ok(v),
            Err(_t) => Ok(-1000),
        }
    });
    // the mid-crossing refusal: the machine is RUNNING inside a host body,
    // so resume has nothing to park-resume — and refuses without touching
    // the standing frames
    rut_vm::register!(hosts, rid(plan, "resume_probe"), () -> i64, |vm: &mut Vm| -> Result<i64, Trap> {
        assert!(!vm.is_parked(), "a host body runs; it does not park");
        let err = vm.resume::<i64>().unwrap_err();
        assert_eq!(err.kind, TrapKind::Invalid, "{}", err.msg);
        assert!(err.msg.contains("nothing to resume"), "{}", err.msg);
        // the refusal left the machine intact: the nested call completes
        let v: i64 = vm.call("inner", (40,))?;
        Ok(v + 2)
    });
}

#[test]
fn nested_call_returns_and_outer_locals_survive() {
    let invocations = Rc::new(Cell::new(0));
    let mut vm = session(Some(1_000_000), &invocations);

    // boost nested-calls inner(x)=x+1 and adds 1; outer computes y*2+x
    // with its OWN x — 7*2+5
    assert_eq!(vm.call::<_, i64>("outer", (5,)).unwrap(), 19);
}

#[test]
fn borrow_guard_blocks_rut_running_inside_with_mut() {
    let invocations = Rc::new(Cell::new(0));
    let mut vm = session(Some(1_000_000), &invocations);

    let b: OpaqueRef = vm.call("new_widget", ()).unwrap();
    // borrow_conflict: with_mut(+1) -> nested `poke` -> borrow_try's
    // `with` fails on the guard (-100 marker) and the mutation stands (n=1)
    assert_eq!(vm.call::<_, i64>("outer_borrow", (b,)).unwrap(), -99);
}

#[test]
fn nested_trap_propagates_and_vm_stays_usable() {
    let invocations = Rc::new(Cell::new(0));
    let mut vm = session(Some(1_000_000), &invocations);

    // boom index-OOBs inside the nested call; the trap unwinds the nested
    // frame only and surfaces at the embedder with its kind intact
    let err = vm.call::<_, i64>("trigger_boom", (0,)).unwrap_err();
    assert_eq!(err.kind, TrapKind::IndexOutOfBounds, "got: {}", err.msg);
    // the parked outer frame does not block later calls — a fresh entry
    // nests over it cleanly
    assert_eq!(vm.call::<_, i64>("inner", (41,)).unwrap(), 42);
}

#[test]
fn nested_budget_trap_catch_add_fuel_retry() {
    let invocations = Rc::new(Cell::new(0));
    // spin(60_000) needs far more than 30k fuel; grind catches the
    // nested OutOfFuel, refuels, and retries — the outer frame never
    // learns the budget tripped
    let mut vm = session(Some(30_000), &invocations);

    let n = 60_000i64;
    let want = n * (n - 1) / 2;
    assert_eq!(vm.call::<_, i64>("grind_caller", (n,)).unwrap(), want);
}

#[test]
fn resume_reruns_the_host_op_after_propagated_out_of_fuel() {
    let invocations = Rc::new(Cell::new(0));
    // the nested OutOfFuel propagates past count_spin to the embedder;
    // the vm parks AT the host op, so resume() re-runs count_spin (its
    // invocation count proves the re-run) rather than skipping the call
    let mut vm = session(Some(20_000), &invocations);

    let n = 50_000i64;
    let want = n * (n - 1) / 2;
    let err = vm.call::<_, i64>("watchdog", (n,)).unwrap_err();
    assert_eq!(err.kind, TrapKind::OutOfFuel);
    assert_eq!(invocations.get(), 1);
    vm.add_fuel(2_000_000);
    assert_eq!(vm.resume::<i64>().unwrap(), want);
    assert_eq!(invocations.get(), 2);
}

#[test]
fn a_host_function_value_traps_and_resumes_through_callfn() {
    let invocations = Rc::new(Cell::new(0));
    // the host function value is called through Op::CallFn: the trap
    // pins the pc AT the op, and resume() re-runs the host crossing
    // rather than skipping it
    let mut vm = session(Some(20_000), &invocations);

    let n = 50_000i64;
    let want = n * (n - 1) / 2;
    let err = vm.call::<_, i64>("watchdog_value", (n,)).unwrap_err();
    assert_eq!(err.kind, TrapKind::OutOfFuel);
    assert_eq!(invocations.get(), 1);
    vm.add_fuel(2_000_000);
    assert_eq!(vm.resume::<i64>().unwrap(), want);
    assert_eq!(invocations.get(), 2);
}

// ---- the one-stack law's pins ----

/// The capture walks the ONE unified stack across a host crossing:
/// trace_outer calls the host `trace_hop`, whose body re-enters rut at
/// the padded `trace_inner`, which captures — the walk reads
/// trace_inner -> the crossing (its registration name, no position) ->
/// trace_outer, with the positions proving the pcs sit AT the ops (not
/// off by one below the `Frame::Host`).
#[test]
fn host_crossings_appear_in_captured_stack_traces() {
    let invocations = Rc::new(Cell::new(0));
    let mut vm = session(Some(2_000_000), &invocations);
    let src_text = src();

    let report = vm.call::<_, String>("trace_outer", ()).unwrap();
    let (fields, render) = report.split_once('#').expect("the report shape");
    // len/name/line/col reads straight off the captured trace: frame 1
    // is the HOST crossing — its registration name, position (0, 0)
    assert_eq!(
        fields, "3|trace_inner|re:trace_hop|trace_outer|0|0",
        "the trace reads: {fields}"
    );
    // render(): one line per frame, innermost first
    let lines: Vec<&str> = render.lines().collect();
    assert_eq!(lines.len(), 3, "three frames rendered: {render}");
    let (cl, cc) = pos_of(&src_text, "StackTrace::capture()");
    assert_eq!(
        lines[0],
        format!("at trace_inner (app_re:{cl}:{cc})"),
        "{render}"
    );
    assert_eq!(lines[1], "at re:trace_hop (<host>)", "{render}");
    // trace_outer's pc stayed AT its host call op for the crossing's
    // whole duration: the render answers the exact call site
    let (hl, hc) = pos_of(&src_text, "trace_hop();");
    assert_eq!(
        lines[2],
        format!("at trace_outer (app_re:{hl}:{hc})"),
        "{render}"
    );
}

/// `is_parked` tells the truth across a top-level fuel park: a fresh
/// machine is not parked, the OutOfFuel park keeps its frame, and the
/// successful resume empties the stack again.
#[test]
fn is_parked_tracks_a_top_level_fuel_park_and_its_resume() {
    let invocations = Rc::new(Cell::new(0));
    let mut vm = session(Some(20_000), &invocations);
    assert!(!vm.is_parked(), "a fresh machine holds no frames");

    let n = 50_000i64;
    let want = n * (n - 1) / 2;
    let err = vm.call::<_, i64>("watchdog", (n,)).unwrap_err();
    assert_eq!(err.kind, TrapKind::OutOfFuel);
    assert!(vm.is_parked(), "a fuel-parked run keeps its frame");

    vm.add_fuel(2_000_000);
    assert_eq!(vm.resume::<i64>().unwrap(), want);
    assert!(
        !vm.is_parked(),
        "the resumed run completed — no frames left"
    );
}

/// A fatal (non-fuel) top-level trap unwinds the whole stack — nothing
/// stays parked — and `resume` afterwards is the loud refusal.
#[test]
fn a_fatal_trap_unparks_and_resume_refuses() {
    let invocations = Rc::new(Cell::new(0));
    let mut vm = session(Some(1_000_000), &invocations);

    let err = vm.call::<_, i64>("trigger_boom", (0,)).unwrap_err();
    assert_eq!(err.kind, TrapKind::IndexOutOfBounds, "{}", err.msg);
    assert!(!vm.is_parked(), "a fatal trap unwinds the whole stack");
    let err = vm.resume::<i64>().unwrap_err();
    assert_eq!(err.kind, TrapKind::Invalid, "{}", err.msg);
    assert!(err.msg.contains("nothing to resume"), "{}", err.msg);
}

/// Calling `resume` from INSIDE a host body refuses ("nothing to
/// resume" — the machine is running, not parked) without corrupting the
/// outer rut frame parked at the crossing's host op.
#[test]
fn resume_from_inside_a_host_body_refuses_without_corrupting_the_outer_frame() {
    let invocations = Rc::new(Cell::new(0));
    let mut vm = session(Some(1_000_000), &invocations);

    // resume_probe asserts the refusal in its body and then completes a
    // nested call (inner(40) + 2); the value proves the outer frame's
    // dst took the answer
    assert_eq!(vm.call::<_, i64>("resume_caller", ()).unwrap(), 43);
    assert!(
        !vm.is_parked(),
        "the crossing popped and nothing else remains"
    );
}

/// A nested trap caught by the host body releases the nested frame's
/// ref-typed locals: the unwind already ran inside the nested call, so
/// the heap returns to its baseline once the outer run lands.
#[test]
fn a_caught_nested_trap_releases_the_nested_ref_locals() {
    let invocations = Rc::new(Cell::new(0));
    let mut vm = session(Some(1_000_000), &invocations);
    let baseline = vm.heap_usage();

    // leaky_boom allocates a string and an array, then panics; the host
    // catches the trap and answers the marker
    assert_eq!(
        vm.call::<_, i64>("catch_caller", ()).unwrap(),
        -1000,
        "the host caught the nested trap"
    );
    assert_eq!(
        vm.heap_usage(),
        baseline,
        "the nested frame's ref locals released with the unwind"
    );
}

/// A fresh root call supersedes an abandoned parked stack: the parked
/// frame's ref locals release with the unwind, the new call answers
/// clean, and nothing stays parked.
#[test]
fn a_fresh_call_supersedes_an_abandoned_parked_stack() {
    let invocations = Rc::new(Cell::new(0));
    // park_leaky allocates its ref locals long before the loop burns the
    // budget, so the abandoned frame parks holding live references
    let mut vm = session(Some(1_000), &invocations);
    let baseline = vm.heap_usage();

    let err = vm.call::<_, i64>("park_leaky", (60_000,)).unwrap_err();
    assert_eq!(err.kind, TrapKind::OutOfFuel);
    assert!(vm.is_parked(), "the abandoned run holds its frame");
    assert!(
        vm.heap_usage() > baseline,
        "the parked frame's ref locals are still live"
    );

    // the fresh call rides the SAME budget: refuel first, then enter —
    // the abandoned frames unwind (their refs release) before it runs
    vm.add_fuel(2_000_000);
    assert_eq!(vm.call::<_, i64>("inner", (41,)).unwrap(), 42);
    assert!(!vm.is_parked(), "the fresh call left nothing on the stack");
    assert_eq!(
        vm.heap_usage(),
        baseline,
        "the abandoned stack's refs released with its unwind"
    );
}

/// A `[disposal]` body that panics unwinds its dispose frame cleanly:
/// the trap surfaces at the embedder (the main call's answer dies with
/// the drain), nothing parks, and `resume` refuses.
#[test]
fn a_panicking_dispose_unwinds_cleanly_and_resume_refuses() {
    let invocations = Rc::new(Cell::new(0));
    let mut vm = session(Some(2_000_000), &invocations);

    // the main call succeeds; the PANIC comes from the drain's dispose
    let err = vm.call::<_, i64>("dispose_trap", ()).unwrap_err();
    assert_eq!(err.kind, TrapKind::Panic, "{}", err.msg);
    assert!(err.msg.contains("dispose blew"), "{}", err.msg);
    assert!(
        !vm.is_parked(),
        "the dispose frame unwound — nothing parked"
    );
    let err = vm.resume::<i64>().unwrap_err();
    assert_eq!(err.kind, TrapKind::Invalid, "{}", err.msg);
    assert!(err.msg.contains("nothing to resume"), "{}", err.msg);
}

/// A `[disposal]` body that runs out of fuel never parks the machine:
/// the dispose frame unwinds like any fatal trap and `resume` refuses.
#[test]
fn an_out_of_fuel_dispose_never_parks_the_machine() {
    let invocations = Rc::new(Cell::new(0));
    // the main call needs only a few ops; the dispose body's 60000-step
    // loop burns whatever is left
    let mut vm = session(Some(1_000), &invocations);

    let err = vm.call::<_, i64>("dispose_fuel_trap", ()).unwrap_err();
    assert_eq!(err.kind, TrapKind::OutOfFuel);
    assert!(!vm.is_parked(), "a dispose frame never parks for resume");
    let err = vm.resume::<i64>().unwrap_err();
    assert_eq!(err.kind, TrapKind::Invalid, "{}", err.msg);
    assert!(err.msg.contains("nothing to resume"), "{}", err.msg);
}

/// The reflect dispatch nests honestly: a dispatched interface static
/// whose body host-calls, and the host re-enters rut — a root run
/// stacked inside the dispatch's own, all completing without a root
/// answer collision.
#[test]
fn reflect_dispatch_nests_a_host_recall_cleanly() {
    let invocations = Rc::new(Cell::new(0));
    let mut vm = session(Some(2_000_000), &invocations);

    // dispatch -> go -> hop_host (host) -> vm.call("inner"): 20 + 1
    assert_eq!(vm.call::<_, i64>("dispatch_caller", ()).unwrap(), 21);
    assert!(!vm.is_parked(), "every nested run unwound back to quiet");
}
