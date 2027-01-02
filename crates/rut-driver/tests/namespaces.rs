//! The namespace law (plan § "The namespace law"): `import * as x`
//! binds `x` to the target module's export surface, reached only as
//! `x::name`; a surface nests only through `export * as y` re-exports;
//! a namespace is not a value; a private member through a dep
//! namespace refuses with S9; a re-export chain of length 3 collapses;
//! a cross-package namespace re-export carries its origin; and the
//! gated `builtin::reflect` surface is reached through
//! `import { reflect } from "builtin"` after the manifest flag, with no
//! flat root re-export.

mod common;
use common as rut_vm;
use common::GraphOutput;
use std::collections::BTreeMap;

use rut_driver::bundle::ModuleText;
use rut_driver::{Builtin, Bundle, Manifest, Pkg};
use rut_vm::interp::Vm;

/// One package: root source, children rows keyed by their records, the
/// declared deps, and whether its manifest grants `builtin: reflect`.
fn pkg(name: &str, root: &str, children: &[(&str, &str)], deps: &[&str], reflect: bool) -> Pkg {
    let rows: BTreeMap<String, ModuleText> = children
        .iter()
        .map(|(file, text)| {
            (
                file.to_string(),
                ModuleText {
                    text: text.to_string(),
                    module_path: file.to_string(),
                },
            )
        })
        .collect();
    Pkg::builder(name, root)
        .children(rows)
        .manifest(Manifest {
            builtin: Builtin { reflect },
            ..Manifest::lib(name, deps)
        })
        .build()
}

