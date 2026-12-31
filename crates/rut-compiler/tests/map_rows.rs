//! The map type's public compile laws: shapes compile cleanly and emit,
//! and key admission refuses non-keyed types at a spanned diagnostic.

mod common;
use common::TestPkg;
use rut_compiler::{Compilation, Spec};

fn compile(body: &str) -> Compilation {
    let spec = Spec::new("test", 0);
    let pkg = TestPkg::new("test", 0, body);
    common::compile(&[pkg], &spec)
}

fn diag_msgs(out: &Compilation) -> Vec<&str> {
    out.diags().iter().map(|d| d.message.as_str()).collect()
}

/// Equal and distinct `map` shapes compile and emit one validated module.
#[test]
fn map_shapes_compile_and_emit() {
    let out = compile(
        "function a(m: map<string, int32>) {}\n\
         function b(m: map<string, int32>) {}\n\
         function c(m: map<bytes, ?int32>) {}\n",
    );
    assert!(
        out.diags().is_empty(),
        "the map signature shapes compile clean: {:?}",
        diag_msgs(&out)
    );
    let emitted = out.emit_wasm().expect("map shapes emit");
    assert!(emitted.module.len() > 8);
}

/// A refused key kind is a spanned diagnostic naming the admission law
/// and the offending type; admitted keys compile clean.
#[test]
fn map_key_admission_is_a_spanned_diag() {
    let out = compile("function keep(m: map<float64, int32>) {}\n");
    let diag = out
        .diags()
        .iter()
        .find(|d| d.message.contains("map keys are the integer primitives"))
        .unwrap_or_else(|| panic!("the float key is refused: {:?}", diag_msgs(&out)));
    assert!(
        diag.message.contains("`float64`"),
        "the refusal names the offending type: {}",
        diag.message
    );
    assert!(
        diag.end > diag.start,
        "the refusal carries a source span: {}..{}",
        diag.start,
        diag.end
    );

    let out = compile("function keep(m: map<nil, int32>) {}\n");
    let diag = out
        .diags()
        .iter()
        .find(|d| d.message.contains("map keys are the integer primitives"))
        .unwrap_or_else(|| panic!("the nil key is refused: {:?}", diag_msgs(&out)));
    assert!(
        diag.message.contains("`nil`"),
        "the refusal names the offending type: {}",
        diag.message
    );
    assert!(
        diag.end > diag.start,
        "the refusal carries a source span: {}..{}",
        diag.start,
        diag.end
    );

    for body in [
        "function keep(m: map<string, int32>) {}\n",
        "function keep(m: map<uint64, int32>) {}\n",
    ] {
        let out = compile(body);
        assert!(
            out.diags().is_empty(),
            "an admitted key compiles clean ({body:?}): {:?}",
            diag_msgs(&out)
        );
        assert!(out.emit_wasm().is_ok(), "a clean compile emits a module");
    }
}
