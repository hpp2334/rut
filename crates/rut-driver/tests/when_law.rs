//! The compiled-arm `when` law: patterns resolve before coverage using
//! canonical keys, literal patterns use the one typed-literal door,
//! duplicate/unreachable analysis runs on resolved keys, expression arms
//! infer types from compiled arms, and a tail `when` is the body tail.

mod common;
use common as rut_vm;
use rut_vm::interp::Vm;

use rut_driver::{Diag, Manifest, Pkg};
use rut_host::RutStringHandle;

fn compile(src: &str) -> common::GraphOutput {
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

fn msgs(ds: &[Diag]) -> Vec<String> {
    ds.iter().map(|d| d.message.clone()).collect()
}

fn one_diag_full(src: &str) -> Diag {
    let out = compile(src);
    let ms = msgs(&out.diags);
    assert_eq!(
        out.diags.len(),
        1,
        "expected exactly one diagnostic, got {ms:?}"
    );
    out.diags.into_iter().next().expect("one diag")
}

fn one_diag(src: &str) -> String {
    one_diag_full(src).message
}

fn compile_ok(src: &str) -> rut_driver::CompiledRun {
    let compiled = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", src).build())
        .build()
        .compile()
        .expect("compile");
    let out = common::GraphOutput::from_compiled(compiled.clone());
    assert!(out.diags.is_empty(), "diags: {:?}", out.diags);
    compiled
}

fn run_i32(src: &str) -> i32 {
    let compiled = compile_ok(src);
    let mut vm = Vm::new_from_compiled(compiled)
        .expect("compiled parts")
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("run")
}

fn run_str(src: &str) -> String {
    let compiled = compile_ok(src);
    let mut vm = Vm::new_from_compiled(compiled)
        .expect("compiled parts")
        .build()
        .expect("vm");
    vm.call::<_, RutStringHandle>("main", ())
        .expect("run")
        .to_string()
}

// ---- bool ----

#[test]
fn bool_true_false_without_else_runs() {
    let v = run_i32(
        r#"
function label(flag: boolean) -> string {
    return when (flag) {
        true -> "yes",
        false -> "no",
    };
}

offer function main() -> int32 {
    if (label(true) == "yes" && label(false) == "no") { return 1; }
    return 0;
}
"#,
    );
    assert_eq!(v, 1);
}

#[test]
fn bool_missing_false_errors() {
    let msg = one_diag(
        r#"
offer function main() -> int32 {
    let flag = true;
    return when (flag) {
        true -> 1,
    };
}
"#,
    );
    assert!(
        msg.contains("`when` over `boolean` must cover `true` and `false`"),
        "got: {msg}"
    );
    assert!(msg.contains("`false`"), "got: {msg}");
}

#[test]
fn bool_missing_true_errors() {
    let msg = one_diag(
        r#"
offer function main() -> int32 {
    let flag = true;
    return when (flag) {
        false -> 0,
    };
}
"#,
    );
    assert!(
        msg.contains("`when` over `boolean` must cover `true` and `false`"),
        "got: {msg}"
    );
    assert!(msg.contains("`true`"), "got: {msg}");
}

#[test]
fn bool_true_with_else_runs() {
    let v = run_i32(
        r#"
function code(flag: boolean) -> int32 {
    return when (flag) {
        true -> 1,
        else -> 2,
    };
}

offer function main() -> int32 {
    code(true) * 10 + code(false)
}
"#,
    );
    assert_eq!(v, 12);
}

#[test]
fn bool_duplicate_true_errors_without_coverage_noise() {
    let src = r#"
offer function main() -> int32 {
    let flag = true;
    return when (flag) {
        true -> 1,
        true -> 2,
    };
}
"#;
    let d = one_diag_full(src);
    assert!(
        d.message.contains("duplicate pattern `true`"),
        "got: {}",
        d.message
    );
    assert!(
        !d.message.contains("must cover"),
        "no coverage noise: {}",
        d.message
    );
    let at = src.find("true -> 2").unwrap() as u32;
    assert_eq!((d.start, d.end), (at, at + 4), "offending pattern span");
}

#[test]
fn bool_true_false_else_unreachable_else() {
    let src = r#"
offer function main() -> int32 {
    let flag = true;
    return when (flag) {
        true -> 1,
        false -> 2,
        else -> 3,
    };
}
"#;
    let d = one_diag_full(src);
    assert!(
        d.message
            .contains("unreachable pattern `else` — an earlier pattern already matches it"),
        "got: {}",
        d.message
    );
    let at = src.find("else -> 3").unwrap() as u32;
    assert_eq!((d.start, d.end), (at, at + 4), "offending pattern span");
}

#[test]
fn bool_true_true_false_duplicate() {
    let msg = one_diag(
        r#"
offer function main() -> int32 {
    let flag = true;
    return when (flag) {
        true -> 1,
        true -> 2,
        false -> 3,
    };
}
"#,
    );
    assert!(msg.contains("duplicate pattern `true`"), "got: {msg}");
    assert!(!msg.contains("unreachable"), "got: {msg}");
}

#[test]
fn bool_else_first_then_lit_unreachable() {
    let msg = one_diag(
        r#"
offer function main() -> int32 {
    let flag = true;
    return when (flag) {
        else -> 0,
        true -> 1,
    };
}
"#,
    );
    assert!(
        msg.contains("unreachable pattern `true` — an earlier pattern already matches it"),
        "got: {msg}"
    );
}

// ---- enum ----

const VALUE_KIND: &str = "enum ValueKind { Str, Num, Bool }\n";

#[test]
fn enum_exhaustive_runs() {
    let v = run_i32(&format!(
        r#"
{VALUE_KIND}
function code(k: ValueKind) -> int32 {{
    return when (k) {{
        ValueKind::Str -> 1,
        ValueKind::Num -> 2,
        ValueKind::Bool -> 3,
    }};
}}

offer function main() -> int32 {{
    code(ValueKind::Num) * 10 + code(ValueKind::Bool)
}}
"#
    ));
    assert_eq!(v, 23);
}

#[test]
fn enum_missing_member_message_names_missing() {
    let msg = one_diag(&format!(
        r#"
{VALUE_KIND}
offer function main() -> int32 {{
    let k = ValueKind::Str;
    return when (k) {{
        ValueKind::Str -> 1,
        ValueKind::Num -> 2,
    }};
}}
"#
    ));
    assert!(
        msg.contains("`when` over an enum must be exhaustive"),
        "got: {msg}"
    );
    assert!(msg.contains("`Bool` is not covered"), "got: {msg}");
    assert!(msg.contains("and there is no `else` arm"), "got: {msg}");
}

#[test]
fn enum_multiple_missing_members_all_named() {
    let msg = one_diag(&format!(
        r#"
{VALUE_KIND}
offer function main() -> int32 {{
    let k = ValueKind::Str;
    return when (k) {{
        ValueKind::Str -> 1,
    }};
}}
"#
    ));
    assert!(
        msg.contains("`when` over an enum must be exhaustive"),
        "got: {msg}"
    );
    assert!(msg.contains("`Num`"), "got: {msg}");
    assert!(msg.contains("`Bool`"), "got: {msg}");
    assert!(msg.contains("not covered"), "got: {msg}");
}

#[test]
fn enum_typo_reports_unknown_member_only() {
    let out = compile(&format!(
        r#"
{VALUE_KIND}
offer function main() -> int32 {{
    let k = ValueKind::Str;
    return when (k) {{
        ValueKind::Text -> 1,
        ValueKind::Num -> 2,
    }};
}}
"#
    ));
    let ms = msgs(&out.diags);
    assert_eq!(out.diags.len(), 1, "one diagnostic, got {ms:?}");
    assert!(
        ms[0].contains("`Text` is not a member of ValueKind"),
        "got: {ms:?}"
    );
    assert!(
        !ms[0].contains("is not covered"),
        "coverage must not mask the typo: {ms:?}"
    );
    assert!(
        !ms[0].contains("must be exhaustive"),
        "no coverage noise: {ms:?}"
    );
}

#[test]
fn enum_full_arms_plus_bogus_member_reports_unknown_only() {
    let out = compile(&format!(
        r#"
{VALUE_KIND}
offer function main() -> int32 {{
    let k = ValueKind::Str;
    return when (k) {{
        ValueKind::Str -> 1,
        ValueKind::Num -> 2,
        ValueKind::Bool -> 3,
        ValueKind::Text -> 4,
    }};
}}
"#
    ));
    let ms = msgs(&out.diags);
    assert_eq!(out.diags.len(), 1, "one diagnostic, got {ms:?}");
    assert!(
        ms[0].contains("`Text` is not a member of ValueKind"),
        "got: {ms:?}"
    );
    assert!(
        !ms[0].contains("patterns in this build"),
        "no generic secondary note: {ms:?}"
    );
}

#[test]
fn enum_wrong_type_pattern_mismatch() {
    let msg = one_diag(
        r#"
enum Left { A, B }
enum Right { C, D }

offer function main() -> int32 {
    let l = Left::A;
    return when (l) {
        Right::C -> 1,
        else -> 0,
    };
}
"#,
    );
    assert!(
        msg.contains("`when` pattern `Right::C` does not match the scrutinee type `Left`"),
        "got: {msg}"
    );
}

#[test]
fn nullable_scrutinee_prints_written_pattern_path() {
    let msg = one_diag(
        r#"
enum Color { Red, Green }

offer function main() -> int32 {
    let c: ?Color = Color::Red;
    return when (c) {
        Color::Red -> 1,
        else -> 0,
    };
}
"#,
    );
    assert!(
        msg.contains("`when` pattern `Color::Red` does not match the scrutinee type `?Color`"),
        "got: {msg}"
    );
}

#[test]
fn unqualified_enum_member_pattern_is_unknown() {
    let d = one_diag_full(
        r#"
enum Color { Red, Green }

offer function main() -> int32 {
    let c = Color::Red;
    return when (c) {
        Red -> 1,
        Color::Green -> 2,
    };
}
"#,
    );
    assert_eq!(d.message, "unknown pattern `Red`");
}

// ---- literals ----

#[test]
fn negative_int_pattern_runs() {
    let v = run_i32(
        r#"
function code(n: int32) -> int32 {
    return when (n) {
        -1 -> 10,
        0 -> 20,
        else -> 30,
    };
}

offer function main() -> int32 {
    code(-1) * 100 + code(0) * 10 + code(2)
}
"#,
    );
    assert_eq!(v, 1230);
}

#[test]
fn negative_float_pattern_runs() {
    let v = run_i32(
        r#"
function code(f: float64) -> int32 {
    return when (f) {
        -1.5 -> 10,
        else -> 20,
    };
}

offer function main() -> int32 {
    code(-1.5) * 10 + code(1.5)
}
"#,
    );
    assert_eq!(v, 120);
}

#[test]
fn literal_alternatives_run() {
    let v = run_i32(
        r#"
function code(n: int32) -> int32 {
    return when (n) {
        1, 2, 3 -> 10,
        else -> 0,
    };
}

offer function main() -> int32 {
    code(1) + code(2) + code(3) + code(4)
}
"#,
    );
    assert_eq!(v, 30);
}

#[test]
fn string_literal_patterns_run() {
    let v = run_i32(
        r#"
function code(s: string) -> int32 {
    return when (s) {
        "red" -> 1,
        "green" -> 2,
        else -> 3,
    };
}

offer function main() -> int32 {
    code("red") * 100 + code("green") * 10 + code("blue")
}
"#,
    );
    assert_eq!(v, 123);
}

#[test]
fn negative_literal_on_unsigned_rejects_at_literal_range() {
    let out = compile(
        r#"
offer function main() -> int32 {
    let n: uint8 = 1;
    return when (n) {
        -1 -> 1,
        else -> 2,
    };
}
"#,
    );
    let ms = msgs(&out.diags);
    assert_eq!(out.diags.len(), 1, "one literal diagnostic: {ms:?}");
    assert!(
        ms[0].contains("integer literal -1 does not fit `uint8`"),
        "got: {ms:?}"
    );
    assert!(
        !ms[0].contains("does not match"),
        "no pattern mismatch: {ms:?}"
    );
}

#[test]
fn wrong_literal_type_emits_pattern_mismatch() {
    let src = r#"
offer function main() -> int32 {
    let s = "red";
    return when (s) {
        "red" -> 1,
        1 -> 2,
        else -> 0,
    };
}
"#;
    let d = one_diag_full(src);
    assert!(
        d.message
            .contains("`when` pattern `1` does not match the scrutinee type `string`"),
        "got: {}",
        d.message
    );
    let at = src.find("1 -> 2").unwrap() as u32;
    assert_eq!((d.start, d.end), (at, at + 1), "offending pattern span");
}

#[test]
fn float_pattern_on_i32_is_mismatch_not_emit_failure() {
    let msg = one_diag(
        r#"
offer function main() -> int32 {
    let n: int32 = 1;
    return when (n) {
        2.0 -> 1,
        else -> 0,
    };
}
"#,
    );
    assert!(
        msg.contains("`when` pattern `2.0` does not match the scrutinee type `int32`"),
        "got: {msg}"
    );
    assert!(!msg.contains("emit:"), "never wasm validation: {msg}");
}

#[test]
fn unknown_single_segment_pattern_emits_one_diagnostic() {
    let out = compile(
        r#"
offer function main() -> int32 {
    let n = 1;
    return when (n) {
        Bogus -> 1,
        else -> 0,
    };
}
"#,
    );
    let ms = msgs(&out.diags);
    assert_eq!(out.diags.len(), 1, "exactly one diag: {ms:?}");
    assert_eq!(ms[0], "unknown pattern `Bogus`");
}

#[test]
fn nil_pattern_on_optional_emits_exactly_one_diagnostic() {
    let out = compile(
        r#"
offer function main() -> int32 {
    let v: ?int32 = nil;
    return when (v) {
        nil -> 1,
        else -> 0,
    };
}
"#,
    );
    let ms = msgs(&out.diags);
    assert_eq!(out.diags.len(), 1, "exactly one diag: {ms:?}");
    assert_eq!(
        ms[0],
        "`nil` is not a pattern — match `when (v != nil)` / `when (v == nil)`"
    );
}

// ---- duplicates / unreachable ----

#[test]
fn duplicate_literal_arms_error_at_offending_pattern() {
    let src = r#"
offer function main() -> int32 {
    let n = 0;
    return when (n) {
        0 -> 1,
        0 -> 2,
        else -> 3,
    };
}
"#;
    let d = one_diag_full(src);
    assert!(d.message == "duplicate pattern `0`", "got: {}", d.message);
    assert!(
        !d.message.contains("exhaustive"),
        "no coverage noise: {}",
        d.message
    );
    let at = src.find("0 -> 2").unwrap() as u32;
    assert_eq!((d.start, d.end), (at, at + 1), "offending pattern span");
}

#[test]
fn duplicate_literal_alternatives_error() {
    let src = r#"
offer function main() -> int32 {
    let n = 1;
    return when (n) {
        1, 1 -> 10,
        else -> 0,
    };
}
"#;
    let d = one_diag_full(src);
    assert!(d.message == "duplicate pattern `1`", "got: {}", d.message);
    let at = src.find("1, 1 -> 10").unwrap() as u32 + 3;
    assert_eq!((d.start, d.end), (at, at + 1), "offending pattern span");
}

#[test]
fn unreachable_arm_after_else_errors() {
    let msg = one_diag(
        r#"
offer function main() -> int32 {
    let n = 1;
    return when (n) {
        else -> 0,
        1 -> 1,
    };
}
"#,
    );
    assert!(
        msg.contains("unreachable pattern `1` — an earlier pattern already matches it"),
        "got: {msg}"
    );
}

#[test]
fn duplicate_enum_arm_errors() {
    let msg = one_diag(&format!(
        r#"
{VALUE_KIND}
offer function main() -> int32 {{
    let k = ValueKind::Str;
    return when (k) {{
        ValueKind::Str -> 1,
        ValueKind::Str -> 2,
        ValueKind::Num -> 3,
        ValueKind::Bool -> 4,
    }};
}}
"#
    ));
    assert!(
        msg.contains("duplicate pattern `ValueKind::Str`"),
        "got: {msg}"
    );
    assert!(!msg.contains("exhaustive"), "no coverage noise: {msg}");
}

#[test]
fn unreachable_else_after_exhaustive_enum_errors() {
    let src = format!(
        r#"
{VALUE_KIND}
offer function main() -> int32 {{
    let k = ValueKind::Str;
    return when (k) {{
        ValueKind::Str -> 1,
        ValueKind::Num -> 2,
        ValueKind::Bool -> 3,
        else -> 4,
    }};
}}
"#
    );
    let d = one_diag_full(&src);
    assert!(
        d.message
            .contains("unreachable pattern `else` — an earlier pattern already matches it"),
        "got: {}",
        d.message
    );
    let at = src.find("else -> 4").unwrap() as u32;
    assert_eq!((d.start, d.end), (at, at + 4), "offending pattern span");
}

// ---- compiled-arm inference ----

#[test]
fn infers_enum_from_arms() {
    let v = run_i32(
        r#"
enum Kind { A, B, C }

offer function main() -> int32 {
    let n = 1;
    let kind = when (n) {
        0 -> Kind::A,
        1 -> Kind::B,
        else -> Kind::C,
    };
    let same: Kind = kind;
    return when (same) {
        Kind::A -> 1,
        Kind::B -> 2,
        Kind::C -> 3,
    };
}
"#,
    );
    assert_eq!(v, 2);
}

#[test]
fn infers_bool_from_comparison_arms() {
    let v = run_i32(
        r#"
enum K { A, B }

offer function main() -> int32 {
    let l = K::A;
    let r = K::B;
    let same = when (l) {
        K::A -> r == K::A,
        K::B -> r == K::B,
    };
    let b: boolean = same;
    if (b) { return 1; }
    return 0;
}
"#,
    );
    assert_eq!(v, 0);
}

#[test]
fn infers_arm_call_return_type() {
    let v = run_i32(
        r#"
function f() -> int32 { return 7; }
function g() -> int32 { return 9; }

offer function main() -> int32 {
    let n = 0;
    let x = when (n) {
        0 -> f(),
        else -> g(),
    };
    let y: int32 = x;
    return y;
}
"#,
    );
    assert_eq!(v, 7);
}

#[test]
fn mixed_arm_types_error() {
    let msg = one_diag(
        r#"
offer function main() -> int32 {
    let n = 0;
    let x = when (n) {
        0 -> 1,
        else -> "s",
    };
    return x;
}
"#,
    );
    assert!(msg.contains("`when` arms must agree"), "got: {msg}");
    assert!(msg.contains("`int32` vs `string`"), "got: {msg}");
}

#[test]
fn nil_first_arm_then_bool_errors_agreement() {
    let msg = one_diag(
        r#"
offer function main() -> int32 {
    let n = 0;
    let x = when (n) {
        0 -> nil,
        else -> true,
    };
    return 0;
}
"#,
    );
    assert!(msg.contains("`when` arms must agree"), "got: {msg}");
    assert!(msg.contains("`nil` vs `boolean`"), "got: {msg}");
}

// ---- tail / definite return ----

#[test]
fn tail_when_function_body_runs() {
    let v = run_str(
        r#"
function label(flag: boolean) -> string {
    when (flag) {
        true -> "yes",
        false -> "no",
    }
}

offer function main() -> string {
    label(true)
}
"#,
    );
    assert_eq!(v, "yes");
}

#[test]
fn block_arm_tail_when_runs() {
    let v = run_i32(
        r#"
function code(n: int32) -> int32 {
    when (n) {
        0 -> { let a = 10; a },
        1 -> { let b = 20; b },
        else -> { 30 },
    }
}

offer function main() -> int32 {
    code(0) * 100 + code(1) * 10 + code(2)
}
"#,
    );
    assert_eq!(v, 1230);
}

#[test]
fn nested_if_when_tails_run() {
    let v = run_i32(
        r#"
function code(flag: boolean, n: int32) -> int32 {
    if (flag) {
        when (n) {
            0 -> 1,
            else -> 2,
        }
    } else {
        when (n) {
            0 -> 3,
            else -> 4,
        }
    }
}

offer function main() -> int32 {
    code(true, 0) * 1000 + code(true, 1) * 100 + code(false, 0) * 10 + code(false, 1)
}
"#,
    );
    assert_eq!(v, 1234);
}

#[test]
fn when_statement_not_tail_still_missing_return() {
    let msg = one_diag(
        r#"
function label(flag: boolean) -> string {
    when (flag) {
        true -> "yes",
        false -> "no",
    }
    let x = 1;
}

offer function main() -> int32 {
    0
}
"#,
    );
    assert!(msg.contains("missing return"), "got: {msg}");
}

#[test]
fn when_trailing_semicolon_still_missing_return() {
    let msg = one_diag(
        r#"
function label(flag: boolean) -> string {
    when (flag) {
        true -> "yes",
        false -> "no",
    };
}

offer function main() -> int32 {
    0
}
"#,
    );
    assert!(msg.contains("missing return"), "got: {msg}");
}

#[test]
fn return_when_still_works() {
    let v = run_str(
        r#"
function label(flag: boolean) -> string {
    return when (flag) {
        true -> "yes",
        false -> "no",
    };
}

offer function main() -> string {
    label(false)
}
"#,
    );
    assert_eq!(v, "no");
}

// ---- generic placeholder ----

#[test]
fn generic_placeholder_scrutinee_defers_coverage() {
    let v = run_i32(
        r#"
function pick<T>(x: T) -> int32 {
    return when (x) {
        true -> 1,
        false -> 2,
    };
}

offer function main() -> int32 {
    if (pick::<boolean>(true) != 1) { return 1; }
    if (pick::<boolean>(false) != 2) { return 2; }
    0
}
"#,
    );
    assert_eq!(v, 0);
}

#[test]
fn generic_placeholder_no_else_rejects_non_enumerable_specialization() {
    for ty in ["int32", "int64"] {
        let msg = one_diag(&format!(
            r#"
function pick<T>(x: T) -> int32 {{
    return when (x) {{
        1 -> 10,
    }};
}}

offer function main() -> int32 {{ pick::<{ty}>(1) }}
"#
        ));
        assert!(
            msg.contains("needs an `else` arm")
                && msg.contains(&format!("`{ty}`"))
                && msg.contains("only enums and `boolean` are enumerable"),
            "{ty}: got: {msg}"
        );
    }
}

#[test]
fn generic_placeholder_when_instantiates() {
    let v = run_i32(
        r#"
function pick<T>(x: T) -> int32 {
    return when (x) {
        1 -> 10,
        else -> 20,
    };
}

offer function main() -> int32 {
    if (pick::<int32>(1) != 10) { return 1; }
    if (pick::<int32>(0) != 20) { return 2; }
    if (pick::<int64>(1) != 10) { return 3; }
    0
}
"#,
    );
    assert_eq!(v, 0);
}

#[test]
fn generic_placeholder_enum_qualified_arms_match() {
    let v = run_i32(
        r#"
enum Color { Red, Green, Blue }

function pick<T>(x: T) -> int32 {
    return when (x) {
        Color::Red -> 1,
        Color::Green -> 2,
        Color::Blue -> 3,
    };
}

offer function main() -> int32 {
    pick::<Color>(Color::Red) * 100
        + pick::<Color>(Color::Green) * 10
        + pick::<Color>(Color::Blue)
}
"#,
    );
    assert_eq!(v, 123);
}

#[test]
fn generic_placeholder_arm_mismatch_surfaces_at_specialization() {
    let msg = one_diag(
        r#"
function pick<T>(x: T) -> int32 {
    return when (x) {
        true -> 1,
        false -> 2,
    };
}

offer function main() -> int32 {
    pick::<int32>(1)
}
"#,
    );
    assert!(
        msg.contains("`when` pattern `true` does not match the scrutinee type `int32`"),
        "got: {msg}"
    );
}

// ---- divergent arms / control flow ----

#[test]
fn enum_when_str_arm_returning_returns_value() {
    let v = run_str(
        r#"
enum Light { Green, Yellow, Red }

function action(l: Light) -> string {
    return when (l) {
        Light::Green -> { return "g"; },
        Light::Yellow -> "y",
        Light::Red -> "r",
    };
}

offer function main() -> string {
    action(Light::Green)
}
"#,
    );
    assert_eq!(v, "g");
}

#[test]
fn when_break_arm_in_loop_accumulates() {
    let v = run_i32(
        r#"
offer function main() -> int32 {
    let acc = 0;
    let i = 0;
    while (i < 6) {
        let v = when (i) {
            3 -> { break; },
            else -> i * 2,
        };
        acc += v;
        i += 1;
    }
    acc
}
"#,
    );
    assert_eq!(v, 6);
}

#[test]
fn when_continue_arm_in_loop_accumulates() {
    let v = run_i32(
        r#"
offer function main() -> int32 {
    let acc = 0;
    let i = 0;
    while (i < 6) {
        let v = when (i) {
            2 -> { i += 1; continue; },
            else -> i,
        };
        acc += v;
        i += 1;
    }
    acc
}
"#,
    );
    assert_eq!(v, 13);
}

#[test]
fn all_diverging_when_tail_satisfies_return_type() {
    let v = run_i32(
        r#"
function pick(n: int32) -> int32 {
    when (n) {
        1 -> { return 10; },
        else -> { return 20; },
    }
}

offer function main() -> int32 {
    pick(1) + pick(2)
}
"#,
    );
    assert_eq!(v, 30);
}

// ---- namespace paths / empty forms ----

fn compile_dep(app_src: &str, dep_src: &str) -> common::GraphOutput {
    let dep = Pkg::builder("pal", dep_src).build();
    let app = Pkg::builder("app", app_src)
        .manifest(Manifest::lib("app", &["pal"]))
        .build();
    match rut_driver::Session::builder()
        .bundle(
            rut_driver::Bundle::builder()
                .pkg(dep)
                .pkg(app)
                .root("app")
                .build(),
        )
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

#[test]
fn dep_namespace_enum_pattern_runs() {
    let app_src = r#"
import { Color } from "pal";
import * as pal from "pal";

offer function main() -> int32 {
    let c = Color::Red;
    return when (c) {
        pal::Color::Red -> 1,
        pal::Color::Green -> 2,
    };
}
"#;
    let compiled = rut_driver::Session::builder()
        .bundle(
            rut_driver::Bundle::builder()
                .pkg(Pkg::builder("pal", "export enum Color { Red, Green }\n").build())
                .pkg(
                    Pkg::builder("app", app_src)
                        .manifest(Manifest::lib("app", &["pal"]))
                        .build(),
                )
                .root("app")
                .build(),
        )
        .build()
        .compile()
        .expect("compile");
    let out = common::GraphOutput::from_compiled(compiled.clone());
    assert!(out.diags.is_empty(), "diags: {:?}", msgs(&out.diags));
    let mut vm = Vm::new_from_compiled(compiled)
        .expect("compiled parts")
        .build()
        .expect("vm");
    let v: i32 = vm.call("main", ()).expect("run");
    assert_eq!(v, 1);
}

#[test]
fn dep_namespace_pattern_mismatch_prints_written_path() {
    let out = compile_dep(
        r#"
import * as pal from "pal";

enum Other { A }

offer function main() -> int32 {
    let o = Other::A;
    return when (o) {
        pal::Color::Red -> 1,
        else -> 0,
    };
}
"#,
        "export enum Color { Red, Green }
",
    );
    let ms = msgs(&out.diags);
    assert_eq!(out.diags.len(), 1, "one diagnostic: {ms:?}");
    assert!(
        ms[0]
            .contains("`when` pattern `pal::Color::Red` does not match the scrutinee type `Other`"),
        "got: {ms:?}"
    );
}

#[test]
fn empty_when_is_rejected() {
    let out = compile(
        r#"
offer function main() -> int32 {
    when (1) { }
    0
}
"#,
    );
    let ms = msgs(&out.diags);
    assert!(!out.diags.is_empty(), "empty when rejected: {ms:?}");
    assert!(
        ms.iter()
            .any(|m| m.contains("a `when` needs at least one arm")),
        "got: {ms:?}"
    );
}

#[test]
fn empty_enum_when_is_rejected() {
    let out = compile(
        r#"
enum Empty { }

function over(e: Empty) -> int32 {
    return when (e) { else -> 0 };
}

offer function main() -> int32 { 0 }
"#,
    );
    let ms = msgs(&out.diags);
    assert!(!out.diags.is_empty(), "empty enum rejected: {ms:?}");
}
