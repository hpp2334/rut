//! The compiler diagnostic contract: user-facing messages name rut types
//! and constructs (never a `TypeId` debug or a nonexistent API), hints are
//! verified against the tables that resolved them, operator classes keep
//! their own wording, and every diagnostic carries its source arrow.

mod common;

use std::collections::BTreeMap;

use rut_driver::bundle::ModuleText;

struct Outcome {
    diags: Vec<rut_driver::Diag>,
    rendered: String,
}

impl Outcome {
    fn msgs(&self) -> Vec<String> {
        self.diags.iter().map(|d| d.message.clone()).collect()
    }
}

fn finish(result: Result<rut_driver::CompiledRun, rut_driver::RunError>) -> Outcome {
    match result {
        Ok(c) => Outcome {
            diags: c.diags().to_vec(),
            rendered: c.render_diags(),
        },
        Err(e) => Outcome {
            diags: vec![common::test_diag(e.message.clone())],
            rendered: e.message,
        },
    }
}

fn compile_module(src: &str) -> Outcome {
    let bundle = rut_driver::BundleBuilder::module("test", src).build();
    finish(
        rut_driver::Session::builder()
            .bundle(bundle)
            .build()
            .compile(),
    )
}

fn compile_app(src: &str, mods: &[(&str, &str)]) -> Outcome {
    let children = mods
        .iter()
        .map(|(path, text)| {
            (
                path.to_string(),
                ModuleText {
                    text: text.to_string(),
                    module_path: path.to_string(),
                },
            )
        })
        .collect::<BTreeMap<_, _>>();
    let app = rut_driver::Pkg::builder("app", src)
        .children(children)
        .build();
    let bundle = rut_driver::Bundle::builder().root("app").pkg(app).build();
    finish(
        rut_driver::Session::builder()
            .bundle(bundle)
            .build()
            .compile(),
    )
}

fn compile_dep(app_src: &str, dep_src: &str) -> Outcome {
    let dep = rut_driver::Pkg::builder("dep", dep_src).build();
    let app = rut_driver::Pkg::builder("app", app_src)
        .manifest(rut_driver::Manifest::lib("app", &["dep"]))
        .build();
    let bundle = rut_driver::Bundle::builder()
        .root("app")
        .pkg(dep)
        .pkg(app)
        .build();
    finish(
        rut_driver::Session::builder()
            .bundle(bundle)
            .build()
            .compile(),
    )
}

fn one_diag(out: &Outcome) -> &rut_driver::Diag {
    assert_eq!(
        out.diags.len(),
        1,
        "want exactly one diagnostic, got {:?}",
        out.msgs()
    );
    let d = &out.diags[0];
    for token in [
        "TypeId(",
        "debug.str",
        "Shape {",
        "nodes:",
        "len:",
        "arena",
        "stale handle",
        "body@",
        "node@",
        "LocalBody",
        "LocalTy",
    ] {
        assert!(
            !d.message.contains(token),
            "banned internal token {token:?} leaked into {:?}",
            d.message
        );
    }
    d
}

fn assert_span_at(out: &Outcome, src: &str, file: &str, start: usize, end: usize) -> String {
    let d = one_diag(out);
    assert_eq!(
        (d.start as usize, d.end as usize),
        (start, end),
        "span should cover {:?}; message was {:?}",
        &src[start..end],
        d.message
    );
    let before = &src[..start];
    let line = before.matches('\n').count() + 1;
    let line_start = before.rfind('\n').map(|i| i + 1).unwrap_or(0);
    let col = start - line_start + 1;
    let arrow = format!("--> {file}:{line}:{col}");
    assert!(
        out.rendered.contains(&arrow),
        "render should carry {arrow:?}:\n{}",
        out.rendered
    );
    d.message.clone()
}

fn assert_span(out: &Outcome, src: &str, file: &str, needle: &str) -> String {
    let start = src
        .find(needle)
        .unwrap_or_else(|| panic!("missing needle {needle:?}"));
    assert_span_at(out, src, file, start, start + needle.len())
}

