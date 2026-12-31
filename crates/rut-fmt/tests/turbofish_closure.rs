//! The keyword-head/turbofish formatter law: value/expression paths,
//! methods and record heads print `::<...>`, type and pattern paths keep
//! `<...>`, and closures print only `function (params) (-> Type)? { .. }`.
//! Every pin checks the exact spelling, a clean reparse, the same tree,
//! and idempotence.

mod common;

use common::span_free;
use rut_ast::parser::parse_with_recover;
use rut_ast::{AstPrinter, Doc, Interner};
use rut_fmt::{format, Style};

fn parse_clean(src: &str) -> Doc {
    let doc = parse_with_recover(src.to_string(), &mut Interner::new());
    assert!(
        doc.ast().is_clean(),
        "source must parse clean: {src:?}\n{:?}",
        doc.ast().errors()
    );
    doc
}

fn fmt_ok(src: &str) -> String {
    let in_doc = parse_clean(src);
    let out = format(src, &Style::default()).unwrap_or_else(|ds| {
        panic!(
            "fmt refused {src:?}: {}",
            ds.first().map(|d| d.msg.as_str()).unwrap_or("")
        )
    });
    let out_doc = parse_clean(&out);
    assert_eq!(
        span_free(&AstPrinter::text_of(&out_doc)),
        span_free(&AstPrinter::text_of(&in_doc)),
        "tree changed under formatting: {src:?} -> {out:?}"
    );
    let again = format(&out, &Style::default())
        .unwrap_or_else(|ds| panic!("fmt(fmt) refused: {}", ds[0].msg));
    assert_eq!(again, out, "not idempotent: {src:?}");
    out
}

#[test]
fn value_paths_print_turbofish_with_nesting_and_later_segments() {
    let src = "\
function f() {
    let x = foo::<i32>(1);
    let y = decode_json::<map<str, i32>>(s);
    let z = reflect::Value::of::<i32>(5);
    let a = Option::<i32>::Some(x);
}
";
    let out = fmt_ok(src);
    assert_eq!(
        out,
        "\
function f() {
    let x = foo::<i32>(1);
    let y = decode_json::<map<str, i32>>(s);
    let z = reflect::Value::of::<i32>(5);
    let a = Option::<i32>::Some(x);
}
"
    );
}

#[test]
fn record_head_and_method_generics_print_turbofish() {
    let src = "\
function f(v: i32) {
    let m = map::<str, i32>{ \"a\": 1 };
    let r = v.get::<i32>()!;
}
";
    let out = fmt_ok(src);
    assert_eq!(
        out,
        "\
function f(v: i32) {
    let m = map::<str, i32> { \"a\": 1 };
    let r = v.get::<i32>()!;
}
"
    );
}

#[test]
fn closures_print_the_function_block_form() {
    let src = "\
function f() {
    let f = function (x: i32) -> i32 { x + 1 };
    let g = function () -> i32 { 41 + 1 };
}
";
    let out = fmt_ok(src);
    assert_eq!(
        out,
        "\
function f() {
    let f = function (x: i32) -> i32 { x + 1 };
    let g = function () -> i32 { 41 + 1 };
}
"
    );
}

#[test]
fn type_annotation_keeps_angle_type_while_value_uses_turbofish() {
    let src = "function f() {\n    let m: map<str, i32> = map::<str, i32>::new();\n}\n";
    let out = fmt_ok(src);
    assert_eq!(out, src);
}

#[test]
fn pattern_generic_keeps_angle_spelling() {
    let src = "\
function f(v: i64) -> i32 {
    when (v) {
        Pt<i64>::X -> 1,
        else -> 0,
    }
}
";
    let out = fmt_ok(src);
    assert!(out.contains("Pt<i64>::X -> 1"), "{out}");
    assert!(!out.contains("Pt::<i64>"), "{out}");
}

#[test]
fn formatted_output_never_contains_a_fat_arrow() {
    let snippets = [
        "function f() {\n    let x = foo::<i32>(1);\n}\n",
        "function f() {\n    let y = decode_json::<map<str, i32>>(s);\n}\n",
        "function f() {\n    let m = map::<str, i32> { \"a\": 1 };\n}\n",
        "function f(v: i32) {\n    let r = v.get::<i32>()!;\n}\n",
        "function f() {\n    let f = function (x: i32) -> i32 { x + 1 };\n}\n",
        "function f() {\n    let g = function () -> i32 { 41 + 1 };\n}\n",
        "function f() {\n    let m: map<str, i32> = map::<str, i32>::new();\n}\n",
    ];
    for src in snippets {
        let out = fmt_ok(src);
        assert!(!out.contains("=>"), "formatted output kept `=>`: {out}");
    }
}
