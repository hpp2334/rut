//! `bytes::clone()` is GONE (the ambient-vocabulary flip): bytes is
//! immutable in the language, so the copy escape was meaningless —
//! every binding shares its cell, `==` is content equality, and
//! `bytes::concat` is the ONE materializer left. The pin here is the
//! diagnostic: the bare `b.clone()` spelling is an ordinary member
//! miss naming bytes' surviving members (`len`/`slice`); the codec
//! conversions live beside it as the gated free fns
//! (`codec_fns.rs` pins those).

use rut_ast::parser::Mode;

/// Compile-only harness: keeps the diagnostics (the old clone
/// behavior tests died with the member; the sharing law's run-time
/// proof lives in `bytes_pair.rs`).
fn compile_program(src: &str) -> rut_driver::ProgramOutput {
    let collection = rut_core::binary::Surface::default();
    rut_driver::compile_program(
        src,
        Mode::Impl,
        "test",
        1,
        &[
            (2, rut_core::binary::Surface::core(), "core".to_string()),
            (3, collection, "collection".to_string()),
        ],
    )
}

fn diags_of(src: &str) -> Vec<String> {
    compile_program(src)
        .diags
        .iter()
        .map(|d| d.msg.clone())
        .collect()
}

#[test]
fn clone_is_gone_and_the_miss_names_the_members() {
    let ds = diags_of(
        "entry fn main() -> i32 {\n\
             let a = bytes::from([1u8, 2, 3]);\n\
             let b = a.clone();\n\
             return b.len();\n\
         }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("`bytes` has no method `clone`") && d.contains("`len`/`slice`")),
        "the clone miss names bytes' surviving members: {ds:?}"
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("decode_utf8") && d.contains("gated free fns")),
        "the miss points at the gated codec replacements: {ds:?}"
    );
}

#[test]
fn concat_is_the_one_materializer_and_sharing_still_holds() {
    // the law that outlives the clone member: bindings SHARE the cell
    // (assignment never copies — two names, one buffer), and
    // materialization is `bytes::concat`'s job alone
    let ds = diags_of(
        "entry fn main() -> i32 {\n\
             let a = bytes::from([1u8]);\n\
             let b = a;\n\
             let j = bytes::concat(a, b);\n\
             return j.len();\n\
         }\n",
    );
    assert!(
        ds.is_empty(),
        "sharing + concat compile clean — no clone needed: {ds:?}"
    );
}