fn assert_span_last(out: &Outcome, src: &str, file: &str, needle: &str) -> String {
    let start = src
        .rfind(needle)
        .unwrap_or_else(|| panic!("missing needle {needle:?}"));
    assert_span_at(out, src, file, start, start + needle.len())
}

fn assert_no_diags(out: &Outcome) {
    assert!(
        out.diags.is_empty(),
        "expected a clean compile, got {:?}",
        out.msgs()
    );
}

// ---- return / f-string wording -----------------------------------------

#[test]
fn return_mismatch_names_both_types_without_typeid_debug() {
    let src = "function f() -> int32 { return \"nope\"; }\n\
               offer function main() -> int32 { return f(); }\n";
    let out = compile_module(src);
    let msg = assert_span(&out, src, "test", "return \"nope\";");
    assert_eq!(
        msg,
        "return type mismatch: `int32` expected, `string` returned"
    );
    assert!(!msg.contains("TypeId("));
}

#[test]
fn fstring_rejects_non_formattable_types_with_the_honest_fix() {
    let struct_src = "struct Shape { x: int32; }\n\
                      offer function main() -> nil {\n\
                      \x20   let shape = Shape { x: 1 };\n\
                      \x20   let z = f\"{shape}\";\n\
                      }\n";
    let out = compile_module(struct_src);
    let msg = assert_span_last(&out, struct_src, "test", "shape");
    assert_eq!(
        msg,
        "`Shape` is not formattable inside f\"...\" — write a `to_string() -> string` method on the type and call it in the interpolation, or bind a `string` first"
    );

    let array_src = "offer function main() -> nil {\n\
                     \x20   let arr = [1, 2];\n\
                     \x20   let z = f\"{arr}\";\n\
                     }\n";
    let out = compile_module(array_src);
    let msg = assert_span_last(&out, array_src, "test", "arr");
    assert_eq!(
        msg,
        "`Array<int32>` is not formattable inside f\"...\" — write a `to_string() -> string` method on the type and call it in the interpolation, or bind a `string` first"
    );

    let nil_src = "offer function main() -> nil {\n\
                   \x20   let nil_val: nil = nil;\n\
                   \x20   let z = f\"{nil_val}\";\n\
                   }\n";
    let out = compile_module(nil_src);
    let msg = assert_span_last(&out, nil_src, "test", "nil_val");
    assert_eq!(
        msg,
        "`nil` is not formattable inside f\"...\" — write a `to_string() -> string` method on the type and call it in the interpolation, or bind a `string` first"
    );

    let opaque_src = "function show(o: opaque) -> string { return f\"{o}\"; }\n\
                      offer function main() -> nil {}\n";
    let out = compile_module(opaque_src);
    let reference = opaque_src.find("{o}").expect("interpolation") + 1;
    let msg = assert_span_at(&out, opaque_src, "test", reference, reference + 1);
    assert_eq!(
        msg,
        "`opaque` is not formattable inside f\"...\" — write a `to_string() -> string` method on the type and call it in the interpolation, or bind a `string` first"
    );
}

#[test]
fn fstring_future_uses_the_missing_await_diagnostic() {
    let src = "async function work() -> int32 { return 1; }\n\
               offer function main() -> nil {\n\
               \x20   let w = work();\n\
               \x20   let z = f\"{w}\";\n\
               }\n";
    let out = compile_module(src);
    let msg = assert_span_last(&out, src, "test", "w");
    assert_eq!(
        msg,
        "`Future<int32>` is a cold future; `await` it to get `int32`, or `launch_future` it"
    );
    assert!(!msg.contains("is not formattable"));
    assert!(!msg.contains("debug.str"));
}

// ---- operator diagnostics ----------------------------------------------

