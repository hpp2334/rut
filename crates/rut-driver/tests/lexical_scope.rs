//! Lexical scope pins: a `Scope` owns a block/arm/loop region's bindings
//! and poison; `for-c` induction and `for-of` loop bindings end with
//! their loop, while same-block and parameter shadowing stay legal.

mod common;
use common as rut_vm;
use rut_vm::interp::Vm;

fn compile_src(src: &str) -> common::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", src).build())
        .build()
        .compile()
    {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

fn diag_msgs(src: &str) -> Vec<String> {
    compile_src(src)
        .diags
        .iter()
        .map(|d| d.message.clone())
        .collect()
}

fn run_main(src: &str) -> i32 {
    let out = compile_src(src);
    assert!(out.diags.is_empty(), "unexpected diags: {:?}", out.diags);
    let compiled = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", src).build())
        .build()
        .compile()
        .expect("compile");
    let mut vm = Vm::new_from_compiled(compiled)
        .expect("compiled parts")
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("run")
}

#[test]
fn for_c_induction_does_not_leak_after_loop() {
    let v = run_main(
        r#"
function f(i: int32) -> int32 {
    let total = 0;
    for (let i = 0; i < 2; i += 1) {
        total += i;
    }
    return total + i * 10;
}

offer function main() -> int32 {
    f(1)
}
"#,
    );
    assert_eq!(
        v, 11,
        "the loop's `i` must not shadow the parameter after the loop"
    );
}

#[test]
fn nested_for_c_same_name_restores_outer_binding() {
    let v = run_main(
        r#"
offer function main() -> int32 {
    let total = 0;
    for (let i = 0; i < 3; i += 1) {
        for (let i = 0; i < 2; i += 1) {
            total += 1;
        }
        total += i * 10;
    }
    total
}
"#,
    );
    assert_eq!(
        v, 36,
        "after the inner loop the outer `i` must be visible again"
    );
}

#[test]
fn for_c_induction_is_visible_in_header_body_update() {
    let v = run_main(
        r#"
offer function main() -> int32 {
    let total = 0;
    for (let i = 0; i < 4; i += 1) {
        total += i;
    }
    total
}
"#,
    );
    assert_eq!(v, 6);
}

#[test]
fn for_c_induction_is_not_visible_after_loop() {
    let msgs = diag_msgs(
        r#"
function f() -> int32 {
    for (let i = 0; i < 2; i += 1) { }
    return i;
}

offer function main() -> int32 {
    f()
}
"#,
    );
    assert!(
        msgs.iter().any(|m| m.contains("unknown name `i`")),
        "the induction binding must not be visible after the loop: {msgs:?}"
    );
}

#[test]
fn for_of_binding_is_not_visible_after_loop() {
    let msgs = diag_msgs(
        r#"
function f() -> int32 {
    for (let x of [1, 2]) { }
    return x;
}

offer function main() -> int32 {
    f()
}
"#,
    );
    assert!(
        msgs.iter().any(|m| m.contains("unknown name `x`")),
        "the loop binding must not be visible after the loop: {msgs:?}"
    );

    // An error inside the loop body must pop the loop scope without a
    // panic and without leaking the binder into the sibling after it.
    let msgs = diag_msgs(
        r#"
function f() -> int32 {
    for (let x of [1, 2]) {
        let bad = nope;
    }
    return x;
}

offer function main() -> int32 {
    f()
}
"#,
    );
    assert!(
        msgs.iter().any(|m| m.contains("unknown name `nope`")),
        "the body error is reported: {msgs:?}"
    );
    assert!(
        msgs.iter().any(|m| m.contains("unknown name `x`")),
        "the failed loop must not leak its binder to the sibling: {msgs:?}"
    );
}

#[test]
fn if_arm_let_does_not_escape_arm() {
    let msgs = diag_msgs(
        r#"
function f() -> int32 {
    if (true) {
        let x = 1;
    }
    return x;
}

offer function main() -> int32 {
    f()
}
"#,
    );
    assert!(
        msgs.iter().any(|m| m.contains("unknown name `x`")),
        "an arm's let must not escape the arm: {msgs:?}"
    );
}

#[test]
fn while_body_let_does_not_escape_loop() {
    let msgs = diag_msgs(
        r#"
function f() -> int32 {
    let n = 0;
    while (n < 1) {
        let x = 5;
        n += 1;
    }
    return x;
}

offer function main() -> int32 {
    f()
}
"#,
    );
    assert!(
        msgs.iter().any(|m| m.contains("unknown name `x`")),
        "a while body's let must not escape the loop: {msgs:?}"
    );
}

#[test]
fn when_arm_let_does_not_escape_arm() {
    let msgs = diag_msgs(
        r#"
function f(c: boolean) -> int32 {
    when (c) {
        true -> { let x = 1; },
        else -> { },
    }
    return x;
}

offer function main() -> int32 {
    f(true)
}
"#,
    );
    assert!(
        msgs.iter().any(|m| m.contains("unknown name `x`")),
        "a when arm's let must not escape the arm: {msgs:?}"
    );
}

#[test]
fn same_block_let_shadowing_and_parameter_shadowing_stay_legal() {
    let v = run_main(
        r#"
function shadow(p: int32) -> int32 {
    let x = 1;
    let x = x + 1;
    let y = if (true) { let x = 10; x } else { 20 };
    let q = function (p: int32) -> int32 { return p + x; };
    return x + y + q(p);
}

function param_shadow(p: int32) -> int32 {
    let p = p + 10;
    return p;
}

offer function main() -> int32 {
    shadow(3) * 100 + param_shadow(5)
}
"#,
    );
    assert_eq!(v, 1715, "shadow(3) == 17 and param_shadow(5) == 15");
}

#[test]
fn failed_let_poisons_only_its_scope() {
    // A widening failure still diagnoses the mismatch and doesn't add a
    // spurious unknown-name for the declared binding.
    let msgs = diag_msgs(
        r#"
function f() -> int32 {
    let x: int32 = "s";
    return x;
}

offer function main() -> int32 {
    f()
}
"#,
    );
    assert!(
        msgs.iter()
            .any(|m| m.contains("let `x` is `int32` but the initializer is")),
        "the type mismatch is reported: {msgs:?}"
    );
    assert!(
        !msgs.iter().any(|m| m.contains("unknown name `x`")),
        "the failed let must not add a false unknown-name: {msgs:?}"
    );

    // Poison lives in the block scope that attempted the failed let:
    // once that scope closes, an outer use of the name is a plain
    // unknown-name (not silently suppressed by leaked poison).
    let msgs = diag_msgs(
        r#"
function f() -> int32 {
    if (true) {
        let x = nope;
    }
    return x;
}

offer function main() -> int32 {
    f()
}
"#,
    );
    assert!(
        msgs.iter().any(|m| m.contains("unknown name `nope`")),
        "the failed initializer is reported: {msgs:?}"
    );
    assert!(
        msgs.iter().any(|m| m.contains("unknown name `x`")),
        "poison must vanish when its scope closes: {msgs:?}"
    );

    // An error in a nested `for-c` body pops the loop scope cleanly and
    // does not panic.
    let msgs = diag_msgs(
        r#"
function f() -> int32 {
    let total = 0;
    for (let i = 0; i < 2; i += 1) {
        for (let j = 0; j < 2; j += 1) {
            let bad = nope;
        }
    }
    return total;
}

offer function main() -> int32 {
    f()
}
"#,
    );
    assert!(
        msgs.iter().any(|m| m.contains("unknown name `nope`")),
        "the nested loop body error is reported without a panic: {msgs:?}"
    );
}
