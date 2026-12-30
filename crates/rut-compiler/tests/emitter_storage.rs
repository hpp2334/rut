//! Demand-driven emitter storage law: locals are colored by live interval,
//! scratch locals are allocated on demand and scoped per item, and wide field
//! loops / flat bodies emit without fixed capacity limits or per-item storage
//! growth.

use rut_compiler::{Compilation, Compiler, Manifest, ModuleSource, Spec, StagedPkg};
use wasmparser::{Parser, Payload};

fn compile(src: &str) -> Compilation {
    let spec = Spec::of("test", 0).expect("a package name");
    let mut compiler = Compiler::new();
    compiler.add_pkg(StagedPkg {
        spec: spec.clone(),
        files: vec![ModuleSource::root(src.to_string())],
        manifest: Manifest::lib("test", &[]),
        declared_by: None,
        engine_builtin: false,
    });
    compiler.compile(&spec)
}

fn emit(src: &str, what: &str) -> Vec<u8> {
    let out = compile(src);
    assert!(
        out.diags().is_empty(),
        "{what} diagnostics: {:?}",
        out.diags().iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    out.emit_wasm()
        .unwrap_or_else(|e| panic!("{what} emits: {e}"))
        .module
}

fn function_locals(module: &[u8]) -> Vec<u32> {
    let mut out = Vec::new();
    for payload in Parser::new(0).parse_all(module) {
        if let Payload::CodeSectionEntry(body) = payload.expect("valid wasm payload") {
            let mut count = 0u32;
            for local in body.get_locals_reader().expect("locals reader") {
                let (n, _) = local.expect("local declaration");
                count += n;
            }
            out.push(count);
        }
    }
    out
}

/// A named record with `fields` i64 fields, its full literal, and a use of
/// the first and last fields.
fn wide_record_source(name: &str, fields: usize) -> String {
    let mut src = format!("struct {name} {{\n");
    for i in 0..fields {
        src.push_str(&format!("    public f{i}: i64;\n"));
    }
    src.push_str("}\n");
    src.push_str("offer function main() -> i64 {\n");
    src.push_str(&format!("    let w = {name} {{\n"));
    for i in 0..fields {
        src.push_str(&format!("        f{i}: {i},\n"));
    }
    src.push_str("    };\n");
    src.push_str(&format!("    return w.f0 + w.f{};\n}}\n", fields - 1));
    src
}

#[test]
fn wide_250_field_record_emits() {
    let module = emit(&wide_record_source("Wide250", 250), "250-field record");
    assert!(!module.is_empty());
}

#[test]
fn wide_300_field_record_and_wire_use_emit() {
    let mut src = String::new();
    src.push_str("struct Wide300 {\n");
    for i in 0..300 {
        src.push_str(&format!("    public f{i}: i64;\n"));
    }
    src.push_str("}\n");
    // A small crossing shape exercises the wire adapter / host packet path
    // beside the wide record (a wide tuple itself caps at 16 shape nodes).
    src.push_str("export host function sink(t: (i64, i64, i64, i64)) -> i64;\n");
    src.push_str("function inspect(v: Wide300) -> i64 {\n");
    src.push_str("    return v.f0 + v.f299;\n}\n");
    src.push_str("offer function main() -> i64 {\n");
    src.push_str("    let w = Wide300 {\n");
    for i in 0..300 {
        src.push_str(&format!("        f{i}: {i},\n"));
    }
    src.push_str("    };\n");
    src.push_str("    return sink((0, 1, 2, 3)) + inspect(w);\n");
    src.push_str("}\n");
    let module = emit(&src, "300-field record");
    assert!(!module.is_empty());
}

#[test]
fn wide_nested_record_emits() {
    let mut src = String::new();
    src.push_str("struct Leaf {\n");
    for i in 0..128 {
        src.push_str(&format!("    public v{i}: i64;\n"));
    }
    src.push_str("}\n");
    src.push_str("struct Outer {\n");
    src.push_str("    public inner: Leaf;\n");
    for i in 0..64 {
        src.push_str(&format!("    public f{i}: i64;\n"));
    }
    src.push_str("}\n");
    src.push_str("offer function main() -> i64 {\n");
    src.push_str("    let o = Outer {\n");
    src.push_str("        inner: Leaf {\n");
    for i in 0..128 {
        src.push_str(&format!("            v{i}: {i},\n"));
    }
    src.push_str("        },\n");
    for i in 0..64 {
        src.push_str(&format!("        f{i}: {i},\n"));
    }
    src.push_str("    };\n");
    src.push_str("    return o.inner.v127 + o.f63;\n}\n");
    let module = emit(&src, "nested wide record");
    assert!(!module.is_empty());
}

fn flat_source(statements: usize, elements: usize) -> String {
    let mut src = String::from("offer function main() -> i64 {\n");
    src.push_str("    let acc: i64 = 0;\n");
    for _ in 0..statements {
        src.push_str("    acc = acc + 1;\n");
    }
    src.push_str("    let arr: [i64] = [");
    for i in 0..elements {
        if i > 0 {
            src.push_str(", ");
        }
        src.push_str(&(i % 97).to_string());
    }
    src.push_str("];\n");
    src.push_str("    return acc + arr[0];\n}\n");
    src
}

#[test]
fn flat_program_locals_are_bounded_and_growth_is_linear() {
    let small = emit(&flat_source(500, 1250), "500 statements / 1250 elements");
    let mid = emit(&flat_source(1000, 2500), "1000 statements / 2500 elements");
    let large = emit(&flat_source(2000, 5000), "2000 statements / 5000 elements");

    for (label, module) in [
        ("500/1250", &small),
        ("1000/2500", &mid),
        ("2000/5000", &large),
    ] {
        let locals = function_locals(module);
        assert!(
            !locals.is_empty(),
            "{label}: emitted module has a function body"
        );
        let max = *locals.iter().max().expect("at least one function");
        assert!(
            max <= 128,
            "{label}: max function locals {max} is not bounded (not thousands)"
        );
    }

    let d1 = mid.len().saturating_sub(small.len());
    let d2 = large.len().saturating_sub(mid.len());
    assert!(d1 > 0 && d2 > 0, "fixture growth is positive: {d1}, {d2}");
    assert!(
        d2 <= 3 * d1 + 4096,
        "module growth is not linear: delta(500->1000)={d1}, delta(1000->2000)={d2}"
    );
}
