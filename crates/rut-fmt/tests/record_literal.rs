//! The ONE record literal's reprint: `key: value` for every entry, the
//! data shorthand `x` only when no colon was spelled, and the for-of
//! destructuring pattern.

#![allow(dead_code)]

mod common;

use rut_fmt::{format, Style};

fn fmt(src: &str) -> String {
    format(src, &Style::default()).unwrap_or_else(|ds| panic!("refused: {}", ds[0].message))
}

#[test]
fn empty_map_literal_keeps_its_head() {
    assert_eq!(
        fmt("function f() { let t = map::<K,V>{}; }"),
        "function f() {\n    let t = map::<K, V> { };\n}\n"
    );
}

#[test]
fn map_entries_print_key_colon_value() {
    assert_eq!(
        fmt(r#"function f() { let t = map::<string,int32>{ "a": 1, "b": 2, }; }"#),
        "function f() {\n    let t = map::<string, int32> { \"a\": 1, \"b\": 2 };\n}\n"
    );
}

#[test]
fn alias_head_prints_as_written() {
    assert_eq!(
        fmt(r#"function f() { let t = Ages{ "a": 1 }; }"#),
        "function f() {\n    let t = Ages { \"a\": 1 };\n}\n"
    );
}

#[test]
fn nested_literal_round_trips() {
    assert_eq!(
        fmt(r#"function f() { let t = Outer{ "a": Inner{ "b": 1 } }; }"#),
        "function f() {\n    let t = Outer { \"a\": Inner { \"b\": 1 } };\n}\n"
    );
}

#[test]
fn data_shorthand_stays_a_shorthand() {
    assert_eq!(
        fmt("struct P { x: int32; }\nfunction f(x: int32) -> P { let p = P{x}; p }"),
        "struct P {\n    x: int32;\n}\nfunction f(x: int32) -> P {\n    let p = P { x };\n    p\n}\n"
    );
}

#[test]
fn a_colonless_expression_key_is_not_turned_into_an_entry() {
    // `Task { id.x }` records `colon = false, value = key` — fmt must
    // print the written key alone, never invent `:` and duplicate it
    assert_eq!(
        fmt("struct Task { id: int32 }\nfunction f(id: int32) -> Task { let t = Task { id.x }; t }"),
        "struct Task {\n    id: int32;\n}\nfunction f(id: int32) -> Task {\n    let t = Task { id.x };\n    t\n}\n"
    );
    // a map literal's colon-less entry is the same grammar
    assert_eq!(
        fmt("function f() { let t = map::<int32,int32> { 1 }; }"),
        "function f() {\n    let t = map::<int32, int32> { 1 };\n}\n"
    );
}

#[test]
fn for_of_patterns_reprint() {
    assert_eq!(
        fmt("function f(m: int32) { for (const (k,v) of m) { let x = k; } }"),
        "function f(m: int32) {\n    for (const (k, v) of m) {\n        let x = k;\n    }\n}\n"
    );
    assert_eq!(
        fmt("function f(m: int32) { for (const p of m) { let x = p; } }"),
        "function f(m: int32) {\n    for (const p of m) {\n        let x = p;\n    }\n}\n"
    );
}
