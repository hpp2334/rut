//! The map type's public compile laws: equal structural shapes intern to
//! one `TypeTable` row, and key admission refuses non-keyed types at a
//! spanned diagnostic.

use rut_compiler::{Compiler, GraphOutput, Manifest, ModuleSource, Spec, StagedPkg};
use rut_ir::types::{TyKind, TypeId, TY_BYTES, TY_I32, TY_STR};

fn compile(body: &str) -> GraphOutput {
    let spec = Spec::of("test", 0).expect("a package name");
    let mut compiler = Compiler::new();
    compiler.load(StagedPkg {
        spec: spec.clone(),
        files: vec![ModuleSource::root(body.to_string())],
        manifest: Manifest::lib("test", &[]),
        declared_by: None,
        engine_builtin: false,
    });
    compiler.compile(&spec)
}

fn diag_msgs(out: &GraphOutput) -> Vec<&str> {
    out.diags.iter().map(|d| d.msg.as_str()).collect()
}

fn param_of(prog: &rut_ir::program::Program, name: &str) -> TypeId {
    prog.funcs
        .iter()
        .find(|f| f.name.as_ref() == name)
        .unwrap_or_else(|| panic!("fn {name} compiled"))
        .params[0]
}

/// Equal `map` shapes intern to one structural row across declarations,
/// while a different key or value shape keeps its own row.
#[test]
fn map_shapes_intern_to_one_structural_row() {
    let out = compile(
        "fn a(m: map<str, i32>) {}\n\
         fn b(m: map<str, i32>) {}\n\
         fn c(m: map<bytes, ?i32>) {}\n",
    );
    assert!(
        out.diags.is_empty(),
        "the map signature shapes compile clean: {:?}",
        diag_msgs(&out)
    );
    let prog = out.program.as_ref().expect("a program");
    let a = param_of(prog, "a");
    let b = param_of(prog, "b");
    let c = param_of(prog, "c");
    assert_eq!(a, b, "equal map shapes share one structural row");
    assert_ne!(a, c, "distinct map shapes keep distinct rows");

    let mut str_i32 = Vec::new();
    let mut bytes_opt_i32 = Vec::new();
    for (s, block) in prog.types.blocks.iter().enumerate() {
        let Some(block) = block else { continue };
        for (l, row) in block.rows.iter().enumerate() {
            let TyKind::Map { key, val } = &row.kind else {
                continue;
            };
            let id = TypeId::pack(s as u16, l as u32);
            if *key == TY_STR && *val == TY_I32 {
                str_i32.push(id);
            }
            if *key == TY_BYTES
                && matches!(
                    prog.types.kind(*val),
                    TyKind::Opt { elem } if *elem == TY_I32
                )
            {
                bytes_opt_i32.push(id);
            }
        }
    }
    assert_eq!(
        str_i32,
        vec![a],
        "exactly one `map<str, i32>` row, shared by a and b"
    );
    assert_eq!(
        bytes_opt_i32,
        vec![c],
        "exactly one `map<bytes, ?i32>` row, used by c"
    );
}

/// A refused key kind is a spanned diagnostic naming the admission law
/// and the offending type; admitted keys compile clean.
#[test]
fn map_key_admission_is_a_spanned_diag() {
    let out = compile("fn keep(m: map<f64, i32>) {}\n");
    let diag = out
        .diags
        .iter()
        .find(|d| d.msg.contains("map keys are the integer primitives"))
        .unwrap_or_else(|| panic!("the float key is refused: {:?}", diag_msgs(&out)));
    assert!(
        diag.msg.contains("`f64`"),
        "the refusal names the offending type: {}",
        diag.msg
    );
    assert!(
        diag.span.hi > diag.span.lo,
        "the refusal carries a source span: {:?}",
        diag.span
    );

    let out = compile("fn keep(m: map<nil, i32>) {}\n");
    let diag = out
        .diags
        .iter()
        .find(|d| d.msg.contains("map keys are the integer primitives"))
        .unwrap_or_else(|| panic!("the nil key is refused: {:?}", diag_msgs(&out)));
    assert!(
        diag.msg.contains("`nil`"),
        "the refusal names the offending type: {}",
        diag.msg
    );
    assert!(
        diag.span.hi > diag.span.lo,
        "the refusal carries a source span: {:?}",
        diag.span
    );

    for body in [
        "fn keep(m: map<str, i32>) {}\n",
        "fn keep(m: map<u64, i32>) {}\n",
    ] {
        let out = compile(body);
        assert!(
            out.diags.is_empty(),
            "an admitted key compiles clean ({body:?}): {:?}",
            diag_msgs(&out)
        );
        assert!(out.program.is_some(), "a clean compile yields a program");
    }
}
