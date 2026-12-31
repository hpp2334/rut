//! `map<K, V>` — the primitive surface end to end: the key admission
//! law, the one record literal's map head (primitive and alias), the
//! seven table members, indexing, compound assignment, and the pair
//! iteration, all compiled, verified, and run.
//!
//! The type-only half (signatures, aliases, carried spellings, generic
//! templates) rides the same harness — a clean compile with no VM run.

mod common;
use common as rut_vm;
use std::collections::BTreeMap;

use rut_driver::bundle::ModuleText;
use rut_driver::Pkg;

fn compile(src: &str) -> common::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src).build())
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

fn diags_of(src: &str) -> Vec<String> {
    compile(src)
        .diags
        .iter()
        .map(|d| d.message.clone())
        .collect()
}

fn assert_clean(src: &str) {
    let ds = diags_of(src);
    assert!(ds.is_empty(), "expected a clean compile, got: {ds:?}");
}

/// A root source plus one child `kinds` module — the imported-alias
/// fixture (`use kinds::{ Ages }`).
fn compile_child(src: &str, kinds: &str) -> common::GraphOutput {
    let child = ModuleText {
        text: kinds.to_string(),
        module_path: "kinds/index.rut".to_string(),
    };
    let pkg = Pkg::builder("test", src)
        .children(BTreeMap::from([("kinds".to_string(), child)]))
        .build();
    let program = rut_driver::Bundle::builder().pkg(pkg).root("test").build();
    match rut_driver::Session::builder()
        .bundle(program)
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

fn vm_of(out: common::GraphOutput) -> rut_vm::interp::Vm {
    assert!(out.diags.is_empty(), "diags: {:?}", out.diags);
    let prog = out.program.expect("linked program");
    let flat = prog;
    rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(rut_vm::interp::Limits {
            fuel: Some(50_000_000),
            heap_limit_bytes: Some(64 * 1024 * 1024),
        })
        .build()
        .expect("vm")
}

fn make_vm(src: &str) -> rut_vm::interp::Vm {
    vm_of(compile(src))
}

fn run_i32(src: &str) -> i32 {
    make_vm(src).call::<_, i32>("main", ()).expect("run")
}

fn run_i32_of(out: common::GraphOutput) -> i32 {
    vm_of(out).call::<_, i32>("main", ()).expect("run")
}

fn run_trap(src: &str) -> rut_vm::Trap {
    match make_vm(src).call::<_, i32>("main", ()) {
        Ok(_) => panic!("expected a trap:\n{src}"),
        Err(t) => t,
    }
}

#[test]
fn fields_signatures_and_aliases_spell_map() {
    assert_clean(
        "struct Holder {\n\
         \x20   ages: map<string, int32>;\n\
         \x20   seen: map<boolean, nil>;\n\
         }\n\
         type Ages = map<string, int32>;\n\
         function keep(a: Ages, b: map<int64, bytes>, c: map<uint32, ?string>) {}\n\
         function give(a: Ages) -> map<string, int32> {\n\
         \x20   return a;\n\
         }\n",
    );
}

#[test]
fn every_admitted_key_kind_compiles() {
    // the key set is the integer primitives, bool, str, and bytes
    assert_clean(
        "function keys(\n\
         \x20   a: map<int8, int32>, b: map<int16, int32>, c: map<int32, int32>, d: map<int64, int32>,\n\
         \x20   e: map<uint8, int32>, f: map<uint16, int32>, g: map<uint32, int32>, h: map<uint64, int32>,\n\
         \x20   i: map<boolean, int32>, j: map<string, int32>, k: map<bytes, int32>,\n\
         ) {}\n",
    );
}

#[test]
fn key_admission_refuses_floats_and_records() {
    let ds = diags_of("function keep(m: map<float64, int32>) {}");
    assert!(
        ds.iter()
            .any(|d| d.contains("map keys are the integer primitives")
                && d.contains("`float64`")
                && d.contains("canonically to `bytes`")),
        "a float key names the admission law: {ds:?}"
    );

    let ds = diags_of(
        "struct Rec { x: int32; }\n\
         function keep(m: map<Rec, int32>) {}",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("map keys are the integer primitives") && d.contains("`Rec`")),
        "a record key names the admission law: {ds:?}"
    );

    // the same predicate gates an alias target
    let ds = diags_of("type Bad = map<float64, int32>;");
    assert!(
        ds.iter().any(|d| d.contains("map keys are")),
        "an alias target is admitted once, at the map formation: {ds:?}"
    );
}

