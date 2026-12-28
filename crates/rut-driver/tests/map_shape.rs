//! Phase 1's map shape: `map<K, V>` is a type belonging to the language
//! vocabulary, so a field or signature that merely SPELLS it compiles
//! (the literal/index/call lowerings are later phases).

mod common;
#[test]
fn map_in_a_field_and_signature_compiles() {
    let src = r#"
struct Holder {
    ages: map<str, i32>;
}

function keep(m: map<str, i32>) -> map<str, i32> {
    return m;
}
"#;
    let compiled = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", src).build())
        .build()
        .compile()
        .expect("map in a field/signature compiles");
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .diags
            .is_empty(),
        "unexpected diags: {:?}",
        common::GraphOutput::from_compiled(compiled.clone()).diags
    );
}

#[test]
fn map_needs_two_type_arguments() {
    let src = "function keep(m: map<str>) {}";
    let compiled = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", src).build())
        .build()
        .compile()
        .expect("compile reports");
    let msgs: Vec<&str> = compiled.diags().iter().map(|d| d.msg.as_str()).collect();
    assert!(
        msgs.iter().any(|m| m.contains("two type arguments")),
        "the arity message names the shape: {msgs:?}"
    );
}
