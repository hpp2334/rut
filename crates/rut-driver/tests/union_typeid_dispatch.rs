//! The closed-union dispatch: `is_same_type::<T, <prim>>()` folds at the
//! call site (the static type question answers at compile time), and
//! the if lowerings prune the dead arm of a folded condition, which
//! then neither compiles nor typechecks. The pair IS the closed-union
//! shape — this suite's own pins: a generic body over
//! `T requires float32 | float64` routes per member, and the live arm may
//! name members the dead one could not (a float64-only fn in the float64
//! arm). Literal-true conditions keep today's both-arms compile (the
//! agreement diagnostic stays — see if_expr.rs).

mod common;
use common as rut_vm;
use rut_vm::interp::Vm;

/// one diagnostic, its message
fn one_diag(src: &str) -> String {
    let d = match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", src).build())
        .build()
        .compile()
    {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    };
    let msgs: Vec<String> = d.diags.iter().map(|d| d.message.clone()).collect();
    assert_eq!(
        msgs.len(),
        1,
        "expected exactly one diagnostic, got {msgs:?}"
    );
    msgs[0].clone()
}

/// compile + run `main` returning i32
fn run_main(src: &str) -> i32 {
    let compiled = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", src).build())
        .build()
        .compile()
        .expect("compile");
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .diags
            .is_empty(),
        "diags: {:?}",
        common::GraphOutput::from_compiled(compiled.clone()).diags
    );
    let mut vm = Vm::new_from_compiled(compiled)
        .expect("compiled parts")
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("run")
}

// ---- the fold itself ----

#[test]
fn prim_is_same_type_folds_both_ways() {
    let v = run_main(
        r#"import { is_same_type } from "builtin";

function bit(b: boolean) -> int32 {
    if (b) { return 1; }
    return 0;
}

offer function main() -> int32 {
    bit(is_same_type::<float32, float32>()) * 1000
        + bit(is_same_type::<float32, float64>()) * 100
        + bit(is_same_type::<float64, float64>()) * 10
        + bit(is_same_type::<float64, float32>())
}
"#,
    );
    assert_eq!(v, 1010);
}

#[test]
fn prim_is_same_type_folds_in_a_generic_body() {
    let v = run_main(
        r#"import { is_same_type } from "builtin";

function bit(b: boolean) -> int32 {
    if (b) { return 1; }
    return 0;
}

function width<T requires float32 | float64>() -> int32 {
    bit(is_same_type::<T, float32>()) * 10 + bit(is_same_type::<T, float64>())
}

offer function main() -> int32 {
    width::<float32>() * 100 + width::<float64>()
}
"#,
    );
    assert_eq!(v, 1001);
}

// ---- the pruning: the dead arm never typechecks ----

#[test]
fn folded_dispatch_prunes_the_dead_arm() {
    // `only64` takes f64 ONLY: the f32 member's else arm cannot
    // typecheck — pruning is what lets the member compile at all
    let v = run_main(
        r#"import { is_same_type } from "builtin";

function only64(v: float64) -> float64 { v + 0.0 }

function pick<T requires float32 | float64>(x: T) -> T {
    if (is_same_type::<T, float32>()) { x } else { only64(x) }
}

offer function main() -> int32 {
    let a = pick(2.5float32);
    let b = pick(4.5float64);
    if (a == 2.5float32 && b == 4.5) { 1 } else { 0 }
}
"#,
    );
    assert_eq!(v, 1);
}

#[test]
fn folded_dispatch_selects_through_an_else_if_chain() {
    let v = run_main(
        r#"import { is_same_type } from "builtin";

function width<T requires float32 | float64>(x: T) -> int32 {
    if (is_same_type::<T, float32>()) { 32 } else if (is_same_type::<T, float64>()) { 64 } else { 0 }
}

offer function main() -> int32 {
    width(1.0float32) * 100 + width(2.0float64) * 10
}
"#,
    );
    assert_eq!(v, 3840);
}

#[test]
fn folded_dispatch_in_the_value_form() {
    // the if ATOM (expression position) prunes through the same law
    let v = run_main(
        r#"import { is_same_type } from "builtin";

function only64(v: float64) -> float64 { v * 2.0 }

function pick<T requires float32 | float64>(x: T) -> float64 {
    if (is_same_type::<T, float32>()) { 1.0 } else { only64(x) }
}

offer function main() -> int32 {
    pick(9.0float64) as int32
}
"#,
    );
    assert_eq!(v, 18);
}

#[test]
fn folded_dispatch_in_the_tail_statement_form() {
    let v = run_main(
        r#"import { is_same_type } from "builtin";

function only64(v: float64) -> float64 { v * 3.0 }

function pick<T requires float32 | float64>(x: T) -> float64 {
    if (is_same_type::<T, float32>()) {
        2.0
    } else {
        only64(x)
    }
}

offer function main() -> int32 {
    pick(5.0float64) as int32
}
"#,
    );
    assert_eq!(v, 15);
}

#[test]
fn no_else_form_runs_only_the_live_arm() {
    let v = run_main(
        r#"import { is_same_type } from "builtin";

offer function main() -> int32 {
    let n = 0;
    if (is_same_type::<float64, float32>()) { n = 10; }
    if (is_same_type::<float64, float64>()) { n = n + 1; }
    n
}
"#,
    );
    assert_eq!(v, 1);
}

#[test]
fn explicit_type_argument_picks_the_member() {
    let v = run_main(
        r#"import { is_same_type } from "builtin";

function width<T requires float32 | float64>(x: T) -> int32 {
    if (is_same_type::<T, float32>()) { 32 } else { 64 }
}

offer function main() -> int32 {
    width::<float64>(1.0) * 10 + width::<float32>(2.0)
}
"#,
    );
    assert_eq!(v, 672);
}

// ---- the laws that stay ----

#[test]
fn a_union_bound_rejects_out_of_union_members() {
    let msg = one_diag(
        r#"import { is_same_type } from "builtin";

function width<T requires float32 | float64>(x: T) -> int32 {
    if (is_same_type::<T, float32>()) { 32 } else { 64 }
}

offer function main() -> int32 {
    width(3)
}
"#,
    );
    assert!(
        msg.contains("float32") && msg.contains("float64"),
        "got: {msg}"
    );
}

#[test]
fn literal_true_still_compiles_both_arms() {
    // the pruning is the type-question fold's dispatch, not a
    // general constant-folding law: the agreement diagnostic keeps
    // firing on a literal condition (if_expr.rs's pinned shape)
    let msg = one_diag(
        r#"import { is_same_type } from "builtin";

offer function main() -> int32 {
    let x = if (true) { 1 } else { "s" };
    x
}
"#,
    );
    assert!(msg.contains("`if` arms must agree"), "got: {msg}");
}
