//! Wasm lowering/emission depth guards: deep expressions and statements
//! refuse with one ordinary `nesting too deep` compile error, never a
//! host stack overflow, while expressions within the shared cap emit.

use rut_ast::lexer::MAX_DEPTH;
use rut_compiler::{Compilation, Compiler, Manifest, ModuleSource, Spec, StagedPkg};

fn spec(name: &str) -> Spec {
    Spec::of(name, 0).expect("a package name")
}

fn program(body: &str) -> String {
    format!("offer function main() -> i32 {{\n{body}\n}}\n")
}

fn compile(src: &str) -> Compilation {
    let app = spec("nest");
    let mut compiler = Compiler::new();
    compiler.add_pkg(StagedPkg {
        spec: app.clone(),
        files: vec![ModuleSource::root(src.to_string())],
        manifest: Manifest::lib("nest", &[]),
        declared_by: None,
        engine_builtin: false,
    });
    compiler.compile(&app)
}

fn assert_refused(name: &str, src: &str) {
    let out = compile(src);
    let diag_depth = out.diags().iter().any(|d| d.msg == "nesting too deep");
    let emitted = out.emit_wasm();
    let emit_depth = match &emitted {
        Err(e) => e.to_string().contains("nesting too deep"),
        Ok(_) => false,
    };
    assert!(
        emitted.is_err(),
        "{name}: an over-depth program must not emit"
    );
    assert!(
        diag_depth || emit_depth,
        "{name}: want `nesting too deep`, got diags {:?}",
        out.diags().iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
}

fn assert_emits(name: &str, src: &str) {
    let out = compile(src);
    assert!(
        out.diags().is_empty(),
        "{name}: within-cap source must compile clean: {:?}",
        out.diags().iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    out.emit_wasm()
        .unwrap_or_else(|e| panic!("{name}: within-cap source must emit: {e}"));
}

#[test]
fn deep_if_chains_refuse_instead_of_aborting() {
    let body = format!(
        "{}{}{}",
        "if (true) { ".repeat(400),
        "return 1;",
        " }".repeat(400)
    );
    assert_refused("400 nested if", &program(&body));
}

#[test]
fn deep_loop_chains_refuse_instead_of_aborting() {
    let body = format!(
        "{}let x = 1;{}",
        "while (true) { ".repeat(400),
        " }".repeat(400)
    );
    assert_refused("400 nested while", &program(&body));

    let for_body = format!(
        "{}let x = 1;{}",
        "for (let i = 0; i < 1; i += 1) { ".repeat(200),
        " }".repeat(200)
    );
    assert_refused("200 nested for", &program(&for_body));
}

#[test]
fn deep_binary_chain_refuses_instead_of_aborting() {
    let body = format!("let x = {}1;\nreturn x;", "1 + ".repeat(999));
    assert_refused("1000-term +", &program(&body));
}

#[test]
fn deep_index_chain_refuses_instead_of_aborting() {
    let body = format!(
        "let a = [[1]];\nlet x = a{};\nreturn 0;",
        "[0]".repeat(1500)
    );
    assert_refused("1500 index chain", &program(&body));
}

#[test]
fn deep_statement_chain_refuses_instead_of_aborting() {
    // Deep block nesting through if/else-if statements and loop bodies.
    let body = format!(
        "{}let x = 1;{}",
        "if (true) { ".repeat(300),
        " }".repeat(300)
    );
    assert_refused("300 nested statement blocks", &program(&body));
}

#[test]
fn within_cap_deep_expressions_emit() {
    let nested = ((MAX_DEPTH as usize) - 2) / 2;
    let if_body = format!(
        "{}{}{}\nreturn 0;",
        "if (true) { ".repeat(nested),
        "return 1;",
        " }".repeat(nested)
    );
    assert_emits("within-cap nested if", &program(&if_body));

    let loop_body = format!(
        "let x = 1;\n{}let y = 1;{}\nreturn 0;",
        "while (x < 1) { ".repeat(nested),
        " }".repeat(nested)
    );
    assert_emits("within-cap nested while", &program(&loop_body));

    let terms = 40;
    let sum = format!("let x = {}1;\nreturn x;", "1 + ".repeat(terms - 1));
    assert_emits("within-cap binary chain", &program(&sum));

    let links = 20;
    let nested_arr = format!(
        "let a = {}1{};\nlet x = a{};\nreturn x;",
        "[".repeat(links),
        "]".repeat(links),
        "[0]".repeat(links)
    );
    assert_emits("within-cap index chain", &program(&nested_arr));
}