#[test]
fn arithmetic_and_bitwise_width_mismatches_keep_width_advice() {
    for (op, needle) in [("+", "x + y"), ("&", "x & y"), ("%", "x % y")] {
        let src = format!(
            "offer function main() -> nil {{\n\
             \x20   let x: int32 = 1;\n\
             \x20   let y: uint8 = 2;\n\
             \x20   let z = {needle};\n\
             }}\n"
        );
        let out = compile_module(&src);
        let msg = assert_span(&out, &src, "test", needle);
        assert_eq!(
            msg, "operands must have equal width: `int32` vs `uint8` — convert first",
            "operator {op}: {msg}"
        );
    }
}

#[test]
fn non_numeric_arithmetic_names_the_found_type() {
    let src = "offer function main() -> nil { let x = 1 + true; }\n";
    let out = compile_module(src);
    let msg = assert_span(&out, src, "test", "1 + true");
    assert_eq!(msg, "arithmetic needs numbers — found `boolean`");
    assert!(!msg.contains("equal width"));
}

#[test]
fn comparisons_use_one_type_mismatch_wording_never_width_advice() {
    let numeric_src = "offer function main() -> nil { let x = 1 < 2.0; }\n";
    let out = compile_module(numeric_src);
    let msg = assert_span(&out, numeric_src, "test", "1 < 2.0");
    assert_eq!(
        msg,
        "cannot compare `int32` with `float32` — operands must have the same type"
    );
    assert!(!msg.contains("equal width"));
    assert!(!msg.contains("convert"));

    let bytes_src = "offer function main() -> nil {\n\
                     \x20   let b = bytes::from([1]);\n\
                     \x20   let s = \"a\";\n\
                     \x20   let x = b == s;\n\
                     }\n";
    let out = compile_module(bytes_src);
    let msg = assert_span(&out, bytes_src, "test", "b == s");
    assert_eq!(
        msg,
        "cannot compare `bytes` with `string` — operands must have the same type"
    );
    assert!(!msg.contains("equal width"));
    assert!(!msg.contains("convert"));
}

#[test]
fn nil_comparison_names_the_non_nullable_rule() {
    let src = "offer function main() -> nil {\n\
               \x20   let x = 5;\n\
               \x20   let ok = x == nil;\n\
               }\n";
    let out = compile_module(src);
    let msg = assert_span(&out, src, "test", "x == nil");
    assert_eq!(
        msg,
        "`nil` compares only with a nullable — `int32` is not `?T`"
    );
    assert!(!msg.contains("equal width"));
    assert!(!msg.contains("convert first"));
}

#[test]
fn mixed_optional_compare_keeps_the_demand_assert_message() {
    let src = "offer function main() -> nil {\n\
               \x20   let o: ?int32 = 1;\n\
               \x20   let t: int32 = 1;\n\
               \x20   let x = o == t;\n\
               }\n";
    let out = compile_module(src);
    let msg = assert_span(&out, src, "test", "o == t");
    assert_eq!(
        msg,
        "mixed optional compare — spell `p! == t` or compare the optional with `nil`"
    );
}

#[test]
fn future_compare_uses_missing_await_wording_never_width_advice() {
    let src = "async function work() -> int32 { return 1; }\n\
               offer function main() -> nil {\n\
               \x20   let x = 1;\n\
               \x20   let b = x == work();\n\
               }\n";
    let out = compile_module(src);
    let msg = assert_span(&out, src, "test", "x == work()");
    assert!(
        msg.contains("`Future<int32>` is a cold future")
            && msg.contains("`await` it")
            && msg.contains("`launch_future` it"),
        "got: {msg}"
    );
    assert!(!msg.contains("equal width"));
    assert!(!msg.contains("convert first"));
}

