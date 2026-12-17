//! The scope budget's falsifier (the id law's acceptance pin): a graph
//! mounting past `MAX_SCOPE` (4095) refuses through the public compile
//! door with the budget diagnostic naming the ceiling, and produces no
//! program.

use rut_compiler::{Compiler, Manifest, Mounted};

#[test]
fn the_scope_budget_refuses_at_the_sentinel_scope() {
    let leaf_count = rut_ir::id::MAX_SCOPE as usize;
    let leaf_specs: Vec<String> = (0..leaf_count).map(|i| format!("leaf{i}")).collect();
    let mut compiler = Compiler::new();
    for spec in &leaf_specs {
        compiler
            .mount(Mounted {
                spec: spec.clone(),
                body: "pub fn f() -> i64 {\n    return 0;\n}\n".to_string(),
                manifest: Manifest::lib(spec, &[]),
                ..Default::default()
            })
            .expect("a legal leaf mount");
    }
    let mut body = String::new();
    for spec in &leaf_specs {
        body.push_str(&format!("use {spec}::{{ f }};\n"));
    }
    let deps: Vec<&str> = leaf_specs.iter().map(String::as_str).collect();
    compiler
        .mount(Mounted {
            spec: "root".to_string(),
            body,
            manifest: Manifest::lib("root", &deps),
            ..Default::default()
        })
        .expect("a legal root mount");

    let out = compiler.compile("root");
    assert!(out.program.is_none(), "the graph refuses past the budget");
    assert!(
        out.diags.iter().any(|d| d
            .msg
            .contains("the module graph exceeds the scope budget (4095)")),
        "the refusal names the budget: {:?}",
        out.diags
    );
}