#[test]
fn map_arity_is_two_type_arguments() {
    let ds = diags_of("function keep(m: map<string>) {}");
    assert!(
        ds.iter()
            .any(|d| d.contains("`map` takes two type arguments") && d.contains("map<K, V>")),
        "wrong type arity names the shape: {ds:?}"
    );

    let ds = diags_of("function keep(m: map<string, int32, boolean>) {}");
    assert!(
        ds.iter()
            .any(|d| d.contains("`map` takes two type arguments")),
        "a third argument is refused: {ds:?}"
    );
}

#[test]
fn a_data_literal_still_takes_field_names() {
    // the one record literal: a data head keeps field-name keys
    assert_clean(
        "struct Point { x: int32; }\n\
         function f() -> int32 {\n\
         \x20   let p = Point { x: 1 };\n\
         \x20   return p.x;\n\
         }\n",
    );

    let ds = diags_of(
        "struct Point { x: int32; }\n\
         function f() -> int32 {\n\
         \x20   let p = Point { \"x\": 1 };\n\
         \x20   return p.x;\n\
         }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("a struct literal's field name must be an identifier")),
        "a string key never reaches a data lowering: {ds:?}"
    );
}

#[test]
fn a_generic_template_admits_its_key_at_the_instantiation() {
    // the template lays out `map<#T, i32>` — the placeholder key is
    // legal while the template is being laid out
    let shape = "struct Bag<T> {\n\
                 \x20   m: map<T, int32>;\n\
                 }\n";
    assert_clean(shape);

    // a concrete integer key instantiates
    assert_clean(&format!("{shape}\nfunction use(b: Bag<int32>) {{}}"));

    // a concrete float key is refused when the instantiation is spelled —
    // the report lands on `Bag<f64>`, never on the field declaration
    let src = format!("{shape}\nfunction use(b: Bag<float64>) {{}}");
    let at = src
        .find("Bag<float64>")
        .expect("the instantiation spelling") as u32;
    let out = compile(&src);
    let d = out
        .diags
        .iter()
        .find(|d| d.message.contains("map keys are the integer primitives"))
        .unwrap_or_else(|| {
            let all: Vec<&str> = out.diags.iter().map(|d| d.message.as_str()).collect();
            panic!("Bag<float64> is refused by the key predicate: {all:?}")
        });
    assert!(
        d.message.contains("`float64`"),
        "the refusal names the offending key: {}",
        d.message
    );
    assert!(
        d.start >= at && d.end <= at + "Bag<float64>".len() as u32,
        "the report points at the instantiation, not the field decl (span {:?}, Bag<float64> at {at})",
        (d.start, d.end)
    );
}

#[test]
fn a_record_literal_head_must_be_a_record_or_map() {
    let ds = diags_of("function f() {\n    let x = int32{ 1: 2 };\n}\n");
    assert!(
        ds.iter()
            .any(|d| d.contains("a record literal's head must be a struct or a map")),
        "an i32 head names the legal heads: {ds:?}"
    );
}

#[test]
fn a_map_literal_rejects_the_shorthand_entry() {
    let ds = diags_of(
        "function f(k: string) {\n\
         \x20   let m = map::<string, int32>{ k };\n\
         }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("map entries spell `key: value`")),
        "a shorthand map entry is refused: {ds:?}"
    );
}

// ---- construction ----

#[test]
fn a_duplicate_key_keeps_the_last_value() {
    let n = run_i32(
        "offer function main() -> int32 {\n\
         \x20   let m = map::<string, int32>{ \"a\": 1, \"b\": 2, \"a\": 3 };\n\
         \x20   let av = 0;\n\
         \x20   let bv = 0;\n\
         \x20   let seen = 0;\n\
         \x20   for (const (k, v) of m) {\n\
         \x20       seen += 1;\n\
         \x20       if (k == \"a\") { av = v; }\n\
         \x20       if (k == \"b\") { bv = v; }\n\
         \x20   }\n\
         \x20   if (seen != 2) { return -1; }\n\
         \x20   if (av != 3) { return -2; }\n\
         \x20   if (bv != 2) { return -3; }\n\
         \x20   if (m.length() != 2) { return -4; }\n\
         \x20   if (m[\"a\"]! != 3) { return -5; }\n\
         \x20   if (m[\"b\"]! != 2) { return -6; }\n\
         \x20   return m.length();\n\
         }\n",
    );
    assert_eq!(n, 2);
}

