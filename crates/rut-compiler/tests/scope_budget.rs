//! The scope budget's falsifier (the id law's acceptance pin): a graph
//! loading past `MAX_SCOPE` (4095) refuses through the public compile
//! door with the budget diagnostic naming the ceiling, and produces no
//! program.

use rut_compiler::{Compiler, Manifest, ModuleSource, Spec, StagedPkg};

#[test]
fn the_scope_budget_refuses_at_the_sentinel_scope() {
    let leaf_count = rut_ir::id::MAX_SCOPE as usize;
    let leaf_names: Vec<String> = (0..leaf_count).map(|i| format!("leaf{i}")).collect();
    let leaf_specs: Vec<Spec> = leaf_names
        .iter()
        .map(|name| Spec::of(name, 0).expect("a package name"))
        .collect();
    let mut compiler = Compiler::new();
    for (name, spec) in leaf_names.iter().zip(&leaf_specs) {
        compiler.load(StagedPkg {
            spec: spec.clone(),
            files: vec![ModuleSource::root(
                "pub fn f() -> i64 {\n    return 0;\n}\n".to_string(),
            )],
            manifest: Manifest::lib(name, &[]),
            declared_by: None,
            engine_builtin: false,
        });
    }
    let mut body = String::new();
    for name in &leaf_names {
        body.push_str(&format!("use {name}::{{ f }};\n"));
    }
    let deps: Vec<&str> = leaf_names.iter().map(String::as_str).collect();
    let root = Spec::of("root", 0).expect("a package name");
    compiler.load(StagedPkg {
        spec: root.clone(),
        files: vec![ModuleSource::root(body)],
        manifest: Manifest::lib("root", &deps),
        declared_by: None,
        engine_builtin: false,
    });

    let out = compiler.compile(&root);
    assert!(out.program.is_none(), "the graph refuses past the budget");
    assert!(
        out.diags.iter().any(|d| d
            .msg
            .contains("the module graph exceeds the scope budget (4095)")),
        "the refusal names the budget: {:?}",
        out.diags
    );
}
