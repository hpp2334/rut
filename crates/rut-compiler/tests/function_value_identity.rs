//! Pins for the canonical named-function value: a named function's value is
//! one closure object held in a per-instance wasm global (validated by
//! `rut-wasmcheck`), closure expressions keep minting fresh objects, and a
//! top-level function stays a capture-free direct body over the existing
//! `FnValue` wrapper.

mod common;
use common::TestPkg;
use rut_compiler::{Compilation, Emitted, Spec};

use rut_abi::layout::STATIC_BASE;
use rut_abi::static_data::{header_offset, type_desc_offset, STATIC_DATA_MAGIC, TYPE_DESC_BYTES};

fn key(name: &str) -> Spec {
    Spec::new(name, 0)
}

fn compile(src: &str) -> Compilation {
    let pkg = TestPkg::new("app", 0, src);
    common::compile(&[pkg], &key("app"))
}

fn emit_ok(compiled: &Compilation) -> Emitted {
    assert!(compiled.diags().is_empty(), "{:?}", compiled.diags());
    compiled.emit_wasm().expect("the clean program emits")
}

fn validate(emitted: &Emitted) {
    rut_wasmcheck::validate_guest(
        &emitted.module,
        rut_wasmcheck::GuestExpectations::new(emitted.static_end, emitted.table_size)
            .require_static_header(),
    )
    .expect("emitted guest passes the guest validator");
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SeenOp {
    Call(u32),
    GlobalGet(u32),
    GlobalSet(u32),
    I32Eqz,
    If,
    Other,
}

struct ModuleShape {
    types: Vec<(usize, usize)>,
    import_func_names: Vec<String>,
    func_type_indices: Vec<u32>,
    /// (content type is i32, mutable, init is i32.const 0)
    globals: Vec<(bool, bool, bool)>,
    bodies: Vec<Vec<SeenOp>>,
    table_funcs: Vec<u32>,
}

fn module_shape(module: &[u8]) -> ModuleShape {
    let mut shape = ModuleShape {
        types: Vec::new(),
        import_func_names: Vec::new(),
        func_type_indices: Vec::new(),
        globals: Vec::new(),
        bodies: Vec::new(),
        table_funcs: Vec::new(),
    };
    for payload in wasmparser::Parser::new(0).parse_all(module) {
        match payload.expect("emitted module parses") {
            wasmparser::Payload::TypeSection(sec) => {
                shape.types = sec
                    .into_iter_err_on_gc_types()
                    .map(|t| {
                        let t = t.expect("function type");
                        (t.params().len(), t.results().len())
                    })
                    .collect();
            }
            wasmparser::Payload::ImportSection(sec) => {
                for imp in sec {
                    let imp = imp.expect("import");
                    if matches!(&imp.ty, wasmparser::TypeRef::Func(_)) {
                        shape.import_func_names.push(imp.name.to_string());
                    }
                }
            }
            wasmparser::Payload::FunctionSection(sec) => {
                for type_idx in sec {
                    shape
                        .func_type_indices
                        .push(type_idx.expect("function type index"));
                }
            }
            wasmparser::Payload::GlobalSection(sec) => {
                for global in sec {
                    let global = global.expect("global");
                    let mut reader = global.init_expr.get_operators_reader();
                    let init_zero = match reader.read().expect("global init") {
                        wasmparser::Operator::I32Const { value } => value == 0,
                        other => panic!("emitted guest global init is i32.const, got {other:?}"),
                    };
                    shape.globals.push((
                        global.ty.content_type == wasmparser::ValType::I32,
                        global.ty.mutable,
                        init_zero,
                    ));
                }
            }
            wasmparser::Payload::ElementSection(sec) => {
                for elem in sec {
                    let elem = elem.expect("element");
                    match elem.items {
                        wasmparser::ElementItems::Functions(funcs) => {
                            for f in funcs {
                                shape.table_funcs.push(f.expect("table function index"));
                            }
                        }
                        wasmparser::ElementItems::Expressions(..) => {
                            panic!("emitted guest table is a function-index list")
                        }
                    }
                }
            }
            wasmparser::Payload::CodeSectionEntry(body) => {
                let mut ops = Vec::new();
                let mut reader = body.get_operators_reader().expect("body operators");
                while !reader.eof() {
                    ops.push(match reader.read().expect("operator") {
                        wasmparser::Operator::Call { function_index } => {
                            SeenOp::Call(function_index)
                        }
                        wasmparser::Operator::GlobalGet { global_index } => {
                            SeenOp::GlobalGet(global_index)
                        }
                        wasmparser::Operator::GlobalSet { global_index } => {
                            SeenOp::GlobalSet(global_index)
                        }
                        wasmparser::Operator::I32Eqz => SeenOp::I32Eqz,
                        wasmparser::Operator::If { .. } => SeenOp::If,
                        _ => SeenOp::Other,
                    });
                }
                shape.bodies.push(ops);
            }
            _ => {}
        }
    }
    shape
}

fn func_sig(shape: &ModuleShape, wasm_func_index: u32) -> (usize, usize) {
    let import_funcs = shape.import_func_names.len() as u32;
    assert!(
        wasm_func_index >= import_funcs,
        "defined function index {wasm_func_index} is after {import_funcs} function imports"
    );
    let local = (wasm_func_index - import_funcs) as usize;
    let type_idx = shape.func_type_indices[local];
    shape.types[type_idx as usize]
}

fn runtime_call_count(shape: &ModuleShape, name: &str) -> usize {
    let import = shape
        .import_func_names
        .iter()
        .position(|n| n == name)
        .unwrap_or_else(|| panic!("emitted guest imports {name}"));
    let import = import as u32;
    shape
        .bodies
        .iter()
        .flatten()
        .filter(|op| **op == SeenOp::Call(import))
        .count()
}

fn data_image(module: &[u8]) -> Vec<u8> {
    let mut image = Vec::new();
    for payload in wasmparser::Parser::new(0).parse_all(module) {
        if let wasmparser::Payload::DataSection(sec) = payload.expect("module parses") {
            for data in sec {
                let data = data.expect("data segment");
                assert!(
                    matches!(data.kind, wasmparser::DataKind::Active { .. }),
                    "emitted guest data segment is active"
                );
                image.extend_from_slice(data.data);
            }
        }
    }
    assert!(!image.is_empty(), "emitted guest carries a static image");
    image
}

struct DescRow {
    name: String,
    field_count: u32,
}

fn static_descs(emitted: &Emitted) -> Vec<DescRow> {
    let image = data_image(&emitted.module);
    let u32_at =
        |at: usize| -> u32 { u32::from_le_bytes(image[at..at + 4].try_into().expect("u32 slice")) };
    assert_eq!(u32_at(header_offset::MAGIC), STATIC_DATA_MAGIC);
    let type_count = u32_at(header_offset::TYPE_COUNT) as usize;
    let types_off = u32_at(header_offset::TYPES_OFF);
    let names_off = u32_at(header_offset::NAMES_OFF);
    assert!(type_count > 0 && types_off >= STATIC_BASE);
    assert!(names_off >= STATIC_BASE);
    let mut rows = Vec::with_capacity(type_count);
    for i in 0..type_count {
        let base = (types_off - STATIC_BASE) as usize + i * TYPE_DESC_BYTES;
        let name_off = u32_at(base + type_desc_offset::NAME_OFF);
        let name_len = u32_at(base + type_desc_offset::NAME_LEN) as usize;
        let field_count = u32_at(base + type_desc_offset::FIELD_COUNT);
        let name = if name_len == 0 {
            String::new()
        } else {
            let at = (names_off - STATIC_BASE) as usize + name_off as usize;
            std::str::from_utf8(&image[at..at + name_len])
                .expect("descriptor name is utf-8")
                .to_string()
        };
        rows.push(DescRow { name, field_count });
    }
    rows
}

fn closure_descs(descs: &[DescRow]) -> Vec<&DescRow> {
    descs
        .iter()
        .filter(|d| d.name.starts_with("Closure#"))
        .collect()
}

#[test]
fn named_function_value_is_one_canonical_global() {
    let emitted = emit_ok(&compile(
        "function add(x: int32) -> int32 { return x + 1; }\n\
         offer function main() -> int32 {\n\
             let a = add;\n\
             let b = add;\n\
             return a(1) + b(2);\n\
         }\n",
    ));
    validate(&emitted);
    let shape = module_shape(&emitted.module);
    assert_eq!(
        shape.globals,
        vec![(true, true, true)],
        "one i32 global at 0"
    );
    let guarded_sites: usize = shape
        .bodies
        .iter()
        .map(|ops| {
            ops.windows(3)
                .filter(|w| matches!(w, [SeenOp::GlobalGet(2), SeenOp::I32Eqz, SeenOp::If]))
                .count()
        })
        .sum();
    assert_eq!(
        guarded_sites, 2,
        "both reads of `add` guard the same canonical global"
    );
    assert!(
        runtime_call_count(&shape, "rut_runtime_value_new") >= 1,
        "the canonical object is minted through rut_runtime_value_new"
    );
}

#[test]
fn closure_literals_and_direct_calls_emit_no_fnvalue_globals() {
    let emitted = emit_ok(&compile(
        "function double(x: int32) -> int32 { return x * 2; }\n\
         offer function main() -> int32 {\n\
             let f: function(int32) -> int32 = function (y: int32) -> int32 { return double(y); };\n\
             return f(2) + double(3);\n\
         }\n",
    ));
    validate(&emitted);
    let shape = module_shape(&emitted.module);
    assert!(
        shape.globals.is_empty(),
        "direct calls and lambda literals need no canonical fn-value globals"
    );
}

#[test]
fn distinct_fnvalue_targets_get_distinct_globals() {
    let emitted = emit_ok(&compile(
        "function add(x: int32) -> int32 { return x + 1; }\n\
         function inc(x: int32) -> int32 { return x + 2; }\n\
         offer function main() -> int32 {\n\
             let a = add;\n\
             let b = inc;\n\
             let c = add;\n\
             return a(1) + b(2) + c(3);\n\
         }\n",
    ));
    validate(&emitted);
    let shape = module_shape(&emitted.module);
    assert_eq!(
        shape.globals.len(),
        2,
        "one canonical closure global per distinct fn-value target"
    );
}

#[test]
fn top_level_function_is_a_capture_free_direct_body() {
    let emitted = emit_ok(&compile(
        "const K = 5;\n\
         function helper(x: int32) -> int32 { return x + 1; }\n\
         function top(x: int32) -> int32 {\n\
             let g = helper;\n\
             return helper(x) + g(x) + K;\n\
         }\n\
         function use_top() -> int32 {\n\
             let h: function(int32) -> int32 = top;\n\
             return h(2);\n\
         }\n\
         offer function main() -> int32 {\n\
             let f: function(int32) -> int32 = top;\n\
             return use_top() + f(4);\n\
         }\n",
    ));
    validate(&emitted);
    let shape = module_shape(&emitted.module);
    let descs = static_descs(&emitted);
    assert!(
        !descs.iter().any(|d| d.name.starts_with("#cell@")),
        "a top-level function never mints a capture cell: {:?}",
        descs.iter().map(|d| &d.name).collect::<Vec<_>>()
    );
    let closures = closure_descs(&descs);
    assert_eq!(closures.len(), 2, "helper and top each have one descriptor");
    for closure in closures {
        assert_eq!(
            closure.field_count, 1,
            "the canonical closure descriptor has only the table field"
        );
    }
    assert_eq!(
        shape.globals.len(),
        2,
        "helper and top each have one global"
    );
    // Each FnValue wrapper ignores its leading closure slot and calls a direct
    // body whose signature has no closure-slot parameter.
    assert_eq!(shape.table_funcs.len(), 2);
    for &wrapper in &shape.table_funcs {
        let wrapper_sig = func_sig(&shape, wrapper);
        let local = (wrapper - shape.import_func_names.len() as u32) as usize;
        let calls: Vec<u32> = shape.bodies[local]
            .iter()
            .filter_map(|op| match op {
                SeenOp::Call(target) if *target >= shape.import_func_names.len() as u32 => {
                    Some(*target)
                }
                _ => None,
            })
            .collect();
        assert_eq!(calls.len(), 1, "the FnValue wrapper calls one direct body");
        let direct_sig = func_sig(&shape, calls[0]);
        assert_eq!(
            direct_sig.0 + 1,
            wrapper_sig.0,
            "the direct body takes no hidden closure-slot parameter"
        );
        assert_eq!(direct_sig.1, wrapper_sig.1);
    }
}

#[test]
fn nested_closure_expression_still_captures_its_locals() {
    let emitted = emit_ok(&compile(
        "function make_add(x: int32) -> function() -> int32 {\n\
             let y = x + 1;\n\
             return function () -> int32 { return y; };\n\
         }\n\
         offer function main() -> int32 {\n\
             let f = make_add(4);\n\
             return f();\n\
         }\n",
    ));
    validate(&emitted);
    let shape = module_shape(&emitted.module);
    assert!(
        shape.globals.is_empty(),
        "only named function values take canonical globals"
    );
    let descs = static_descs(&emitted);
    assert!(
        descs.iter().any(|d| d.name.starts_with("#cell@")),
        "the nested closure mints a capture cell: {:?}",
        descs.iter().map(|d| &d.name).collect::<Vec<_>>()
    );
    let closures = closure_descs(&descs);
    assert!(
        closures.iter().any(|d| d.field_count == 2),
        "the nested closure descriptor carries the table plus one capture field: {:?}",
        closures
            .iter()
            .map(|d| (&d.name, d.field_count))
            .collect::<Vec<_>>()
    );
}
