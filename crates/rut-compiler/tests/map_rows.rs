//! The map type's public compile laws: shapes compile cleanly and emit,
//! and key admission refuses non-keyed types at a spanned diagnostic.

use rut_compiler::{Compilation, Compiler, Manifest, ModuleSource, Spec, StagedPkg};

fn compile(body: &str) -> Compilation {
    let spec = Spec::of("test", 0).expect("a package name");
    let mut compiler = Compiler::new();
    compiler.add_pkg(StagedPkg {
        spec: spec.clone(),
        files: vec![ModuleSource::root(body.to_string())],
        manifest: Manifest::lib("test", &[]),
        declared_by: None,
        engine_builtin: false,
    });
    compiler.compile(&spec)
}

fn diag_msgs(out: &Compilation) -> Vec<&str> {
    out.diags().iter().map(|d| d.msg.as_str()).collect()
}

/// Equal and distinct `map` shapes compile and emit one validated module.
#[test]
fn map_shapes_compile_and_emit() {
    let out = compile(
        "function a(m: map<str, i32>) {}\n\
         function b(m: map<str, i32>) {}\n\
         function c(m: map<bytes, ?i32>) {}\n",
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
    let out = compile("function keep(m: map<f64, i32>) {}\n");
    let diag = out
        .diags()
        .iter()
        .find(|d| d.msg.contains("map keys are the integer primitives"))
        .unwrap_or_else(|| panic!("the float key is refused: {:?}", diag_msgs(&out)));
    assert!(
        diag.msg.contains("`f64`"),
        "the refusal names the offending type: {}",
        diag.msg
    );
    assert!(
        diag.end > diag.start,
        "the refusal carries a source span: {}..{}",
        diag.start,
        diag.end
    );

    let out = compile("function keep(m: map<nil, i32>) {}\n");
    let diag = out
        .diags()
        .iter()
        .find(|d| d.msg.contains("map keys are the integer primitives"))
        .unwrap_or_else(|| panic!("the nil key is refused: {:?}", diag_msgs(&out)));
    assert!(
        diag.msg.contains("`nil`"),
        "the refusal names the offending type: {}",
        diag.msg
    );
    assert!(
        diag.end > diag.start,
        "the refusal carries a source span: {}..{}",
        diag.start,
        diag.end
    );

    for body in [
        "function keep(m: map<str, i32>) {}\n",
        "function keep(m: map<u64, i32>) {}\n",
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
