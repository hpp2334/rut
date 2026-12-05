//! Phase 1's map shape: `map<K, V>` is a type belonging to the language
//! vocabulary, so a field or signature that merely SPELLS it compiles
//! (the literal/index/call lowerings are later phases).

use rut_driver::Mode;

#[test]
fn map_in_a_field_and_signature_compiles() {
    let src = r#"
struct Holder {
    ages: map<str, i32>;
}

fn keep(m: map<str, i32>) -> map<str, i32> {
    return m;
}
"#;
    let compiled = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", src, Mode::Impl).build())
        .build()
        .compile()
        .expect("map in a field/signature compiles");
    assert!(
        compiled.graph.diags.is_empty(),
        "unexpected diags: {:?}",
        compiled.graph.diags
    );
}

#[test]
fn map_needs_two_type_arguments() {
    let src = "fn keep(m: map<str>) {}";
    let compiled = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", src, Mode::Impl).build())
        .build()
        .compile()
        .expect("compile reports");
    let msgs: Vec<&str> = compiled
        .graph
        .diags
        .iter()
        .map(|d| d.msg.as_str())
        .collect();
    assert!(
        msgs.iter().any(|m| m.contains("two type arguments")),
        "the arity message names the shape: {msgs:?}"
    );
}