#[test]
fn empty_multi_entry_and_duplicate_literals() {
    let n = run_i32(
        "offer function main() -> int32 {\n\
         \x20   let e = map::<string, int32>{};\n\
         \x20   let m = map::<string, int32>{ \"a\": 1, \"b\": 2, \"a\": 3 };\n\
         \x20   if (e.length() != 0) { return -1; }\n\
         \x20   if (m.length() != 2) { return -2; }\n\
         \x20   return m[\"a\"]! + m[\"b\"]!;\n\
         }\n",
    );
    assert_eq!(n, 5, "duplicate keys are successive puts (last wins)");
}

#[test]
fn a_nested_literal_and_a_literal_in_every_position() {
    let n = run_i32(
        "struct Holder { m: map<string, int32>; }\n\
         function take(m: map<string, int32>) -> int32 { return m[\"a\"]!; }\n\
         function give() -> map<string, int32> { return map::<string, int32>{ \"a\": 9 }; }\n\
         offer function main() -> int32 {\n\
         \x20   let nested = map::<string, map<string, int32>>{ \"x\": map::<string, int32>{ \"y\": 3 } };\n\
         \x20   let h = Holder { m: map::<string, int32>{ \"a\": 4 } };\n\
         \x20   return nested[\"x\"]![\"y\"]! + h.m[\"a\"]! + take(map::<string, int32>{ \"a\": 5 }) + give()[\"a\"]!;\n\
         }\n",
    );
    assert_eq!(n, 3 + 4 + 5 + 9);
}

#[test]
fn an_alias_head_literal_and_an_alias_data_literal() {
    let n = run_i32(
        "type Ages = map<string, int32>;\n\
         struct Point { x: int32; }\n\
         type Pt = Point;\n\
         offer function main() -> int32 {\n\
         \x20   const ages: Ages = Ages{ \"a\": 4 };\n\
         \x20   let p = Pt{ x: 6 };\n\
         \x20   return ages[\"a\"]! + p.x;\n\
         }\n",
    );
    assert_eq!(n, 10);
}

#[test]
fn an_imported_alias_key_is_a_value_use_inside_a_closure() {
    let out = compile_child(
        "\nimport * as kinds from \"@/kinds\";\n\
         import { Ages } from \"@/kinds\";\n\
         type Local = map<string, int32>;\n\
         offer function main() -> int32 {\n\
         \x20   let k = \"a\";\n\
         \x20   let imported = function () -> Ages { return Ages{ k: 1 }; };\n\
         \x20   let local = function () -> Local { return Local{ k: 2 }; };\n\
         \x20   let prim = function () -> map<string, int32> { return map::<string, int32>{ k: 3 }; };\n\
         \x20   return imported()[k]! + local()[k]! + prim()[k]!;\n\
         }\n",
        "export type Ages = map<string, int32>;\n",
    );
    assert_eq!(run_i32_of(out), 6);
}

#[test]
fn an_alias_key_is_a_value_use_inside_a_closure() {
    let n = run_i32(
        "type Ages = map<string, int32>;\n\
         offer function main() -> int32 {\n\
         \x20   let k = \"a\";\n\
         \x20   let mk = function () -> Ages { return Ages{ k: 1 }; };\n\
         \x20   return mk()[k]!;\n\
         }\n",
    );
    assert_eq!(n, 1);
}

#[test]
fn a_bare_name_map_key_is_a_value_use() {
    let n = run_i32(
        "offer function main() -> int32 {\n\
         \x20   let k = \"a\";\n\
         \x20   let m = map::<string, int32>{ k: 1 };\n\
         \x20   return m[k]!;\n\
         }\n",
    );
    assert_eq!(n, 1);
}

// ---- the members and indexing ----

#[test]
fn put_get_has_remove_len_replace_and_miss() {
    let n = run_i32(
        "offer function main() -> int32 {\n\
         \x20   let m = map::<string, int32>::with_capacity(4);\n\
         \x20   if (!m.put(\"a\", 1)) { return -1; }\n\
         \x20   if (m.put(\"a\", 2)) { return -2; }\n\
         \x20   if (m.get(\"a\")! != 2) { return -3; }\n\
         \x20   if (!m.has(\"a\")) { return -4; }\n\
         \x20   if (m.length() != 1) { return -5; }\n\
         \x20   if (!m.remove(\"a\")) { return -6; }\n\
         \x20   if (m.has(\"a\")) { return -7; }\n\
         \x20   if (m.remove(\"a\")) { return -8; }\n\
         \x20   if (m.get(\"a\") != nil) { return -9; }\n\
         \x20   if (m.length() != 0) { return -10; }\n\
         \x20   return 2;\n\
         }\n",
    );
    assert_eq!(n, 2);
}

