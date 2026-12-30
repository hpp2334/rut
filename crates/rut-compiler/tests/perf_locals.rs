//! Local-slot lowering law: only bindings captured by a nested child get a
//! heap `CaptureCell`; every other binding is a plain local slot, so a body
//! with many uncaptured locals emits no runtime cell allocations or field
//! accesses and grows linearly with a small per-local byte budget.

use rut_compiler::{Compilation, Compiler, Manifest, ModuleSource, Spec, StagedPkg};
use wasmparser::{Operator, Parser, Payload, TypeRef};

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

fn emitted_module(out: &Compilation, what: &str) -> Vec<u8> {
    assert!(
        out.diags().is_empty(),
        "{what} diagnostics: {:?}",
        out.diags().iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    out.emit_wasm()
        .unwrap_or_else(|e| panic!("{what} emits: {e}"))
        .module
}

/// `offer function main() -> i32` with `n` untyped-`i32` locals, each read
/// once by a bare expression statement.
fn locals_source(n: usize) -> String {
    let mut src = String::from("offer function main() -> i32 {\n");
    for i in 0..n {
        src.push_str(&format!("    let v{i} = {i};\n    v{i};\n"));
    }
    src.push_str("    return 0;\n}\n");
    src
}

fn call_count(module: &[u8], wanted: &[&str]) -> usize {
    let mut func_names: Vec<String> = Vec::new();
    let mut count = 0usize;
    for payload in Parser::new(0).parse_all(module) {
        match payload.expect("valid wasm payload") {
            Payload::ImportSection(reader) => {
                for import in reader {
                    let import = import.expect("valid import");
                    if matches!(import.ty, TypeRef::Func(_)) {
                        func_names.push(import.name.to_string());
                    }
                }
            }
            Payload::CodeSectionEntry(body) => {
                let mut ops = body
                    .get_operators_reader()
                    .expect("operator reader for code body");
                while !ops.eof() {
                    if let Operator::Call { function_index } = ops.read().expect("valid operator") {
                        if let Some(name) = func_names.get(function_index as usize) {
                            if wanted.contains(&name.as_str()) {
                                count += 1;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    count
}

const CELL_CALLS: [&str; 3] = [
    "rut_runtime_value_new",
    "rut_runtime_value_field_get",
    "rut_runtime_value_field_set",
];

#[test]
fn uncaptured_locals_are_direct_slots_with_a_flat_size_budget() {
    let minimal = emitted_module(
        &compile("offer function main() -> i32 { return 0; }\n"),
        "minimal",
    );
    let hundred = emitted_module(&compile(&locals_source(100)), "100 locals");
    let two_hundred = emitted_module(&compile(&locals_source(200)), "200 locals");

    for (label, module) in [("100", &hundred), ("200", &two_hundred)] {
        let cells = call_count(module, &CELL_CALLS);
        assert_eq!(
            cells, 0,
            "{label}-local fixture lowered a local through a CaptureCell runtime call"
        );
    }

    let delta100 = hundred.len().saturating_sub(minimal.len());
    let delta200 = two_hundred.len().saturating_sub(minimal.len());
    assert!(
        delta200 <= 96 * 200,
        "200 locals grew {delta200} bytes over minimal ({} bytes/local; budget 96)",
        delta200 / 200
    );
    assert!(
        delta200 <= 2 * delta100 + 1024,
        "200-local delta {delta200} is not linear over 100-local delta {delta100}"
    );
}

#[test]
fn captured_binding_still_routes_through_a_heap_cell() {
    let out = compile(
        "offer function main() -> i32 {\n\
         let x = \"captured\";\n\
         let f = function() -> str { return x; };\n\
         let _ = f();\n\
         return 0;\n\
         }\n",
    );
    let module = emitted_module(&out, "captured ref");
    let cells = call_count(&module, &CELL_CALLS);
    assert!(
        cells > 0,
        "a captured ref binding must still live in a heap CaptureCell"
    );
}