#[test]
fn same_typed_equality_still_type_checks() {
    let src = "enum Color { Red, Blue }\n\
               struct P { x: int32; }\n\
               function id(x: int32) -> int32 { return x; }\n\
               offer function main() -> int32 {\n\
               \x20   let b = true == false;\n\
               \x20   let s = \"a\" != \"b\";\n\
               \x20   let by = bytes::from([1uint8]);\n\
               \x20   let b2 = by == bytes::from([1uint8]);\n\
               \x20   let p1 = (1, \"a\");\n\
               \x20   let p2 = (1, \"b\");\n\
               \x20   let t = p1 == p2;\n\
               \x20   let f1: function(int32) -> int32 = id;\n\
               \x20   let f2: function(int32) -> int32 = id;\n\
               \x20   let fe = f1 == f2;\n\
               \x20   let c1 = Color::Red;\n\
               \x20   let c2 = Color::Blue;\n\
               \x20   let ce = c1 != c2;\n\
               \x20   if (b && s && b2 && t && fe && ce) { return 1; }\n\
               \x20   return 0;\n\
               }\n";
    let out = compile_module(src);
    assert_no_diags(&out);
}

// ---- assignment / initializer wording ----------------------------------

#[test]
fn assignment_mismatches_name_both_types_with_spans() {
    let local_src = "offer function main() -> nil {\n\
                     \x20   let x: int32 = 1;\n\
                     \x20   x = \"s\";\n\
                     }\n";
    let out = compile_module(local_src);
    let msg = assert_span(&out, local_src, "test", "x = \"s\"");
    assert_eq!(msg, "assignment type mismatch: `int32` vs `string`");

    let field_src = "struct S { x: int32; }\n\
                     offer function main() -> nil {\n\
                     \x20   let s = S { x: 1 };\n\
                     \x20   s.x = \"s\";\n\
                     }\n";
    let out = compile_module(field_src);
    let msg = assert_span(&out, field_src, "test", "s.x = \"s\"");
    assert_eq!(msg, "field assignment type mismatch: `int32` vs `string`");

    let elem_src = "offer function main() -> nil {\n\
                    \x20   let a = [1, 2];\n\
                    \x20   a[0] = \"s\";\n\
                    }\n";
    let out = compile_module(elem_src);
    let msg = assert_span(&out, elem_src, "test", "a[0] = \"s\"");
    assert_eq!(msg, "element assignment type mismatch: `int32` vs `string`");
}

#[test]
fn element_index_checks_name_i32_and_the_found_type() {
    let assign_src = "offer function main() -> nil {\n\
                      \x20   let a = [1, 2];\n\
                      \x20   let i: uint8 = 0;\n\
                      \x20   a[i] = 3;\n\
                      }\n";
    let out = compile_module(assign_src);
    let msg = assert_span(&out, assign_src, "test", "a[i] = 3");
    assert_eq!(msg, "index must be `int32`, found `uint8`");

    let read_src = "offer function main() -> nil {\n\
                    \x20   let a = [1, 2];\n\
                    \x20   let i: uint8 = 0;\n\
                    \x20   let x = a[i];\n\
                    }\n";
    let out = compile_module(read_src);
    let msg = assert_span(&out, read_src, "test", "a[i]");
    assert_eq!(msg, "index must be `int32`, found `uint8`");
}

#[test]
fn field_initializer_mismatch_names_field_and_both_types() {
    let src = "struct S {\n\
               \x20   x: int32 = \"nope\";\n\
               }\n\
               offer function main() -> nil {\n\
               \x20   let s = S {};\n\
               }\n";
    let out = compile_module(src);
    let msg = assert_span(&out, src, "test", "\"nope\"");
    assert_eq!(msg, "field `x` initializer is `string`, `int32` expected");
}

// ---- literal target hints and range ------------------------------------

