//! The name world's read side (Law 2's `PkgScope`): the chain's one
//! question answers a qualified generic call from the binding laid at
//! bind, and the ladder's order IS the levels — a local shadows a
//! module const which shadows nothing a `use` bound in its own file,
//! and the terminal miss names the fix.
//!
//! Pins here:
//! - `a_qualified_generic_call_binds_at_bind`: `use calc::{ math }`
//!   then `math::id<i32>(41)` — the dependency module's generic-fn
//!   row was laid eagerly at bind (`lay_tree_generic_fns`, a body
//!   never binds), the owner compiles the instantiation's body, and
//!   the program runs;
//! - `a_local_shadows_a_module_const_and_the_order_is_the_levels`:
//!   one name on three levels — the body's local wins in its fn, the
//!   module const wins in its module's other fn, the used const wins
//!   in the file whose `use` bound it — and a dep export no `use`
//!   names spells the not-bound hint, not a plain unknown-name.

use rut_ast::Vis;
use rut_vm::interp::Vm;

fn mod_source(path: &str, vis: Vis, text: &str) -> rut_compiler::ModuleSource {
    rut_compiler::ModuleSource {
        path: path.to_string(),
        vis,
        text: text.to_string(),
        file: format!("{path}/mod.rut"),
    }
}

fn graph_of(c: Result<rut_driver::Compiled, rut_driver::RunError>) -> rut_compiler::GraphOutput {
    match c {
        Ok(c) => c.graph,
        Err(e) => rut_compiler::GraphOutput {
            diags: vec![rut_ast::lexer::diag::Diag::new(
                rut_ast::lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

/// One dependency package in the hand world: `(name, root source, its
/// `(path, vis, text)` module children)`.
type DepPkg<'a> = (&'a str, &'a str, Vec<(&'a str, Vis, &'a str)>);

/// A two-package world compiled at the consumer: `app_children` are
/// the consumer's own module rows, `deps` spell its manifest rows,
/// `extra` the dependency packages.
fn compile_app(
    app_src: &str,
    app_children: Vec<(&str, Vis, &str)>,
    deps: &[&str],
    extra: &[DepPkg<'_>],
) -> rut_compiler::GraphOutput {
    // the hand world declares loosely: every pkg names every other
    // (the law bounds uses by declarations, never declarations by uses)
    let mut heads: Vec<&str> = extra.iter().map(|(n, _, _)| *n).collect();
    heads.push("app");
    let mut program = rut_driver::Bundle::builder();
    for (name, root, children) in extra {
        let mut rows = std::collections::BTreeMap::new();
        for (path, vis, text) in children {
            rows.insert(path.to_string(), mod_source(path, *vis, text));
        }
        let own_heads: Vec<&str> = heads.iter().copied().filter(|h| *h != *name).collect();
        program = program.pkg(
            rut_driver::Pkg::builder(name, root)
                .children(rows)
                .manifest(rut_driver::Manifest::lib(name, &own_heads))
                .build(),
        );
    }
    let mut app_rows = std::collections::BTreeMap::new();
    for (path, vis, text) in app_children {
        app_rows.insert(path.to_string(), mod_source(path, vis, text));
    }
    program = program.pkg(
        rut_driver::Pkg::builder("app", app_src)
            .children(app_rows)
            .manifest(rut_driver::Manifest::lib("app", deps))
            .build(),
    );
    let out = rut_driver::Session::builder()
        .bundle(program.root("app").build())
        .build()
        .compile();
    graph_of(out)
}

fn run_offer<R: rut_vm::interp::Ret>(prog: rut_ir::program::Program, offer: &str) -> R {
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut vm = Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, R>(offer, ()).expect("run")
}

/// A dependency module's generic fn, called by qualified path with
/// explicit type arguments: the row binds at bind, the owner compiles
/// the body, the program runs.
#[test]
fn a_qualified_generic_call_binds_at_bind() {
    let out = compile_app(
        "use calc::{ math };\n\noffer fn main() -> i32 {\n    let x = math::id<i32>(41);\n    return x + 1;\n}\n",
        vec![],
        &["calc"],
        &[(
            "calc",
            "pub mod math;\n",
            vec![(
                "math",
                rut_ast::Vis::Pub,
                "pub fn id<T>(x: T) -> T {\n    return x;\n}\n",
            )],
        )],
    );
    assert!(out.diags.is_empty(), "diags: {:?}", out.diags);
    let prog = out.program.expect("linked program");
    // the owner's instantiation is in the program: one fn spells the
    // generic's name (the consumer minted no local copy — the stub
    // redirects to the owner's compiled body)
    let id_fns = prog
        .funcs
        .iter()
        .filter(|f| f.name.as_ref() == "id")
        .count();
    assert_eq!(
        id_fns,
        1,
        "the owner's body, once: {:?}",
        prog.funcs
            .iter()
            .map(|f| f.name.as_ref())
            .collect::<Vec<_>>()
    );
    assert_eq!(run_offer::<i32>(prog, "main"), 42);
}

/// One name on three levels: the local (level 0) wins in its fn, the
/// module const (level 2) wins in its module's fn, the used const
/// (level 1) wins where its file's `use` bound it — the used const
/// observed through a SECOND package's fn (a cross-package call rides
/// a stub, never a splice, so the observed value is that file's
/// binding).
#[test]
fn a_local_shadows_a_module_const_and_the_order_is_the_levels() {
    let out = compile_app(
        "const V: f64 = 20.0;\n\noffer fn main() -> f64 {\n    return probe::api::read() * 100.0f64 + read_const() * 10.0f64 + local();\n}\n\nfn read_const() -> f64 {\n    return V;\n}\n\nfn local() -> f64 {\n    let V = 3.0f64;\n    return V;\n}\n",
        vec![],
        &["units", "probe"],
        &[
            ("units", "pub const V: f64 = 7.0;\npub const W: f64 = 9.0;\n", vec![]),
            (
                "probe",
                "pub mod api;\n",
                vec![(
                    "api",
                    Vis::Pub,
                    "use units::{ V };\n\npub fn read() -> f64 {\n    return V;\n}\n",
                )],
            ),
        ],
    );
    assert!(out.diags.is_empty(), "diags: {:?}", out.diags);
    // 7 (the used const, in probe's file) * 100
    // + 20 (the module const, in this module's fn) * 10
    // + 3 (the local, innermost)
    assert_eq!(
        run_offer::<f64>(out.program.expect("linked program"), "main"),
        903.0
    );
}

/// The miss hint names the fix: a dep export no `use` of this
/// compilation names is "not bound", not a plain unknown-name.
#[test]
fn a_dep_export_without_a_use_names_the_fix() {
    let out = compile_app(
        "use units::{ V };\n\noffer fn main() -> f64 {\n    return V + W;\n}\n",
        vec![],
        &["units"],
        &[(
            "units",
            "pub const V: f64 = 7.0;\npub const W: f64 = 9.0;\n",
            vec![],
        )],
    );
    let msgs = out.diags.iter().map(|d| d.msg.clone()).collect::<Vec<_>>();
    assert!(
        msgs.iter()
            .any(|m| m.contains("`W` is not bound — no `use` statement names it")),
        "the not-bound hint names the fix: {msgs:?}"
    );
    // the use-bound const itself answers
    assert!(out.diags.len() == 1, "only the W miss: {msgs:?}");
}
