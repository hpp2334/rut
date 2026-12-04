//! `map<K, V>` — the type-level half (Phase 2): the primitive surface,
//! key admission, carried spellings, and the generic template lane.
//!
//! The literal/index/for-of lowerings land in Phase 4, so this suite
//! speaks only through declarations and signatures: no test here builds
//! or runs a map value. A literal head resolves through
//! [`rut_lir::check`]'s `type_from_text` unit test instead.

use rut_ast::parser::Mode;

fn compile(src: &str) -> rut_driver::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src, Mode::Impl).build())
        .build()
        .compile()
    {
        Ok(c) => c.graph,
        Err(e) => rut_driver::GraphOutput {
            diags: vec![rut_lexer::diag::Diag::new(
                rut_lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

fn diags_of(src: &str) -> Vec<String> {
    compile(src).diags.iter().map(|d| d.msg.clone()).collect()
}

fn assert_clean(src: &str) {
    let ds = diags_of(src);
    assert!(ds.is_empty(), "expected a clean compile, got: {ds:?}");
}

#[test]
fn fields_signatures_and_aliases_spell_map() {
    assert_clean(
        "struct Holder {\n\
         \x20   ages: map<str, i32>;\n\
         \x20   seen: map<bool, nil>;\n\
         }\n\
         type Ages = map<str, i32>;\n\
         fn keep(a: Ages, b: map<i64, bytes>, c: map<u32, ?str>) {}\n\
         fn give(a: Ages) -> map<str, i32> {\n\
         \x20   return a;\n\
         }\n",
    );
}

#[test]
fn every_admitted_key_kind_compiles() {
    // the key set is the integer primitives, bool, str, and bytes
    assert_clean(
        "fn keys(\n\
         \x20   a: map<i8, i32>, b: map<i16, i32>, c: map<i32, i32>, d: map<i64, i32>,\n\
         \x20   e: map<u8, i32>, f: map<u16, i32>, g: map<u32, i32>, h: map<u64, i32>,\n\
         \x20   i: map<bool, i32>, j: map<str, i32>, k: map<bytes, i32>,\n\
         ) {}\n",
    );
}

#[test]
fn key_admission_refuses_floats_and_records() {
    let ds = diags_of("fn keep(m: map<f64, i32>) {}");
    assert!(
        ds.iter()
            .any(|d| d.contains("map keys are the integer primitives")
                && d.contains("`f64`")
                && d.contains("canonically to `bytes`")),
        "a float key names the admission law: {ds:?}"
    );

    let ds = diags_of(
        "struct Rec { x: i32; }\n\
         fn keep(m: map<Rec, i32>) {}",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("map keys are the integer primitives") && d.contains("`Rec`")),
        "a record key names the admission law: {ds:?}"
    );

    // the same predicate gates an alias target
    let ds = diags_of("type Bad = map<f64, i32>;");
    assert!(
        ds.iter().any(|d| d.contains("map keys are")),
        "an alias target is admitted once, at the map formation: {ds:?}"
    );
}

#[test]
fn map_arity_is_two_type_arguments() {
    let ds = diags_of("fn keep(m: map<str>) {}");
    assert!(
        ds.iter()
            .any(|d| d.contains("`map` takes two type arguments") && d.contains("map<K, V>")),
        "wrong type arity names the shape: {ds:?}"
    );

    let ds = diags_of("fn keep(m: map<str, i32, bool>) {}");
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
        "struct Point { x: i32; }\n\
         fn f() -> i32 {\n\
         \x20   let p = Point { x: 1 };\n\
         \x20   return p.x;\n\
         }\n",
    );

    let ds = diags_of(
        "struct Point { x: i32; }\n\
         fn f() -> i32 {\n\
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
    let shape = "class Bag<T> {\n\
                 \x20   m: map<T, i32>;\n\
                 }\n";
    assert_clean(shape);

    // a concrete integer key instantiates
    assert_clean(&format!("{shape}\nfn use(b: Bag<i32>) {{}}"));

    // a concrete float key is refused when the instantiation is spelled —
    // the report lands on `Bag<f64>`, never on the field declaration
    let src = format!("{shape}\nfn use(b: Bag<f64>) {{}}");
    let at = src.find("Bag<f64>").expect("the instantiation spelling") as u32;
    let out = compile(&src);
    let d = out
        .diags
        .iter()
        .find(|d| d.msg.contains("map keys are the integer primitives"))
        .unwrap_or_else(|| {
            let all: Vec<&str> = out.diags.iter().map(|d| d.msg.as_str()).collect();
            panic!("Bag<f64> is refused by the key predicate: {all:?}")
        });
    assert!(
        d.msg.contains("`f64`"),
        "the refusal names the offending key: {}",
        d.msg
    );
    assert!(
        d.span.lo >= at && d.span.hi <= at + "Bag<f64>".len() as u32,
        "the report points at the instantiation, not the field decl (span {:?}, Bag<f64> at {at})",
        d.span
    );
}

#[test]
fn a_map_literal_rejects_the_shorthand_entry() {
    let ds = diags_of(
        "fn f(k: str) {\n\
         \x20   let m = map<str, i32>{ k };\n\
         }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("map entries spell `key: value`")),
        "a shorthand map entry is refused in Phase 2: {ds:?}"
    );
}

#[test]
fn a_record_literal_head_must_be_a_record_or_map() {
    let ds = diags_of("fn f() {\n    let x = i32{ 1: 2 };\n}\n");
    assert!(
        ds.iter()
            .any(|d| d.contains("a record literal's head must be a struct, class, or map")),
        "an i32 head names the legal heads: {ds:?}"
    );
}

#[test]
fn a_map_literal_is_type_checked_then_refused_until_phase_4() {
    for lit in ["map<str, i32>{}", "map<str, i32>{ \"a\": 1 }"] {
        let src = format!("fn f() -> map<str, i32> {{\n    return {lit};\n}}\n");
        let ds = diags_of(&src);
        assert!(
            ds.iter().any(
                |d| d.contains("map literal construction is not lowered until Phase 4")
                    && d.contains("`map<str, i32>`")
            ),
            "a well-shaped literal is refused with its computed type: {ds:?}"
        );
        assert!(
            !ds.iter().any(|d| d.contains("not a struct/class")),
            "the old head verdict never fires: {ds:?}"
        );
    }
}

#[test]
fn an_alias_head_literal_reaches_the_same_refusal() {
    let ds = diags_of(
        "type Ages = map<str, i32>;\n\
         fn f() -> Ages { return Ages{ \"a\": 1 }; }\n",
    );
    assert!(
        ds.iter().any(
            |d| d.contains("map literal construction is not lowered until Phase 4")
                && d.contains("`map<str, i32>`")
        ),
        "the alias head resolves to the map and is refused the same way: {ds:?}"
    );
}

#[test]
fn a_bare_name_map_key_is_a_value_use() {
    let ds = diags_of(
        "fn f(k: str) -> map<str, i32> {\n\
         \x20   return map<str, i32>{ k: 1 };\n\
         }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("map literal construction is not lowered until Phase 4")),
        "the bare-name key type-checks, then the construction is refused: {ds:?}"
    );
    assert!(
        !ds.iter().any(|d| d.contains("unknown name `k`")),
        "the key expression is a value use: {ds:?}"
    );
    assert!(
        !ds.iter().any(|d| d.contains("map key is")),
        "the bare name is a `str` key, not a mismatch: {ds:?}"
    );
}

#[test]
fn two_distinct_map_literals_cannot_compile() {
    let ds = diags_of(
        "fn f() -> i32 {\n\
         \x20   let a = map<str, i32>{ \"a\": 1 };\n\
         \x20   let b = map<str, i32>{ \"b\": 2 };\n\
         \x20   if (a == b) { return 1; }\n\
         \x20   return 0;\n\
         }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("map literal construction is not lowered until Phase 4")),
        "no map literal reaches codegen (the null-equality trap is impossible): {ds:?}"
    );
}

#[test]
fn map_index_read_computes_optional_value_then_refuses() {
    let ds = diags_of("fn f(m: map<str, i32>) -> ?i32 { return m[\"a\"]; }\n");
    assert!(
        ds.iter().any(
            |d| d.contains("map indexing is not lowered until Phase 4") && d.contains("`?i32`")
        ),
        "the read's computed type is `?i32`: {ds:?}"
    );
    assert!(
        !ds.iter().any(|d| d.contains("index must be `i32`")),
        "the i32 index lane never answers for a map: {ds:?}"
    );
    assert!(
        !ds.iter().any(|d| d.contains("indexing needs a sequence")),
        "the sequence lane never answers for a map: {ds:?}"
    );
}

#[test]
fn map_index_write_checks_the_value_then_refuses() {
    let ds = diags_of("fn f(m: map<str, i32>) { m[\"a\"] = 1; }\n");
    assert!(
        ds.iter().any(
            |d| d.contains("map index assignment is not lowered until Phase 4")
                && d.contains("value `i32`")
        ),
        "the write names its value type: {ds:?}"
    );
    assert!(
        !ds.iter()
            .any(|d| d.contains("index assignment needs a sequence")),
        "the sequence lane never answers for a map: {ds:?}"
    );

    let ds = diags_of("fn f(m: map<str, i32>) { m[\"a\"] = true; }\n");
    assert!(
        ds.iter()
            .any(|d| d.contains("map value is `i32`, found `bool`")),
        "the written value is checked as V: {ds:?}"
    );
}

#[test]
fn a_unit_map_has_no_value_to_compound() {
    let ds = diags_of("fn f(m: map<str, nil>) { m[\"a\"] += nil; }\n");
    assert!(
        ds.iter()
            .any(|d| d.contains("a unit map has no value to compound")),
        "a unit map cannot compound: {ds:?}"
    );

    let ds = diags_of("fn f(m: map<str, i32>) { m[\"a\"] += 1; }\n");
    assert!(
        ds.iter().any(
            |d| d.contains("map compound assignment is not lowered until Phase 4")
                && d.contains("value `i32`")
        ),
        "a valued map compounds on V, then refuses the lowering: {ds:?}"
    );
}

#[test]
fn a_map_compound_checks_the_operator_on_the_value() {
    let ds = diags_of("fn f(m: map<str, bool>) { m[\"a\"] += true; }\n");
    assert!(
        ds.iter()
            .any(|d| d.contains("arithmetic needs numbers — found `bool`")),
        "the operator is admitted on V, not just on a map: {ds:?}"
    );
    assert!(
        !ds.iter()
            .any(|d| d.contains("map compound assignment is not lowered")),
        "an inadmissible operator diagnoses before the staged refusal: {ds:?}"
    );
}

#[test]
fn a_poison_map_leaf_is_quiet() {
    let ds = diags_of("fn f(m: map<str, Bogus>) { m[\"a\"] += 1; }\n");
    assert!(
        !ds.iter().any(|d| d.contains("<err>")),
        "a poison key/value never leaks into a staged message: {ds:?}"
    );
}

#[test]
fn map_iteration_yields_the_pair_then_refuses() {
    let ds = diags_of(
        "fn f(m: map<str, i32>) {\n\
         \x20   for (const (k, v) of m) { }\n\
         }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("map iteration is not lowered until Phase 4")
                && d.contains("`(str, i32)`")),
        "the element is the pair `(K, V)`: {ds:?}"
    );
    assert!(
        !ds.iter().any(|d| d.contains("needs a sequence")),
        "the sequence lane never answers for a map: {ds:?}"
    );

    let ds = diags_of("fn f(m: map<str, i32>) { for (const p of m) { } }\n");
    assert!(
        ds.iter()
            .any(|d| d.contains("map iteration is not lowered until Phase 4")
                && d.contains("`(str, i32)`")),
        "the plain binder also yields the pair: {ds:?}"
    );
}

#[test]
fn a_for_of_destructure_checks_arity() {
    let ds = diags_of(
        "fn f(m: map<str, i32>) {\n\
         \x20   for (const (a, b, c) of m) { }\n\
         }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("the pattern binds 3 names but the element tuple has 2 fields")),
        "a map pair binds exactly two names: {ds:?}"
    );

    // a NON-map destructured loop keeps the pre-phase behaviour (the
    // header binds its first name; no new refusal)
    assert_clean(
        "fn f(xs: [i32]) {\n\
         \x20   for (const (a, b) of xs) { let x = a; }\n\
         }\n",
    );
}
