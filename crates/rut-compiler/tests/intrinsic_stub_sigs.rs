//! The stub-signature law's pin: a bodiless member's signature resolves
//! under its instantiation's substitution. Before the law, every compile
//! recorded three `unknown type `T`` diagnostics for builtin's `Weak<T>`
//! and dropped them at the unit door, and every linked program shipped two
//! junk rows (`?<err>`, `Weak<<err>>`) at the tail of builtin's block.

use rut_compiler::GraphOutput;

/// One source pkg over the auto core — the linked graph (the load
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

/// Every row of the table past the boot rows, spelled `row: name` —
/// the boot rows carry the one legitimate `<err>` poison row.
fn err_rows_outside_boot(program: &rut_ir::program::Program) -> Vec<String> {
    program
        .types
        .rows
        .iter()
        .enumerate()
        .skip(rut_ir::types::BOOT_LEN as usize)
        .filter(|(_, row)| row.name.text.contains("<err>"))
        .map(|(i, row)| format!("row {i}: {}", row.name.text))
        .collect()
}

const TILE: &str = "struct Tile { public n: i32 = 0; }\n";

#[test]
fn a_generic_intrinsic_members_stub_resolves_under_its_substitution() {
    let out = compile("offer function main() -> i32 {\n    return 0;\n}\n");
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
        "{TILE}import {{ Weak }} from \"builtin\";\n\
         function watch<T>(v: T) -> Weak<T> {{\n\
         \x20   return Weak::new(v);\n\
         }}\n\
         offer function main() -> i32 {{\n\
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
        "the generic member's carried signature resolves without a junk row",
    );
    for host in ["builtin::weak_new", "builtin::weak_upgrade"] {
        let f = program
            .funcs
            .iter()
            .find(|f| f.host.as_deref() == Some(host))
            .unwrap_or_else(|| panic!("the NativeEntry host row `{host}` ships"));
        assert!(f.code.is_empty(), "`{host}` is an EngineNative body");
    }
}

#[test]
fn the_plain_intrinsic_member_lowers_to_its_engine_native_row() {
    let out = compile(
        "import { StackTrace } from \"builtin\";\n\
         offer function main() -> i32 {\n\
         \x20   let t = StackTrace::capture();\n\
         \x20   return t.len();\n\
         }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let program = out.program.expect("a linked program");
    // The declaration-stub model is gone: every StackTrace member lowers
    // through the NativeEntry table (`capture` is Mint, `len` is
    // SlotHost), and the synthesized EngineNative rows carry the table's
    // wire signature with no stub body.
    assert!(
        program
            .funcs
            .iter()
            .all(|f| !f.name.starts_with("StackTrace$")),
        "no declaration-stub row ships"
    );
    let capture = program
        .funcs
        .iter()
        .find(|f| f.host.as_deref() == Some("builtin::capture_stacktrace"))
        .expect("the capture Mint host row ships under its registration");
    assert_eq!(capture.name.as_ref(), "builtin::capture_stacktrace");
    assert!(capture.params.is_empty(), "{:?}", capture.params);
    assert_eq!(capture.ret, rut_ir::types::TY_OPAQUE);
    assert!(capture.code.is_empty(), "EngineNative rows are bodyless");
    let len = program
        .funcs
        .iter()
        .find(|f| f.host.as_deref() == Some("builtin::trace_len"))
        .expect("the len SlotHost host row ships under its registration");
    assert_eq!(len.name.as_ref(), "builtin::trace_len");
    assert_eq!(len.params, vec![rut_ir::types::TY_OPAQUE]);
    assert_eq!(len.ret, rut_ir::types::TY_I32);
    assert!(len.code.is_empty(), "EngineNative rows are bodyless");
}