#[test]
fn integer_literal_suffix_hints_follow_the_expected_target() {
    let sleep_src = "import { sleep } from \"builtin\";\n\
                     offer function main() -> nil {\n\
                     \x20   let _ = sleep(4294967295);\n\
                     }\n";
    let out = compile_module(sleep_src);
    let msg = assert_span(&out, sleep_src, "test", "4294967295");
    assert_eq!(
        msg,
        "integer literal 4294967295 exceeds the `int32` default — add an explicit suffix like `uint32`"
    );
    assert!(!msg.contains("uint64"));

    let i64_src = "offer function main() -> nil {\n\
                   \x20   let h: int64 = 2166136261;\n\
                   }\n";
    let out = compile_module(i64_src);
    let msg = assert_span(&out, i64_src, "test", "2166136261");
    assert_eq!(
        msg,
        "integer literal 2166136261 exceeds the `int32` default — add an explicit suffix like `int64`"
    );
    assert!(!msg.contains("uint64"));

    let too_big_src = "offer function main() -> nil {\n\
                       \x20   let x: uint8 = 99999999999;\n\
                       }\n";
    let out = compile_module(too_big_src);
    let msg = assert_span(&out, too_big_src, "test", "99999999999");
    assert_eq!(msg, "integer literal 99999999999 does not fit `uint8`");
    assert!(!msg.contains("suffix"));

    let float_src = "offer function main() -> nil {\n\
                     \x20   let x: float64 = 4294967295;\n\
                     }\n";
    let out = compile_module(float_src);
    let msg = assert_span(&out, float_src, "test", "4294967295");
    assert_eq!(
        msg,
        "integer literal 4294967295 exceeds the `int32` default — in a float position write `4294967295.0`"
    );
    assert!(!msg.contains("uint64"));
}

#[test]
fn integer_literal_hints_without_a_target_are_honest() {
    let i64_src = "offer function main() -> nil {\n\
                   \x20   let x = 99999999999;\n\
                   }\n";
    let out = compile_module(i64_src);
    let msg = assert_span(&out, i64_src, "test", "99999999999");
    assert_eq!(
        msg,
        "integer literal 99999999999 exceeds the `int32` default — add an explicit suffix like `int64`"
    );

    let u64_src = "offer function main() -> nil {\n\
                   \x20   let x = 18446744073709551615;\n\
                   }\n";
    let out = compile_module(u64_src);
    let msg = assert_span(&out, u64_src, "test", "18446744073709551615");
    assert_eq!(
        msg,
        "integer literal 18446744073709551615 exceeds the `int32` default — add an explicit suffix like `uint64`"
    );
}

#[test]
fn negative_literals_are_range_diagnostics_at_the_unary() {
    for (src, needle) in [
        (
            "offer function main() -> nil {\n\
             \x20   let x: uint32 = -5;\n\
             }\n",
            "-5",
        ),
        (
            "import { sleep } from \"builtin\";\n\
             offer function main() -> nil {\n\
             \x20   let _ = sleep(-5);\n\
             }\n",
            "-5",
        ),
    ] {
        let out = compile_module(src);
        let msg = assert_span(&out, src, "test", needle);
        assert_eq!(msg, "integer literal -5 does not fit `uint32`");
        assert!(!msg.contains("Overflow"));
    }
}

// ---- emit refusals -----------------------------------------------------

#[test]
fn emitted_refusal_renders_a_located_caret_not_an_emit_tag() {
    let dep = "offer function main() -> int32 { return 7; }\n";
    let app = "offer function main() -> int32 { return 0; }\n";
    let out = compile_dep(app, dep);
    let d = one_diag(&out);
    assert_eq!(d.message, "duplicate callable offer name `main`");
    assert!(
        d.file == "app" || d.file == "dep",
        "the emit refusal names its owning package file: {d:?}"
    );
    assert!(
        d.end > d.start,
        "the emit refusal carries a real source span: {d:?}"
    );
    let src = if d.file == "app" { app } else { dep };
    let line = src.lines().next().expect("source line");
    assert!(
        out.rendered
            .contains("error: duplicate callable offer name `main`"),
        "the rendered refusal keeps the message:\n{}",
        out.rendered
    );
    assert!(
        out.rendered.contains(&format!("--> {}:1:", d.file)),
        "the rendered refusal points at its source:\n{}",
        out.rendered
    );
    assert!(
        out.rendered.contains(line),
        "the rendered refusal includes the source line:\n{}",
        out.rendered
    );
    assert!(
        out.rendered.contains('^'),
        "the rendered refusal includes a caret:\n{}",
        out.rendered
    );
    assert!(
        !out.rendered.contains("error: emit:"),
        "no bare emit tag may remain:\n{}",
        out.rendered
    );
}

