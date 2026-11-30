//! The `str` members `code_at`/`starts_with` (the sequence vocabulary
//! that survived the ambient-vocabulary flip — the fused host-side
//! `scan` member retired with it; json now walks codepoints in-language
//! through its own `class_scan` helper). The tests pin the members'
//! semantics over ASCII and non-ASCII text. (The builder half of the
//! old phase's surface left core
//! with the host strbuild pkg — `strbuild_pkg.rs` pins it now.)

use rut_ast::parser::Mode;

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
#[allow(dead_code)] // not every suite in this file needs both lanes
fn compiled(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src, Mode::Impl).build())
            .build()
            .compile(),
    )
}

/// [`compiled`] with calc offered: core auto-rides, `calc` is an
/// ordinary pkg).
#[allow(dead_code)]
fn compiled_std(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            // the root DECLARES its calc use (the structural form; the
            // offer stays the walked tree pkg)
            .bundle(
                rut_driver::BundleBuilder::module(spec, src, Mode::Impl)
                    .manifest(rut_driver::Manifest::lib(spec, &["calc_host"]))
                    .pkg(
                        rut_native::tree_pkg("calc_host")
                            .expect("the toolchain tree's rut/calc_host"),
                    )
                    .build(),
            )
            .build()
            .compile(),
    )
}

fn graph_of(c: Result<rut_driver::Compiled, rut_driver::RunError>) -> rut_driver::GraphOutput {
    match c {
        Ok(c) => c.graph,
        Err(e) => rut_driver::GraphOutput {
            diags: vec![rut_lexer::diag::Diag::new(
                rut_lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compile(src: &str) -> rut_driver::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src, Mode::Impl).build())
        .build()
        .compile()
    {
        Ok(c) => c.graph,
        Err(e) => rut_driver::GraphOutput {
            diags: vec![rut_lexer::diag::Diag::new(
                rut_lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

fn run_main(src: &str) -> i32 {
    let out = compile(src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = rut_core::link::flatten(out.program.expect("program"));
    rut_vm::verify::verify(&prog).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(50_000_000),
        heap_limit_bytes: Some(64 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("run")
}

fn assert_ok(src: &str) {
    let code = run_main(src);
    assert_eq!(code, 0, "main returned {code}; source:\n{src}");
}

#[test]
fn code_at_reads_the_codepoint_at_an_index() {
    assert_ok(
        "entry fn main() -> i32 {
    let s = \"a\\u{1F600}b\"; // ascii, astral, ascii
    if (s.code_at(0) != 0x61) { return 1; }
    if (s.code_at(1) != 0x1F600) { return 2; }
    if (s.code_at(2) != 0x62) { return 3; }
    if (s.code_at(s.len() - 1) != 0x62) { return 4; }
    return 0;
}",
    );
}

#[test]
fn starts_with_tests_the_prefix_at_the_string_start() {
    // one argument: the test runs at offset 0. Offset cases spell the
    // window (`slice(pos, len)`) — the old `from` parameter retired
    // with the fused scan member (the ambient-vocabulary flip).
    assert_ok(
        "entry fn main() -> i32 {
    let s = \"true false null\";
    if (!s.starts_with(\"true\")) { return 1; }
    if (s.starts_with(\"true false nullx\")) { return 2; } // head longer than the text
    if (!s.starts_with(\"\")) { return 3; }                // empty head at the start
    let at5 = s.slice(5, s.len());
    if (!at5.starts_with(\"false\")) { return 4; }
    if (at5.starts_with(\"true\")) { return 5; }
    let at11 = s.slice(11, s.len());
    if (!at11.starts_with(\"null\")) { return 6; }
    if (at11.starts_with(\"nullish\")) { return 7; }       // head longer than the rest
    let n = \"\\u{e9}cole\";
    if (!n.starts_with(\"\\u{e9}co\")) { return 8; }
    if (!n.slice(2, n.len()).starts_with(\"ole\")) { return 9; }
    if (n.slice(1, n.len()).starts_with(\"olx\")) { return 10; }
    return 0;
}",
    );
}
