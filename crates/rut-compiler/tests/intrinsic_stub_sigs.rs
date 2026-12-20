//! The stub-signature law's pin: a bodiless member's signature resolves
//! under its instantiation's substitution. Before the law, every compile
//! recorded three `unknown type `T`` diagnostics for builtin's `Weak<T>`
//! and dropped them at the unit door, and every linked program shipped two
//! junk rows (`?<err>`, `Weak<<err>>`) at the tail of builtin's block.

use rut_compiler::GraphOutput;

/// One source pkg over the auto core — the linked graph (the mount
/// `tests/param_trait_impls.rs` spells).
fn compile(src: &str) -> GraphOutput {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src).build())
        .build()
        .compile()
    {
        Ok(c) => c.graph,
        Err(e) => GraphOutput {
            diags: vec![rut_ast::lexer::diag::Diag::new(
                rut_ast::lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

/// Every row of every mounted block past the boot table, spelled
/// `scope: name` — the boot block (scope 0) carries the one legitimate
/// `<err>` poison row.
fn err_rows_outside_boot(program: &rut_ir::program::Program) -> Vec<String> {
    program
        .types
        .blocks
        .iter()
        .enumerate()
        .skip(1)
        .filter_map(|(scope, block)| {
            let rows = &block.as_ref()?.rows;
            Some(
                rows.iter()
                    .filter(|r| r.name.text.contains("<err>"))
                    .map(move |r| format!("scope {scope}: {}", r.name.text)),
            )
        })
        .flatten()
        .collect()
}

const TILE: &str = "struct Tile { pub n: i32 = 0; }\n";

#[test]
fn a_generic_intrinsic_members_stub_resolves_under_its_substitution() {
    let out = compile("offer fn main() -> i32 {\n    return 0;\n}\n");
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let program = out.program.expect("a linked program");
    assert_eq!(
        err_rows_outside_boot(&program),
        Vec::<String>::new(),
        "no junk <err> rows outside the boot block"
    );
}

#[test]
fn the_generic_path_instantiates_the_stub_per_concrete_type() {
    let src = format!(
        "{TILE}use builtin::{{ Weak }};\n\
         fn watch<T>(v: T) -> Weak<T> {{\n\
         \x20   return Weak::new(v);\n\
         }}\n\
         offer fn main() -> i32 {{\n\
         \x20   let t = Tile {{ n: 3 }};\n\
         \x20   let w = watch(t);\n\
         \x20   let b = w.upgrade();\n\
         \x20   if (b == nil) {{ return 0; }}\n\
         \x20   return b!.n;\n\
         }}\n"
    );
    let out = compile(&src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let program = out.program.expect("a linked program");
    assert_eq!(
        err_rows_outside_boot(&program),
        Vec::<String>::new(),
        "the seeded instantiation mints no junk row either"
    );
}

#[test]
fn a_plain_intrinsic_members_stub_keeps_its_declared_signature() {
    let out = compile(
        "use builtin::{ StackTrace };\n\
         offer fn main() -> i32 {\n\
         \x20   let t = StackTrace::capture();\n\
         \x20   return t.len();\n\
         }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let program = out.program.expect("a linked program");
    let trace = program
        .exports
        .inherents
        .iter()
        .find(|ih| program.types.type_at(ih.target).name.text.as_ref() == "StackTrace")
        .expect("StackTrace's inherent rows cross");
    let capture = trace
        .methods
        .iter()
        .find(|m| m.name.text.as_ref() == "capture")
        .expect("capture crosses");
    assert!(capture.params.is_empty(), "{:?}", capture.params);
    assert_eq!(
        program.types.type_at(capture.ret).name.text.as_ref(),
        "StackTrace"
    );
}