fn graph_of(c: Result<rut_driver::CompiledRun, rut_driver::RunError>) -> GraphOutput {
    match c {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

/// Compose the packages and compile the entrypoint; every diagnostic
/// rides the graph output.
fn compile(pkgs: Vec<Pkg>, root: &str) -> GraphOutput {
    let mut program = Bundle::builder();
    for p in pkgs {
        program = program.pkg(p);
    }
    graph_of(
        rut_driver::Session::builder()
            .bundle(program.root(root).build())
            .build()
            .compile(),
    )
}

/// The one-package app shorthand: children are the app's own files.
fn compile_app(src: &str, children: &[(&str, &str)], deps: &[&str]) -> GraphOutput {
    compile(vec![pkg("app", src, children, deps, false)], "app")
}

fn run_offer<R: rut_vm::interp::Ret>(prog: common::TestProgram, offer: &str) -> R {
    let hosts = common::HostRegistry::new();
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut vm = Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm");
    vm.call::<_, R>(offer, ()).expect("run")
}

fn msgs(g: &common::GraphOutput) -> Vec<String> {
    g.diags.iter().map(|d| d.message.clone()).collect()
}

#[test]
fn own_namespace_import_binds_and_walks_the_module_surface() {
    let g = compile_app(
        "import * as lib from \"@/lib\";\noffer function main() -> int32 { return lib::value(); }\n",
        &[("lib.rut", "export function value() -> int32 { return 5; }\n")],
        &[],
    );
    assert!(g.diags.is_empty(), "zero diagnostics: {:?}", msgs(&g));
    assert_eq!(run_offer::<i32>(g.program.expect("linked"), "main"), 5);
}

#[test]
fn a_namespace_alias_is_the_local_name() {
    let g = compile_app(
        "import * as toolkit from \"@/lib\";\noffer function main() -> int32 { return toolkit::value(); }\n",
        &[("lib.rut", "export function value() -> int32 { return 6; }\n")],
        &[],
    );
    assert!(g.diags.is_empty(), "zero diagnostics: {:?}", msgs(&g));
    assert_eq!(run_offer::<i32>(g.program.expect("linked"), "main"), 6);
}

#[test]
fn a_surface_nests_only_through_namespace_reexports() {
    // the positive control: an explicit `export * as inner` walks
    let g = compile_app(
        "import * as lib from \"@/lib\";\noffer function main() -> int32 { return lib::inner::value(); }\n",
        &[
            (
                "lib.rut",
                "export * as inner from \"./inner\";\nexport struct Holder { public n: int32; }\n",
            ),
            ("inner.rut", "export function value() -> int32 { return 9; }\n"),
        ],
        &[],
    );
    assert!(g.diags.is_empty(), "zero diagnostics: {:?}", msgs(&g));
    assert_eq!(run_offer::<i32>(g.program.expect("linked"), "main"), 9);

    // a sibling file is no namespace child without the `export * as` row
    let g = compile_app(
        "import * as lib from \"@/lib\";\noffer function main() -> int32 { return lib::inner::value(); }\n",
        &[
            (
                "lib.rut",
                "export function name() -> int32 { return 1; }\n",
            ),
            ("inner.rut", "export function value() -> int32 { return 9; }\n"),
        ],
        &[],
    );
    assert!(
        msgs(&g)
            .iter()
            .any(|m| m.contains("`inner` is not declared in `lib`")),
        "a sibling is not a namespace: {:?}",
        msgs(&g)
    );

    // a member spelled into the namespace (`lib::Holder::field::mk`)
    // never extends the walk: only namespace re-exports extend it
    let g = compile_app(
        "import * as lib from \"@/lib\";\noffer function main() -> int32 {\n    return lib::Holder::field::mk();\n}\n",
        &[(
            "lib.rut",
            "export struct Holder { public n: int32; }\nexport function name() -> int32 { return 1; }\n",
        )],
        &[],
    );
    assert!(
        msgs(&g).iter().any(|m| m
            == "`Holder` is not a namespace under `lib` — only namespace re-exports extend a qualified path"),
        "a type member never nests: {:?}",
        msgs(&g)
    );
}

#[test]
fn a_namespace_is_not_a_value() {
    let g = compile_app(
        "import * as lib from \"@/lib\";\noffer function main() -> int32 {\n    let n = lib::inner;\n    return 0;\n}\n",
        &[
            ("lib.rut", "export * as inner from \"./inner\";\n"),
            ("inner.rut", "export function value() -> int32 { return 1; }\n"),
        ],
        &[],
    );
    assert!(
        msgs(&g)
            .iter()
            .any(|m| m == "`inner` is a namespace — namespaces are not values"),
        "a namespace value refuses: {:?}",
        msgs(&g)
    );
}

#[test]
fn a_private_member_through_a_namespace_refuses_with_s9() {
    let g = compile(
        vec![
            pkg(
                "dep",
                "export * as x from \"./x\";\n",
                &[(
                    "x.rut",
                    "export function shown() -> int32 { return 1; }\nfunction secret() -> int32 { return 2; }\n",
                )],
                &[],
                false,
            ),
            pkg(
                "app",
                "import * as dep from \"dep\";\noffer function main() -> int32 { return dep::x::secret(); }\n",
                &[],
                &["dep"],
                false,
            ),
        ],
        "app",
    );
    assert_eq!(msgs(&g).len(), 1, "one diagnostic: {:?}", msgs(&g));
    assert_eq!(
        msgs(&g)[0],
        "`dep.x.secret` — `secret` is not exported by `x.rut`"
    );
}

#[test]
fn a_dependency_namespace_imports_and_reaches_the_barrel_surface() {
    // star namespace of the dep barrel: `dep::x::name`
    let dep = || {
        pkg(
            "dep",
            "export * as x from \"./x\";\n",
            &[("x.rut", "export function name() -> int32 { return 5; }\n")],
            &[],
            false,
        )
    };
    let g = compile(
        vec![
            dep(),
            pkg(
                "app",
                "import * as dep from \"dep\";\noffer function main() -> int32 { return dep::x::name(); }\n",
                &[],
                &["dep"],
                false,
            ),
        ],
        "app",
    );
    assert!(g.diags.is_empty(), "zero diagnostics: {:?}", msgs(&g));
    assert_eq!(run_offer::<i32>(g.program.expect("linked"), "main"), 5);

    // the namespace row reached BY NAME through the barrel: `x::name`
    let g = compile(
        vec![
            dep(),
            pkg(
                "app",
                "import { x } from \"dep\";\noffer function main() -> int32 { return x::name(); }\n",
                &[],
                &["dep"],
                false,
            ),
        ],
        "app",
    );
    assert!(g.diags.is_empty(), "named namespace import: {:?}", msgs(&g));
    assert_eq!(run_offer::<i32>(g.program.expect("linked"), "main"), 5);
}

#[test]
fn a_leaf_reexport_chain_of_three_collapses() {
    let g = compile(
        vec![
            pkg(
                "base",
                "export function value() -> int32 { return 7; }\n",
                &[],
                &[],
                false,
            ),
            pkg(
                "mid1",
                "export { value } from \"base\";\n",
                &[],
                &["base"],
                false,
            ),
            pkg(
                "mid2",
                "export { value } from \"mid1\";\n",
                &[],
                &["mid1"],
                false,
            ),
            pkg(
                "top",
                "export { value } from \"mid2\";\n",
                &[],
                &["mid2"],
                false,
            ),
            pkg(
                "app",
                "import { value } from \"top\";\noffer function main() -> int32 { return value(); }\n",
                &[],
                &["top"],
                false,
            ),
        ],
        "app",
    );
    assert!(g.diags.is_empty(), "zero diagnostics: {:?}", msgs(&g));
    assert_eq!(run_offer::<i32>(g.program.expect("linked"), "main"), 7);
}

#[test]
fn a_cross_package_namespace_reexport_keeps_its_origin() {
    // base declares the namespace row (`export * as inner from
    // "./inner"`); mid re-exports that row by name from base; the
    // consumer walks `inner::name` through mid's carried row to its
    // origin package base
    let g = compile(
        vec![
            pkg(
                "base",
                "export * as inner from \"./inner\";\n",
                &[("inner.rut", "export function name() -> int32 { return 11; }\n")],
                &[],
                false,
            ),
            pkg(
                "mid",
                "export { inner } from \"base\";\n",
                &[],
                &["base"],
                false,
            ),
            pkg(
                "app",
                "import { inner } from \"mid\";\noffer function main() -> int32 { return inner::name(); }\n",
                &[],
                &["mid"],
                false,
            ),
        ],
        "app",
    );
    assert!(g.diags.is_empty(), "zero diagnostics: {:?}", msgs(&g));
    assert_eq!(run_offer::<i32>(g.program.expect("linked"), "main"), 11);
}

#[test]
fn builtin_reflect_is_reached_through_its_namespace_row_only() {
    let src = "import { reflect } from \"builtin\";\noffer function main() -> int32 {\n    let v = reflect::Value::of::<int32>(5);\n    if (v.get::<int32>()! != 5) { return 1; }\n    if (reflect::type_of::<int32>().name() != \"int32\") { return 2; }\n    return 0;\n}\n";
    let g = compile(vec![pkg("app", src, &[], &[], true)], "app");
    assert!(
        g.diags.is_empty(),
        "namespace surface compiles: {:?}",
        msgs(&g)
    );
    assert_eq!(run_offer::<i32>(g.program.expect("linked"), "main"), 0);

    // the flat root re-export is gone — even with the capability declared
    let flat = "import { Value } from \"builtin\";\noffer function main() -> int32 { return 0; }\n";
    let g = compile(vec![pkg("app", flat, &[], &[], true)], "app");
    assert!(
        msgs(&g)
            .iter()
            .any(|m| m == "`Value` is not exported by `builtin`"),
        "the flat spelling stays refused: {:?}",
        msgs(&g)
    );
}

#[test]
fn an_own_namespace_row_binds_by_name() {
    // `export * as inner from "./inner"` in a child, imported BY NAME:
    // the leaf names exactly one thing — the namespace's module
    let g = compile_app(
        "import { inner } from \"@/lib\";\noffer function main() -> int32 { return inner::value(); }\n",
        &[
            ("lib.rut", "export * as inner from \"./inner\";\n"),
            (
                "inner.rut",
                "export function value() -> int32 { return 4; }\n",
            ),
        ],
        &[],
    );
    assert!(g.diags.is_empty(), "zero diagnostics: {:?}", msgs(&g));
    assert_eq!(run_offer::<i32>(g.program.expect("linked"), "main"), 4);
}

#[test]
fn an_own_namespace_row_reexports_by_name() {
    // the by-name row re-exported through a middle file: the root's
    // import walks the chain and lands on the namespace's module
    let g = compile_app(
        "import { inner } from \"@/api\";\noffer function main() -> int32 { return inner::value(); }\n",
        &[
            ("api.rut", "export { inner } from \"@/lib\";\n"),
            ("lib.rut", "export * as inner from \"./inner\";\n"),
            (
                "inner.rut",
                "export function value() -> int32 { return 4; }\n",
            ),
        ],
        &[],
    );
    assert!(g.diags.is_empty(), "zero diagnostics: {:?}", msgs(&g));
    assert_eq!(run_offer::<i32>(g.program.expect("linked"), "main"), 4);
}

#[test]
fn a_dep_namespace_const_is_a_value() {
    // the reported defect's compiler-level pin: a dep namespace's const
    // leaf is an ordinary value through the qualified-value lane
    let g = compile_app(
        "import { math } from \"builtin\";\noffer function main() -> int32 {\n    let x: float64 = math::PI;\n    return 0;\n}\n",
        &[],
        &[],
    );
    assert!(g.diags.is_empty(), "zero diagnostics: {:?}", msgs(&g));
    assert_eq!(run_offer::<i32>(g.program.expect("linked"), "main"), 0);
}
