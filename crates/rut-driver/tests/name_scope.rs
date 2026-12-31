//! The name world's read side (Law 2's `PkgScope`): the chain's one
//! question answers a qualified generic call from the binding laid at
//! bind, and the ladder's order IS the levels — a local shadows a
//! module const which shadows nothing a `use` bound in its own file,
//! and the terminal miss names the fix.
//!
//! Pins here:
//! - `a_qualified_generic_call_binds_at_bind`: `use calc::{ math }`
//!   then `math::id::<i32>(41)` — the dependency module's generic-fn
//!   row was laid eagerly at bind (`lay_tree_generic_fns`, a body
//!   never binds), the owner compiles the instantiation's body, and
//!   the program runs;
//! - `a_local_shadows_a_module_const_and_the_order_is_the_levels`:
//!   one name on three levels — the body's local wins in its fn, the
//!   module const wins in its module's other fn, the used const wins
//!   in the file whose `use` bound it — and a dep export no `use`
//!   names spells the not-bound hint, not a plain unknown-name.

mod common;
use common as rut_vm;
use rut_vm::interp::Vm;

fn mod_source(file: &str, text: &str) -> rut_driver::bundle::ModuleText {
    rut_driver::bundle::ModuleText {
        text: text.to_string(),
        module_path: file.to_string(),
    }
}

fn graph_of(c: Result<rut_driver::CompiledRun, rut_driver::RunError>) -> common::GraphOutput {
    match c {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

/// One dependency package in the hand world: `(name, root source, its
/// `(record, text)` module children)`.
type DepPkg<'a> = (&'a str, &'a str, Vec<(&'a str, &'a str)>);

/// A two-package world compiled at the consumer: `app_children` are
/// the consumer's own module rows, `deps` spell its manifest rows,
/// `extra` the dependency packages.
fn compile_app(
    app_src: &str,
    app_children: Vec<(&str, &str)>,
    deps: &[&str],
    extra: &[DepPkg<'_>],
) -> common::GraphOutput {
    let mut program = rut_driver::Bundle::builder();
    for (name, root, children) in extra {
        let mut rows = std::collections::BTreeMap::new();
        let mut text_all = String::from(*root);
        for (file, text) in children {
            text_all.push_str(text);
            rows.insert(file.to_string(), mod_source(file, text));
        }
        let own_heads: Vec<&str> = extra
            .iter()
            .map(|(n, _, _)| *n)
            .filter(|n| *n != *name && text_all.contains(&format!("\"{n}\"")))
            .collect();
        program = program.pkg(
            rut_driver::Pkg::builder(name, root)
                .children(rows)
                .manifest(rut_driver::Manifest::lib(name, &own_heads))
                .build(),
        );
    }
    let mut app_rows = std::collections::BTreeMap::new();
    for (file, text) in app_children {
        app_rows.insert(file.to_string(), mod_source(file, text));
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

fn run_offer<R: rut_vm::interp::Ret>(prog: common::TestProgram, offer: &str) -> R {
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
        "import { math } from \"calc\";\n\noffer function main() -> int32 {\n    let x = math::id::<int32>(41);\n    return x + 1;\n}\n",
        vec![],
        &["calc"],
        &[(
            "calc",
            "export * as math from \"./math\";\n",
            vec![("math.rut", "export function id<T>(x: T) -> T {\n    return x;\n}\n",
            )],
        )],
    );
    assert!(out.diags.is_empty(), "diags: {:?}", out.diags);
    let prog = out.program.expect("linked program");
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
        "import * as probe from \"probe\";\nconst V: float64 = 20.0;\n\noffer function main() -> float64 {\n    return probe::api::read() * 100.0float64 + read_const() * 10.0float64 + local();\n}\n\nfunction read_const() -> float64 {\n    return V;\n}\n\nfunction local() -> float64 {\n    let V = 3.0float64;\n    return V;\n}\n",
        vec![],
        &["units", "probe"],
        &[
            ("units", "export const V: float64 = 7.0;\nexport const W: float64 = 9.0;\n", vec![]),
            (
                "probe",
                "export * as api from \"./api\";\n",
                vec![("api.rut", "import { V } from \"units\";\n\nexport function read() -> float64 {\n    return V;\n}\n",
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
        "import { V } from \"units\";\n\noffer function main() -> float64 {\n    return V + W;\n}\n",
        vec![],
        &["units"],
        &[(
            "units",
            "export const V: float64 = 7.0;\nexport const W: float64 = 9.0;\n",
            vec![],
        )],
    );
    let msgs = out
        .diags
        .iter()
        .map(|d| d.message.clone())
        .collect::<Vec<_>>();
    assert!(
        msgs.iter()
            .any(|m| m.contains("`W` is not bound — no `import` names it")),
        "the not-bound hint names the fix: {msgs:?}"
    );
    // the use-bound const itself answers
    assert!(out.diags.len() == 1, "only the W miss: {msgs:?}");
}