// ---- verified import / enum / field suggestions ------------------------

#[test]
fn own_named_import_already_bound_compiles_and_never_hints_import() {
    let src = "import { Thing } from \"@/model\";\n\
               offer function main() -> int32 {\n\
               \x20   let t = Thing::new(7);\n\
               \x20   return t.n;\n\
               }\n";
    let model = "export struct Thing {\n\
                 \x20   public n: int32;\n\
                 \x20   public function new(n: int32) -> Self { return Self { n: n }; }\n\
                 }\n";
    let out = compile_app(src, &[("model.rut", model)]);
    assert_no_diags(&out);
}

#[test]
fn namespace_import_values_resolve_past_the_already_bound_hint() {
    let dep_app = "import * as utilx from \"dep\";\n\
                   offer function main() -> float64 { return utilx::RATE; }\n";
    let out = compile_dep(dep_app, "export const RATE: float64 = 2.5;\n");
    assert_no_diags(&out);

    let own_app = "import * as utilx from \"@/utilx\";\n\
                   offer function main() -> float64 { return utilx::RATE; }\n";
    let out = compile_app(
        own_app,
        &[("utilx.rut", "export const RATE: float64 = 2.5;\n")],
    );
    assert_no_diags(&out);
}

#[test]
fn own_module_private_helper_says_private_not_import() {
    let src = "offer function main() -> int32 { return helper(); }\n";
    let util = "function helper() -> int32 { return 1; }\n";
    let out = compile_app(src, &[("util.rut", util)]);
    let msg = assert_span(&out, src, "app", "helper()");
    assert_eq!(
        msg,
        "`helper` is declared in `util.rut` — `helper` is private to `util.rut` — mark it `export`/`export(pkg)` there"
    );
    assert!(!msg.contains("import it"));
    assert!(!msg.contains("import {"));
}

#[test]
fn cross_package_private_helper_says_not_exported_not_import() {
    let src = "import { helper } from \"dep\";\n\
               offer function main() -> int32 { return helper(); }\n";
    let dep = "function helper() -> int32 { return 1; }\n";
    let out = compile_dep(src, dep);
    let d = one_diag(&out);
    assert!(
        d.message.contains("`helper` is not exported by `dep`")
            && d.message.contains("mark it `export` there"),
        "got: {}",
        d.message
    );
    assert!(!d.message.contains("import it"));

    let bare_src = "offer function main() -> int32 { return helper(); }\n";
    let out = compile_dep(bare_src, dep);
    let d = one_diag(&out);
    assert_eq!(
        d.message,
        "`helper` is not exported by `dep` — mark it `export` there"
    );
    assert!(!d.message.contains("import it"));
}

#[test]
fn unknown_enum_member_names_enum_and_member_without_import_hint() {
    let src = "enum Dial { Low, High }\n\
               offer function main() -> nil {\n\
               \x20   let x = Dial::Nope;\n\
               }\n";
    let out = compile_module(src);
    let msg = assert_span(&out, src, "test", "Nope");
    assert_eq!(msg, "no member `Nope` on enum `Dial`");
    assert!(!msg.contains("import"));
}

#[test]
fn unknown_field_names_receiver_type_and_no_bogus_member() {
    let src = "struct Box { n: int32; }\n\
               offer function main() -> nil {\n\
               \x20   let b = Box { n: 1 };\n\
               \x20   let x = b.missing;\n\
               }\n";
    let out = compile_module(src);
    let msg = assert_span(&out, src, "test", "b.missing");
    assert_eq!(msg, "`Box` has no field `missing`");
    assert!(!msg.contains("import"));
}