#[test]
fn map_new_is_the_empty_table() {
    let n = run_i32(
        "offer function main() -> int32 {\n\
         \x20   let m: map<int32, int32> = map::<int32, int32>::new();\n\
         \x20   return m.length();\n\
         }\n",
    );
    assert_eq!(n, 0);
}

#[test]
fn the_static_head_names_the_seven_members_on_a_miss() {
    let ds = diags_of("function f() { let m = map::new(); }\n");
    assert!(
        ds.iter()
            .any(|d| d.contains("`map` takes two type arguments")),
        "a type-less map head names the shape: {ds:?}"
    );

    let ds = diags_of("function f() { let m = map::<string, int32>::nope(); }\n");
    assert!(
        ds.iter().any(|d| d.contains("`map` has no member `nope`")
            && d.contains("`new`/`with_capacity`/`put`/`get`/`has`/`remove`/`length`")),
        "a map static miss names the seven members: {ds:?}"
    );

    let ds = diags_of("function f() { let m = map::<string, int32>::new(1); }\n");
    assert!(
        ds.iter()
            .any(|d| d.contains("`map::<K, V>::new()` takes no arguments")),
        "new takes no arguments: {ds:?}"
    );

    let ds = diags_of("function f() { let m = map::<string, int32>::with_capacity(true); }\n");
    assert!(
        ds.iter()
            .any(|d| d.contains("`with_capacity(n)` takes an `int32`")),
        "with_capacity takes an i32: {ds:?}"
    );
}

#[test]
fn index_insert_replace_and_read() {
    let n = run_i32(
        "offer function main() -> int32 {\n\
         \x20   let m = map::<string, int32>{};\n\
         \x20   m[\"a\"] = 1;\n\
         \x20   m[\"a\"] = 7;\n\
         \x20   m[\"b\"] = 2;\n\
         \x20   return m[\"a\"]! + m[\"b\"]! + m.length();\n\
         }\n",
    );
    assert_eq!(n, 7 + 2 + 2);
}

#[test]
fn an_index_write_checks_the_key_and_the_value() {
    let ds = diags_of("function f(m: map<string, int32>) { m[1] = 2; }\n");
    assert!(
        ds.iter()
            .any(|d| d.contains("map key is `string`, found `int32`")),
        "the write's key is checked as K: {ds:?}"
    );

    let ds = diags_of("function f(m: map<string, int32>) { m[\"a\"] = true; }\n");
    assert!(
        ds.iter()
            .any(|d| d.contains("map value is `int32`, found `boolean`")),
        "the write's value is checked as V: {ds:?}"
    );
}

#[test]
fn a_missing_index_read_is_nil() {
    let n = run_i32(
        "offer function main() -> int32 {\n\
         \x20   let m = map::<string, int32>{};\n\
         \x20   let x: ?int32 = m[\"a\"];\n\
         \x20   if (x == nil) { return 1; }\n\
         \x20   return 0;\n\
         }\n",
    );
    assert_eq!(n, 1);
}

#[test]
fn compound_assignment_reads_asserts_and_restores_the_box() {
    let n = run_i32(
        "offer function main() -> int32 {\n\
         \x20   let m = map::<string, int32>{ \"a\": 4 };\n\
         \x20   m[\"a\"] += 3;\n\
         \x20   m[\"a\"] *= 2;\n\
         \x20   return m[\"a\"]!;\n\
         }\n",
    );
    assert_eq!(n, 14);
}

#[test]
fn compound_on_a_missing_key_traps_nil_deref() {
    let t = run_trap(
        "offer function main() -> int32 {\n\
         \x20   let m = map::<string, int32>{};\n\
         \x20   m[\"a\"] += 1;\n\
         \x20   return 0;\n\
         }\n",
    );
    assert_eq!(t.kind, rut_vm::TrapKind::NilDeref, "{}", t.message);
}

#[test]
fn a_unit_map_has_no_value_to_compound() {
    let ds = diags_of("function f(m: map<string, nil>) { m[\"a\"] += nil; }\n");
    assert!(
        ds.iter()
            .any(|d| d.contains("a unit map has no value to compound")),
        "a unit map cannot compound: {ds:?}"
    );
}

#[test]
fn a_map_compound_checks_the_operator_on_the_value() {
    let ds = diags_of("function f(m: map<string, boolean>) { m[\"a\"] += true; }\n");
    assert!(
        ds.iter()
            .any(|d| d.contains("arithmetic needs numbers — found `boolean`")),
        "the operator is admitted on V, not just on a map: {ds:?}"
    );
}

#[test]
fn a_poison_map_leaf_is_quiet() {
    let ds = diags_of("function f(m: map<string, Bogus>) { m[\"a\"] += 1; }\n");
    assert!(
        !ds.iter().any(|d| d.contains("<err>")),
        "a poison key/value never leaks into a verdict: {ds:?}"
    );
}

#[test]
fn the_unit_map_stores_keys_only() {
    let n = run_i32(
        "offer function main() -> int32 {\n\
         \x20   let seen = map::<string, nil>{ \"a\": nil, \"b\": nil };\n\
         \x20   seen[\"c\"] = nil;\n\
         \x20   if (!seen.has(\"a\")) { return -1; }\n\
         \x20   if (!seen.has(\"c\")) { return -2; }\n\
         \x20   if (seen.has(\"z\")) { return -3; }\n\
         \x20   if (!seen.put(\"d\", nil)) { return -4; }\n\
         \x20   if (seen[\"a\"] != nil) { return -5; }\n\
         \x20   if (seen.get(\"a\") != nil) { return -6; }\n\
         \x20   if (seen[\"z\"] != nil) { return -7; }\n\
         \x20   if (seen.get(\"z\") != nil) { return -8; }\n\
         \x20   let count = 0;\n\
         \x20   for (const (k, v) of seen) {\n\
         \x20       count += 1;\n\
         \x20       if (v != nil) { return -9; }\n\
         \x20   }\n\
         \x20   if (count != 4) { return -10; }\n\
         \x20   return seen.length();\n\
         }\n",
    );
    assert_eq!(n, 4);
}

#[test]
fn a_unit_map_deref_of_a_hit_traps_nil_deref() {
    let t = run_trap(
        "offer function main() -> int32 {\n\
         \x20   let seen = map::<string, nil>{ \"a\": nil };\n\
         \x20   let _ = seen[\"a\"]!;\n\
         \x20   return 0;\n\
         }\n",
    );
    assert_eq!(t.kind, rut_vm::TrapKind::NilDeref, "{}", t.message);
}

// ---- keys and values ----

#[test]
fn every_admitted_key_lane_round_trips() {
    let n = run_i32(
        "offer function main() -> int32 {\n\
         \x20   let i = map::<int64, int32>{ 7: 3 };\n\
         \x20   let u = map::<uint64, int32>{ 7: 4 };\n\
         \x20   let b = map::<boolean, int32>{ true: 5 };\n\
         \x20   let s = map::<string, int32>{ \"k\": 6 };\n\
         \x20   return i[7]! + u[7]! + b[true]! + s[\"k\"]!;\n\
         }\n",
    );
    assert_eq!(n, 3 + 4 + 5 + 6);
}

#[test]
fn a_bytes_key_matches_a_view_key_by_content() {
    let n = run_i32(
        "import { encode_utf8 } from \"builtin\";\n\
         offer function main() -> int32 {\n\
         \x20   let b = encode_utf8(\"alpha\");\n\
         \x20   let m = map::<bytes, int32>{ b: 7 };\n\
         \x20   let w = b.slice(0, 5);\n\
         \x20   return m[w]!;\n\
         }\n",
    );
    assert_eq!(n, 7);
}

#[test]
fn a_str_key_matches_a_view_key_by_content() {
    let n = run_i32(
        "offer function main() -> int32 {\n\
         \x20   let m = map::<string, int32>{ \"lph\": 8 };\n\
         \x20   let w = \"alpha\".slice(1, 4);\n\
         \x20   return m[w]!;\n\
         }\n",
    );
    assert_eq!(n, 8);
}

#[test]
fn prim_and_ref_values_alias_by_the_optional_box() {
    let n = run_i32(
        "struct Box { n: int32; }\n\
         offer function main() -> int32 {\n\
         \x20   let m = map::<string, Box>{};\n\
         \x20   m[\"a\"] = Box { n: 1 };\n\
         \x20   let first = m[\"a\"]!;\n\
         \x20   let second = m[\"a\"]!;\n\
         \x20   first.n = 7;\n\
         \x20   if (second.n != 7) { return -1; }\n\
         \x20   m[\"a\"] = Box { n: 2 };\n\
         \x20   let third = m[\"a\"]!;\n\
         \x20   first.n = 9;\n\
         \x20   if (third.n != 2) { return -2; }\n\
         \x20   if (!m.remove(\"a\")) { return -3; }\n\
         \x20   return second.n;\n\
         }\n",
    );
    assert_eq!(n, 9, "a held alias survives replace and remove");
}

#[test]
fn primitive_values_round_trip_through_the_raw_store() {
    // a PRIMITIVE value V: the `[?V]` sidecar rides the raw store, so
    // the wrapper's surface law is unchanged (put/get/has/remove over
    // 1000 keys, several grows, replaces, removes) while the stored
    // elements are raw payloads. The checksum derives from the values,
    // so a wrong tag or payload width cannot pass.
    let n = run_i32(
        "offer function main() -> int32 {\n\
         \x20   let m: map<int32, int64> = map::<int32, int64>::new();\n\
         \x20   for (let i = 0; i < 1000; i += 1) {\n\
         \x20       let _ = m.put(i, (i as int64).wrapping_mul(1000003int64));\n\
         \x20   }\n\
         \x20   for (let i = 0; i < 1000; i += 2) {\n\
         \x20       let _ = m.put(i, -1);\n\
         \x20   }\n\
         \x20   for (let i = 0; i < 1000; i += 4) {\n\
         \x20       let _ = m.remove(i);\n\
         \x20   }\n\
         \x20   let s: int64 = 0;\n\
         \x20   let live = 0;\n\
         \x20   for (let i = 0; i < 1000; i += 1) {\n\
         \x20       let p = m.get(i);\n\
         \x20       if (p != nil) {\n\
         \x20           live = live + 1;\n\
         \x20           s = s.wrapping_add(p!);\n\
         \x20       }\n\
         \x20   }\n\
         \x20   let want: int64 = 0;\n\
         \x20   let wantlive = 0;\n\
         \x20   for (let i = 0; i < 1000; i += 1) {\n\
         \x20       if (i % 4 == 2) {\n\
         \x20           want = want.wrapping_add(-1);\n\
         \x20           wantlive = wantlive + 1;\n\
         \x20       } else if (i % 2 == 1) {\n\
         \x20           want = want.wrapping_add((i as int64).wrapping_mul(1000003int64));\n\
         \x20           wantlive = wantlive + 1;\n\
         \x20       }\n\
         \x20   }\n\
         \x20   if (s == want && live == wantlive && m.length() == 750) {\n\
         \x20       return 555;\n\
         \x20   }\n\
         \x20   return -555;\n\
         }\n",
    );
    assert_eq!(n, 555, "primitive V round-trips through the raw store");
}

// ---- iteration ----

#[test]
fn iteration_visits_every_pair_once_without_order() {
    let n = run_i32(
        "offer function main() -> int32 {\n\
         \x20   let m = map::<string, int32>{ \"b\": 1, \"a\": 2, \"c\": 3 };\n\
         \x20   let na = 0;\n\
         \x20   let nb = 0;\n\
         \x20   let nc = 0;\n\
         \x20   let count = 0;\n\
         \x20   let total = 0;\n\
         \x20   for (const (k, v) of m) {\n\
         \x20       count += 1;\n\
         \x20       total += v;\n\
         \x20       if (k == \"a\") { na += 1; }\n\
         \x20       if (k == \"b\") { nb += 1; }\n\
         \x20       if (k == \"c\") { nc += 1; }\n\
         \x20   }\n\
         \x20   if (count != 3) { return -1; }\n\
         \x20   if (total != 6) { return -2; }\n\
         \x20   if (na != 1 || nb != 1 || nc != 1) { return -3; }\n\
         \x20   return total;\n\
         }\n",
    );
    assert_eq!(n, 6);
}

#[test]
fn with_capacity_reserves_and_rejects_negative() {
    let n = run_i32(
        "offer function main() -> int32 {\n\
         \x20   let a = map::<string, int32>::with_capacity(4);\n\
         \x20   a[\"x\"] = 1;\n\
         \x20   a[\"y\"] = 2;\n\
         \x20   let b = map::<string, int32>::with_capacity(0);\n\
         \x20   if (b.length() != 0) { return -1; }\n\
         \x20   if (b.has(\"x\")) { return -2; }\n\
         \x20   if (a.length() != 2) { return -3; }\n\
         \x20   return a[\"x\"]! + a[\"y\"]!;\n\
         }\n",
    );
    assert_eq!(n, 3);

    let t = run_trap(
        "offer function main() -> int32 {\n\
         \x20   let n = 0 - 1;\n\
         \x20   let m = map::<string, int32>::with_capacity(n);\n\
         \x20   return m.length();\n\
         }\n",
    );
    assert_eq!(t.kind, rut_vm::TrapKind::Invalid, "{}", t.message);
}

#[test]
fn map_iteration_does_not_steal_values() {
    let n = run_i32(
        "struct Box { n: int32; }\n\
         offer function main() -> int32 {\n\
         \x20   let sm = map::<string, string>{};\n\
         \x20   let i = 0;\n\
         \x20   while (i < 4) {\n\
         \x20       let k = f\"k{i}\";\n\
         \x20       sm[k] = f\"value-{i}\";\n\
         \x20       i += 1;\n\
         \x20   }\n\
         \x20   let str_total = 0;\n\
         \x20   for (const (k, v) of sm) {\n\
         \x20       str_total += k.length() + v.length();\n\
         \x20   }\n\
         \x20   if (str_total != 36) { return -1; }\n\
         \x20   let junk: [string] = [];\n\
         \x20   let j = 0;\n\
         \x20   while (j < 64) {\n\
         \x20       junk.push(f\"junk-{j}\");\n\
         \x20       j += 1;\n\
         \x20   }\n\
         \x20   if (sm[\"k0\"]! != \"value-0\") { return -2; }\n\
         \x20   if (sm[\"k1\"]! != \"value-1\") { return -3; }\n\
         \x20   if (sm[\"k2\"]! != \"value-2\") { return -4; }\n\
         \x20   if (sm[\"k3\"]! != \"value-3\") { return -5; }\n\
         \x20   let bm = map::<string, Box>{ \"a\": Box { n: 11 }, \"b\": Box { n: 22 } };\n\
         \x20   let box_total = 0;\n\
         \x20   for (const (k, v) of bm) { box_total += v.n; }\n\
         \x20   if (box_total != 33) { return -6; }\n\
         \x20   let bjunk = 0;\n\
         \x20   while (bjunk < 32) {\n\
         \x20       let _ = Box { n: bjunk };\n\
         \x20       bjunk += 1;\n\
         \x20   }\n\
         \x20   if (bm[\"a\"]!.n != 11) { return -7; }\n\
         \x20   if (bm[\"b\"]!.n != 22) { return -8; }\n\
         \x20   let am = map::<string, [int32]>{ \"x\": [1, 2, 3], \"y\": [4, 5] };\n\
         \x20   let elem_total = 0;\n\
         \x20   for (const (k, v) of am) { elem_total += v.length(); }\n\
         \x20   if (elem_total != 5) { return -9; }\n\
         \x20   if (am[\"x\"]!.length() != 3) { return -10; }\n\
         \x20   if (am[\"y\"]!.length() != 2) { return -11; }\n\
         \x20   if (am[\"x\"]![1] != 2) { return -12; }\n\
         \x20   if (am[\"y\"]![1] != 5) { return -13; }\n\
         \x20   return str_total;\n\
         }\n",
    );
    assert_eq!(n, 36);
}

#[test]
fn ten_thousand_inserts_and_lookups_stay_within_budget() {
    let n = run_i32(
        "offer function main() -> int32 {\n\
         \x20   let m: map<int32, int32> = map::<int32, int32>::new();\n\
         \x20   let i = 0;\n\
         \x20   while (i < 10000) {\n\
         \x20       m[i] = i;\n\
         \x20       i += 1;\n\
         \x20   }\n\
         \x20   if (m.length() != 10000) { return -1; }\n\
         \x20   let sum = 0;\n\
         \x20   let j = 0;\n\
         \x20   while (j < 10000) {\n\
         \x20       sum += m[j]!;\n\
         \x20       j += 1;\n\
         \x20   }\n\
         \x20   if (sum != 49995000) { return -2; }\n\
         \x20   let count = 0;\n\
         \x20   for (const (k, v) of m) { count += 1; }\n\
         \x20   if (count != 10000) { return -3; }\n\
         \x20   return 7;\n\
         }\n",
    );
    assert_eq!(n, 7);
}

#[test]
fn a_plain_binder_binds_the_tuple() {
    let n = run_i32(
        "offer function main() -> int32 {\n\
         \x20   let m = map::<string, int32>{ \"a\": 4, \"bb\": 5 };\n\
         \x20   let t = 0;\n\
         \x20   for (const p of m) { t += p.0.length() + p.1; }\n\
         \x20   return t;\n\
         }\n",
    );
    assert_eq!(n, 1 + 4 + 2 + 5);
}

#[test]
fn the_loop_snapshot_ignores_body_mutation() {
    let n = run_i32(
        "offer function main() -> int32 {\n\
         \x20   let m = map::<string, int32>{ \"a\": 1, \"b\": 2 };\n\
         \x20   let total = 0;\n\
         \x20   for (const (k, v) of m) {\n\
         \x20       total += v;\n\
         \x20       m.put(\"c\", 10);\n\
         \x20       m.remove(k);\n\
         \x20   }\n\
         \x20   if (m.length() != 1) { return -1; }\n\
         \x20   return total;\n\
         }\n",
    );
    assert_eq!(n, 3, "the walk is the start-of-loop snapshot");
}

#[test]
fn a_for_of_destructure_checks_arity() {
    let ds = diags_of(
        "function f(m: map<string, int32>) {\n\
         \x20   for (const (a, b, c) of m) { }\n\
         }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("the pattern binds 3 names but the element tuple has 2 fields")),
        "a map pair binds exactly two names: {ds:?}"
    );
}

#[test]
fn a_non_map_destructured_loop_binds_every_name() {
    let n = run_i32(
        "offer function main() -> int32 {\n\
         \x20   let xs: [(int32, int32)] = [(1, 2), (3, 4)];\n\
         \x20   let t = 0;\n\
         \x20   for (const (a, b) of xs) { t += a * 10 + b; }\n\
         \x20   return t;\n\
         }\n",
    );
    assert_eq!(n, 12 + 34);
}

// ---- generic / type / erasure lanes ----

#[test]
fn map_in_a_generic_fn_class_and_alias() {
    let n = run_i32(
        "type Ages = map<string, int32>;\n\
         struct Bag<T> { m: map<T, int32>; }\n\
         function one<T>(k: T) -> map<T, int32> {\n\
         \x20   let m: map<T, int32> = map::<T, int32>{};\n\
         \x20   m[k] = 1;\n\
         \x20   return m;\n\
         }\n\
         offer function main() -> int32 {\n\
         \x20   let b = Bag::<int32> { m: map::<int32, int32>{ 4: 2 } };\n\
         \x20   let g = one::<int32>(7);\n\
         \x20   let a: Ages = Ages{ \"x\": 3 };\n\
         \x20   return b.m[4]! + g[7]! + a[\"x\"]!;\n\
         }\n",
    );
    assert_eq!(n, 6);
}

#[test]
fn the_type_question_and_the_erasure_lanes_see_the_map() {
    let n = run_i32(
        "import { is_same_type } from \"builtin\";\n\
         offer function main() -> int32 {\n\
         \x20   let m = map::<string, int32>{ \"a\": 7 };\n\
         \x20   if (!is_same_type::<map<string, int32>, map<string, int32>>()) { return -1; }\n\
         \x20   if (is_same_type::<map<string, int32>, map<int32, int32>>()) { return -2; }\n\
         \x20   let o = opaque(m);\n\
         \x20   let d = opaque::downcast::<map<string, int32>>(o)!;\n\
         \x20   return d[\"a\"]!;\n\
         }\n",
    );
    assert_eq!(n, 7);
}

#[test]
fn maps_release_every_cell() {
    let src = "offer function main() -> int32 {\n\
               \x20   let m = map::<string, string>{ \"a\": \"one\", \"b\": \"two\" };\n\
               \x20   m[\"a\"] = \"three\";\n\
               \x20   let held = m[\"a\"]!;\n\
               \x20   let t = 0;\n\
               \x20   for (const (k, v) of m) { t += k.length() + v.length(); }\n\
               \x20   m.remove(\"b\");\n\
               \x20   return t + held.length();\n\
               }\n";
    let mut vm = make_vm(src);
    let base = vm.heap_usage();
    let n: i32 = vm.call("main", ()).expect("run");
    assert_eq!(n, 1 + 5 + 1 + 3 + 5);
    assert_eq!(vm.heap_usage(), base, "the frame's maps and keys release");
}
