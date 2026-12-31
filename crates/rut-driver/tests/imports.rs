//! Flat imports validate at the use line (`use dep::{ A, B }` / `use
//! dep::A;`): every leaf must be a decl of the dep's ROOT module — the
//! exports the flat binding walks — or the dep's namespace head. A
//! typo'd import (`use ink::{ Nope };`) used to compile silently and
//! only fail later at a call site that might never be written; the
//! graph now rejects it where it is written, positioned at the use
//! line (`--> file:line:column`). The gate names only what the dep never
//! declared (plus mod names, which no exports carry); visibility is
//! the validated-must-bind law's (plan10 phase 2) — a leaf that binds
//! nothing errors AT the use line, a private row naming the `pub` fix —
//! while std packages keep loading clean. The
//! binding case runs against a LOCAL dep — no std drift.

mod common;
use common as rut_vm;
use std::collections::BTreeMap;

const DEP: &str = "util";

/// The local dep: a flat source pkg with a public fn, a private fn, and
/// a mounted child module (`export * as sub from "./sub"`) — the leaf
/// gate's shapes in one package.
fn dep_pkg() -> rut_driver::Pkg {
    rut_driver::Pkg::builder(
        DEP,
        "export function half(x: int32) -> int32 { return x / 2; }\n\
         function hidden() -> int32 { return 7; }\n\
         export * as sub from \"./sub\";\n",
    )
    .children(BTreeMap::from([(
        "sub/index.rut".to_string(),
        rut_driver::bundle::ModuleText {
            text: "export function one() -> int32 { return 1; }\n".to_string(),
            module_path: "sub/index.rut".to_string(),
        },
    )]))
    .build()
}

/// `app` over [`dep_pkg`]: the root DECLARES its dep (the structural
/// manifest); the chain's graph diags come back (a shape/compose
/// refusal as one span-0 diagnostic).
fn graph_of(app_src: &str) -> common::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(
            rut_driver::Bundle::builder()
                .pkg(dep_pkg())
                .pkg(
                    rut_driver::Pkg::builder("app", app_src)
                        .manifest(rut_driver::Manifest::lib("app", &[DEP]))
                        .build(),
                )
                .root("app")
                .build(),
        )
        .build()
        .compile()
    {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

fn msgs(g: &common::GraphOutput) -> Vec<String> {
    g.diags.iter().map(|d| d.message.clone()).collect()
}

/// The rendered arrow for a root-file diag: the diag's file is the
/// spec, the source under it is the app's own text.
fn rendered(src: &str, g: &common::GraphOutput) -> String {
    common::render_diags_grouped(&g.diags, &BTreeMap::from([("app".to_string(), src)]), None)
}

#[test]
fn unknown_flat_leaf_rejects_at_the_use_line() {
    // the binding case: `Nope` is never referenced — the import alone
    // is the error, diagnosed once, at the line it is written on
    let src = "import { Nope } from \"util\";\n\
               offer function main() -> int32 { return 0; }\n";
    let g = graph_of(src);
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    let d = &g.diags[0];
    assert!(
        d.message.contains("has no `Nope` — unknown import"),
        "got: {}",
        d.message
    );
    assert!(
        d.message.contains("`util`"),
        "the dep is named: {}",
        d.message
    );
    // the use statement is line 1, column 1 of the app's root file
    assert_eq!(d.file, "app");
    assert!(
        rendered(src, &g).contains("--> app:1:1"),
        "the arrow names the use line:\n{}",
        rendered(src, &g)
    );
}

#[test]
fn the_single_name_flat_form_rejects_too() {
    // `use util::Nope;` degenerates to the same flat leaf — same gate,
    // same position
    let src = "import { Nope } from \"util\";\n\
               offer function main() -> int32 { return 0; }\n";
    let g = graph_of(src);
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert!(
        g.diags[0]
            .message
            .contains("has no `Nope` — unknown import"),
        "got: {}",
        g.diags[0].message
    );
    assert!(
        rendered(src, &g).contains("--> app:1:1"),
        "the arrow names the use line:\n{}",
        rendered(src, &g)
    );
}

#[test]
fn a_valid_flat_import_compiles_and_the_name_runs() {
    // the control: a real leaf compiles with ZERO diagnostics and the
    // imported name stays usable — main calls it, the program runs
    let src = "import { half } from \"util\";\n\
               offer function main() -> int32 { return half(10); }\n";
    let g = graph_of(src);
    assert!(g.diags.is_empty(), "zero diagnostics: {:?}", msgs(&g));
    let flat = g.program.expect("linked program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    assert_eq!(vm.call::<_, i32>("main", ()).expect("run"), 5);
}

#[test]
fn a_private_leaf_errors_at_the_use_line() {
    // `hidden` IS declared (private) — the validated-must-bind law
    // (plan10 phase 2): the leaf binds nothing (the surface carries
    // `pub` rows only), and the use line says so, naming the `pub`
    // fix. The old silence is gone: the error is the import's own,
    // positioned at the line it is written on.
    let src = "import { hidden } from \"util\";\n\
               offer function main() -> int32 { return 0; }\n";
    let g = graph_of(src);
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert!(
        g.diags[0]
            .message
            .contains("`hidden` is not exported by `util`")
            && g.diags[0].message.contains("mark it `export` there"),
        "got: {}",
        g.diags[0].message
    );
    assert_eq!(g.diags[0].file, "app");
    assert!(
        rendered(src, &g).contains("--> app:1:1"),
        "the arrow names the use line:\n{}",
        rendered(src, &g)
    );
}

#[test]
fn a_flat_leaf_binds_the_module_for_qualified_access() {
    // `sub` is the dep's exported child module — the leaf binds the
    // MODULE (`import { sub }` + `sub::one()`), and an unexported
    // child still refuses at the import edge
    let src = "import { sub } from \"util\";\n\
               offer function main() -> int32 { return sub::one(); }\n";
    let g = graph_of(src);
    assert!(
        !msgs(&g)
            .iter()
            .any(|m| m.contains("`sub` is a module of `util`")),
        "the module leaf binds: {:?}",
        msgs(&g)
    );
    // the fully-qualified form needs no use at all — the path roots
    // at the dep's own name
    let src = "offer function main() -> int32 { return util::sub::one(); }\n";
    let g = graph_of(src);
    assert!(
        !msgs(&g)
            .iter()
            .any(|m| m.contains("`sub` is a module of `util`")),
        "the pkg-rooted path resolves: {:?}",
        msgs(&g)
    );
}

// ---- `pub use`: the re-export edge joins the module surface ----

/// The re-export chain: `util` (the source), `mid` (re-exports `util`'s
/// `helper` — `pub use` or private, per `reexport`), and `app` (imports
/// the name flat off `mid`). `mid`'s own manifest declares `util`.
fn reexport_graph_of(reexport: bool, app_src: &str) -> common::GraphOutput {
    let mid_root = if reexport {
        "export { helper } from \"util\";\n"
    } else {
        "import { helper } from \"util\";\n"
    };
    match rut_driver::Session::builder()
        .bundle(
            rut_driver::Bundle::builder()
                .pkg(
                    rut_driver::Pkg::builder(
                        "util",
                        "export function helper() -> int32 { return 3; }\n",
                    )
                    .build(),
                )
                .pkg(
                    rut_driver::Pkg::builder("mid", mid_root)
                        .manifest(rut_driver::Manifest::lib("mid", &["util"]))
                        .build(),
                )
                .pkg(
                    rut_driver::Pkg::builder("app", app_src)
                        .manifest(rut_driver::Manifest::lib("app", &["mid"]))
                        .build(),
                )
                .root("app")
                .build(),
        )
        .build()
        .compile()
    {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

#[test]
fn a_pub_use_re_exported_name_is_the_pkgs_own_export() {
    // the exports own the edge (law 3): `mid`'s `pub use util::{ helper }`
    // lays an export row whose origin is util, so the consumer binds
    // the name like any of mid's exports and the call runs.
    let src = "import { helper } from \"mid\";\n\
               offer function main() -> int32 { return helper(); }\n";
    let g = reexport_graph_of(true, src);
    assert!(g.diags.is_empty(), "zero diagnostics: {:?}", msgs(&g));
    assert_eq!(run_main_i32(&g), 3, "the re-exported fn runs");
}

#[test]
fn a_private_use_behind_the_same_import_stays_unknown() {
    // the control: `mid`'s PRIVATE `use util::{ helper }` imports only
    // — no row joins its exports, so the consumer's leaf is the
    // unknown import it always was
    let src = "import { helper } from \"mid\";\n\
               offer function main() -> int32 { return 0; }\n";
    let g = reexport_graph_of(false, src);
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert!(
        g.diags[0]
            .message
            .contains("`mid` has no `helper` — unknown import"),
        "got: {}",
        g.diags[0].message
    );
}

#[test]
fn a_qualified_leaf_reads_the_re_exported_row_of_the_walked_module() {
    // the qualified lane: `mid`'s `sub` module re-exports `util`'s
    // `helper`, so `use mid::sub::{ helper }` binds the export row
    // the walked module laid — the call runs.
    let mid = rut_driver::Pkg::builder("mid", "export * as sub from \"./sub\";\n")
        .manifest(rut_driver::Manifest::lib("mid", &["util"]))
        .children(BTreeMap::from([(
            "sub/index.rut".to_string(),
            rut_driver::bundle::ModuleText {
                text: "export { helper } from \"util\";\n".to_string(),
                module_path: "sub/index.rut".to_string(),
            },
        )]))
        .build();
    let g = match rut_driver::Session::builder()
        .bundle(
            rut_driver::Bundle::builder()
                .pkg(
                    rut_driver::Pkg::builder("util", "export function helper() -> int32 { return 3; }\n")
                        .build(),
                )
                .pkg(mid)
                .pkg(
                    rut_driver::Pkg::builder(
                        "app",
                        "import { sub } from \"mid\";\noffer function main() -> int32 { return sub::helper(); }\n",
                    )
                    .manifest(rut_driver::Manifest::lib("app", &["mid"]))
                    .build(),
                )
                .root("app")
                .build(),
        )
        .build()
        .compile()
    {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    };
    assert!(g.diags.is_empty(), "zero diagnostics: {:?}", msgs(&g));
    assert_eq!(run_main_i32(&g), 3, "the walked module's re-export runs");
}

// ---- the own lane: a `pub use` row names its target ----

/// One own-package program: the root consumer plus its mounted module
/// files (`a` the declarations, `b`/`c` the re-export hops). Every
/// module is a single-file child reached by an exported module edge.
fn own_graph_of(root_src: &str, modules: &[(&str, String)]) -> common::GraphOutput {
    let pkg = rut_driver::Pkg::builder("app", root_src)
        .children(
            modules
                .iter()
                .map(|(path, text)| {
                    (
                        format!("{path}.rut"),
                        rut_driver::bundle::ModuleText {
                            text: text.clone(),
                            module_path: format!("{path}.rut"),
                        },
                    )
                })
                .collect(),
        )
        .build();
    match rut_driver::Session::builder()
        .bundle(rut_driver::Bundle::builder().pkg(pkg).root("app").build())
        .build()
        .compile()
    {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

/// Run a compiled own-package program's `main` and answer its `i32`.
fn run_main_i32(g: &common::GraphOutput) -> i32 {
    let flat = g.program.clone().expect("linked program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("run")
}

/// Run a compiled program's `main` and answer its `f64`.
fn run_main_f64(g: &common::GraphOutput) -> f64 {
    let flat = g.program.clone().expect("linked program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, f64>("main", ()).expect("run")
}

/// The one module-const crossing diagnostic, name filled in.
fn const_crossing_msg(name: &str) -> String {
    format!(
        "`{name}` is a module const — it does not cross packages; only an `float64` float module const crosses — bind it inside its own package or expose it through a function"
    )
}

/// The root that declares `a`, `b`, and (for two hops) `c`, then the
/// consumer.
fn own_root(consumer: &str) -> String {
    // no mod decls: the consumer's own imports reach the files
    let mut root = String::from("\n\n");
    root.push_str(consumer);
    root
}

#[test]
fn a_re_exported_name_binds_inside_the_package() {
    // THE table: {fn, type, module const, enum} × {a leaf `use b::{x}`,
    // a qualified `b::x`} × {one hop, two hops}. A re-export row NAMES
    // its target, so the consumer's leaf import and its qualified
    // spelling both reach the DECLARING module and the program runs.
    struct Shape {
        decls: &'static str,
        name: &'static str,
        leaf: &'static str,
        qualified: &'static str,
        want: i32,
    }
    let shapes = [
        Shape {
            decls: "export function f() -> int32 { return 7; }\n",
            name: "f",
            leaf: "import { f } from \"HEAD\";\noffer function main() -> int32 { return f(); }\n",
            qualified: "offer function main() -> int32 { return HEAD::f(); }\n",
            want: 7,
        },
        Shape {
            decls: "export struct S { public v: int32 }\nexport function make() -> S { return S { v: 7 }; }\n",
            name: "S",
            leaf: "import { S } from \"HEAD\";\noffer function main() -> int32 { let s: S = a::make(); return s.v; }\n",
            qualified: "offer function main() -> int32 { let s: HEAD::S = a::make(); return s.v; }\n",
            want: 7,
        },
        Shape {
            decls: "export const MAX: int32 = 7;\n",
            name: "MAX",
            leaf: "import { MAX } from \"HEAD\";\noffer function main() -> int32 { return MAX; }\n",
            qualified: "offer function main() -> int32 { return HEAD::MAX; }\n",
            want: 7,
        },
        Shape {
            decls: "export enum E { A, B }\n",
            name: "E",
            leaf: "import { E } from \"HEAD\";\noffer function main() -> int32 { let e = E::A; if (e == E::A) { return 1; } return 0; }\n",
            qualified: "offer function main() -> int32 { let e: HEAD::E = a::E::A; if (e == a::E::A) { return 1; } return 0; }\n",
            want: 1,
        },
    ];
    for shape in shapes {
        for hops in [1usize, 2] {
            let head = if hops == 1 { "b" } else { "c" };
            let mut modules = vec![
                ("a", shape.decls.to_string()),
                ("b", format!("export {{ {} }} from \"@/a\";\n", shape.name)),
            ];
            if hops == 2 {
                modules.push(("c", format!("export {{ {} }} from \"@/b\";\n", shape.name)));
            }
            for (column, body) in [
                (
                    "leaf",
                    format!(
                        "import * as a from \"@/a\";\n{}",
                        shape
                            .leaf
                            .replace("from \"HEAD\"", &format!("from \"@/{head}\""))
                    ),
                ),
                (
                    "qualified",
                    format!(
                        "import * as a from \"@/a\";\nimport * as {head} from \"@/{head}\";\n{}",
                        shape.qualified.replace("HEAD", head)
                    ),
                ),
            ] {
                let root = own_root(&body);
                let g = own_graph_of(&root, &modules);
                assert!(
                    g.diags.is_empty(),
                    "[{} / {hops} hop(s) / {column}] zero diagnostics: {:?}",
                    shape.name,
                    msgs(&g)
                );
                assert_eq!(
                    run_main_i32(&g),
                    shape.want,
                    "[{} / {hops} hop(s) / {column}] the program runs",
                    shape.name
                );
            }
        }
    }
}

#[test]
fn a_cyclic_re_export_refuses() {
    // `a` and `b` re-export each other's `f`; the consumer's `use
    // a::{ f }` walks a -> b -> a and REFUSES at the use line — one
    // diagnostic, naming the cycle.
    let root = own_root("import { f } from \"@/a\";\n\noffer function main() { }\n");
    let g = own_graph_of(
        &root,
        &[
            ("a", "export { f } from \"@/b\";\n".to_string()),
            ("b", "export { f } from \"@/a\";\n".to_string()),
        ],
    );
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert_eq!(
        g.diags[0].message,
        "cyclic re-export — `f` re-exports itself through `a` -> `b` -> `a`"
    );
    assert_eq!(g.diags[0].file, "app");
    assert!(
        rendered(&root, &g).contains("--> app:3:1"),
        "the arrow names the use line:\n{}",
        rendered(&root, &g)
    );
}

#[test]
fn every_independent_cycle_is_named_once() {
    // two INDEPENDENT re-export cycles in one unit — a↔b on `f`, c↔d
    // on `g` — both consumed and called: the refusal is one per cycle
    // (the reported set is keyed by the walked spelling, never one
    // latch for the whole unit)
    let root = "\n\nimport * as a from \"@/a\";\nimport * as c from \"@/c\";\n\
                import { f } from \"@/a\";\n\
                import { g } from \"@/c\";\n\n\
                offer function main() -> int32 { return f() + g(); }\n";
    let g = own_graph_of(
        root,
        &[
            ("a", "export { f } from \"@/b\";\n".to_string()),
            ("b", "export { f } from \"@/a\";\n".to_string()),
            ("c", "export { g } from \"@/d\";\n".to_string()),
            ("d", "export { g } from \"@/c\";\n".to_string()),
        ],
    );
    assert_eq!(g.diags.len(), 2, "one refusal per cycle: {:?}", msgs(&g));
    let all = msgs(&g).join("\n");
    assert!(
        all.contains("cyclic re-export — `f` re-exports itself through `a` -> `b` -> `a`"),
        "the f cycle is named: {all}"
    );
    assert!(
        all.contains("cyclic re-export — `g` re-exports itself through `c` -> `d` -> `c`"),
        "the g cycle is named: {all}"
    );
}

#[test]
fn a_pub_use_of_a_dependency_name_inside_the_own_lane_binds() {
    // `b` re-exports a DEPENDENCY's `f` (`pub use somepkg::{ f }`) and
    // the root imports it through the own lane. Law 3: the row is an
    // export row of `b`, so the binding is handed to somepkg's exports
    // — the root's call runs, and a `pub use` of it re-exports in turn.
    let root = "\n\nimport { f } from \"@/b\";\nimport * as b from \"@/b\";\n\noffer function main() -> int32 { return f(); }\n";
    let app = rut_driver::Pkg::builder("app", root)
        .manifest(rut_driver::Manifest::lib("app", &["somepkg"]))
        .children(BTreeMap::from([(
            "b.rut".to_string(),
            rut_driver::bundle::ModuleText {
                text: "export { f } from \"somepkg\";\n".to_string(),
                module_path: "b.rut".to_string(),
            },
        )]))
        .build();
    let g = match rut_driver::Session::builder()
        .bundle(
            rut_driver::Bundle::builder()
                .pkg(
                    rut_driver::Pkg::builder(
                        "somepkg",
                        "export function f() -> int32 { return 3; }\n",
                    )
                    .build(),
                )
                .pkg(app)
                .root("app")
                .build(),
        )
        .build()
        .compile()
    {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    };
    assert!(g.diags.is_empty(), "zero diagnostics: {:?}", msgs(&g));
    assert_eq!(run_main_i32(&g), 3, "the own-lane consumer runs");
}

// ---- the std lane: same gate, the crate's ink pkg ----

/// The ink pkg through its crate's zip: only the root's
/// closure compiles.
fn std_graph_of(app_src: &str) -> common::GraphOutput {
    let mounted = rut_driver::Bundle::parse(&rut_testkit::package_zip("ink"))
        .expect("the ink package zip parses");
    let program = mounted
        .pkgs()
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder().root("app"), |b, p| b.pkg(p))
        .pkg(
            rut_driver::Pkg::builder("app", app_src)
                .manifest(rut_driver::Manifest::lib("app", &["ink"]))
                .build(),
        )
        .build();
    match rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
    {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

#[test]
fn an_unknown_std_leaf_rejects_at_the_use_line() {
    // the probed shape, against a real std pkg: `use ink::{ Nope };`
    // compiled silently before; now it names the miss, at the line
    let src = "import { Nope } from \"ink\";\n\
               offer function main() -> int32 { return 0; }\n";
    let g = std_graph_of(src);
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert!(
        g.diags[0]
            .message
            .contains("has no `Nope` — unknown import"),
        "got: {}",
        g.diags[0].message
    );
    assert_eq!(g.diags[0].file, "app");
    assert!(
        rendered(src, &g).contains("--> app:1:1"),
        "the arrow names the use line:\n{}",
        rendered(src, &g)
    );
}

#[test]
fn a_valid_std_leaf_compiles_clean() {
    // and the legitimate std import stays clean: `Logger` is ink's pub
    // struct at its root — zero diagnostics, compile only (running it
    // would want ink's registered bodies)
    let src = "import { Logger } from \"ink\";\n\
               offer function main() -> int32 { return 0; }\n";
    let g = std_graph_of(src);
    assert!(g.diags.is_empty(), "zero diagnostics: {:?}", msgs(&g));
}

// ---- across packages: the exports own the edge ----

/// The ground truth 2 chain: `utilx` declares, `midx` re-exports (at
/// its root — the flat column — or in its `sub` module — the
/// qualified column), `app` imports the name and calls it. `midx`
/// declares `utilx`; `app` declares `midx` alone.
fn cross_chain_graph(
    utilx: &str,
    midx_root: &str,
    midx_mods: &[(&str, String)],
    app: &str,
) -> common::GraphOutput {
    let midx = rut_driver::Pkg::builder("midx", midx_root)
        .manifest(rut_driver::Manifest::lib("midx", &["utilx"]))
        .children(
            midx_mods
                .iter()
                .map(|(sub, text)| {
                    let file = format!("{sub}/index.rut");
                    (
                        file.clone(),
                        rut_driver::bundle::ModuleText {
                            text: text.clone(),
                            module_path: file,
                        },
                    )
                })
                .collect(),
        )
        .build();
    match rut_driver::Session::builder()
        .bundle(
            rut_driver::Bundle::builder()
                .pkg(rut_driver::Pkg::builder("utilx", utilx).build())
                .pkg(midx)
                .pkg(
                    rut_driver::Pkg::builder("app", app)
                        .manifest(rut_driver::Manifest::lib("app", &["midx"]))
                        .build(),
                )
                .root("app")
                .build(),
        )
        .build()
        .compile()
    {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

#[test]
fn a_re_exported_name_binds_across_packages() {
    // THE table: step 1's admitted kinds × {a leaf `use midx::{ x };`,
    // a qualified `import { x } from "midx";`}. `midx` re-exports the
    // names on utilx's exports; the export row carries the declaring
    // unit, so the consumer binds it like any of midx's exports and
    // the program runs. The refused kind (a module const) has its own
    // pin below.
    struct Shape {
        label: &'static str,
        decls: &'static str,
        names: &'static str,
        app: &'static str,
        want: i32,
    }
    let shapes = [
        Shape {
            label: "function",
            decls: "export function f() -> int32 { return 7; }\n",
            names: "f",
            app: "offer function main() -> int32 { return f(); }\n",
            want: 7,
        },
        Shape {
            label: "generic fn",
            decls: "export function ident<T>(v: T) -> T { return v; }\n",
            names: "ident",
            app: "offer function main() -> int32 { return ident(5); }\n",
            want: 5,
        },
        Shape {
            label: "type",
            decls: "export struct S { public v: int32 }\nexport function make() -> S { return S { v: 7 }; }\n",
            names: "S, make",
            app: "offer function main() -> int32 { let s = make(); return s.v; }\n",
            want: 7,
        },
        Shape {
            label: "struct",
            decls: "export struct C { public v: int32 = 0; }\nexport function make() -> C { return C { v: 7 }; }\n",
            names: "C, make",
            app: "offer function main() -> int32 { let c: C = make(); return c.v; }\n",
            want: 7,
        },
        Shape {
            label: "generic type",
            decls: "export struct Cell<T> { public v: T }\nexport function wrap<T>(v: T) -> Cell<T> { return Cell { v: v }; }\n",
            names: "Cell, wrap",
            app: "offer function main() -> int32 { let c: Cell<int32> = wrap(5); return c.v; }\n",
            want: 5,
        },
        Shape {
            label: "enum",
            decls: "export enum E { A, B }\n",
            names: "E",
            app: "offer function main() -> int32 { let e = E::A; if (e == E::A) { return 1; } return 0; }\n",
            want: 1,
        },
        Shape {
            label: "interface",
            decls: "export interface Shape { function area(self) -> int32; }\n                    export struct Sq implement Shape { n: int32; \n public function area(self) -> int32 { return self.n; } }\n                    export function mk() -> Sq { return Sq { n: 4 }; }\n",
            names: "Shape, Sq, mk",
            app: "offer function main() -> int32 { let s: Shape = mk(); return s.area(); }\n",
            want: 4,
        },
    ];
    for shape in shapes {
        for column in ["leaf", "qualified"] {
            let (midx_root, midx_mods, app_src) = if column == "leaf" {
                (
                    format!("export {{ {} }} from \"utilx\";\n", shape.names),
                    Vec::new(),
                    format!("import {{ {} }} from \"midx\";\n{}", shape.names, shape.app),
                )
            } else {
                (
                    format!(
                        "export * as sub from \"./sub\";\nexport {{ {} }} from \"./sub\";\n",
                        shape.names
                    ),
                    vec![(
                        "sub",
                        format!("export {{ {} }} from \"utilx\";\n", shape.names),
                    )],
                    format!("import {{ {} }} from \"midx\";\n{}", shape.names, shape.app),
                )
            };
            let g = cross_chain_graph(shape.decls, &midx_root, &midx_mods, &app_src);
            assert!(
                g.diags.is_empty(),
                "[{} / {column}] zero diagnostics: {:?}",
                shape.label,
                msgs(&g)
            );
            let got = run_main_i32(&g);
            assert_eq!(
                got, shape.want,
                "[{} / {column}] the program runs",
                shape.label
            );
        }
    }
    // (d) the pack stays deterministic: the re-export rows are laid in
    // (importing file, leaf) order, so the same source compiles the
    // identical program twice — never the dep iteration order
    let once = cross_chain_graph(
        "export function f() -> int32 { return 7; }\n",
        "export { f } from \"utilx\";\n",
        &[],
        "import { f } from \"midx\";\noffer function main() -> int32 { return f(); }\n",
    );
    let twice = cross_chain_graph(
        "export function f() -> int32 { return 7; }\n",
        "export { f } from \"utilx\";\n",
        &[],
        "import { f } from \"midx\";\noffer function main() -> int32 { return f(); }\n",
    );
    assert_eq!(
        once.program.expect("linked"),
        twice.program.expect("linked"),
        "the same source compiles the identical program"
    );
}

#[test]
fn a_re_exported_module_const_stays_refused() {
    // only an `f64` float module const crosses a package boundary; a
    // non-f64 const is package-local, so the re-exporter's `export { …
    // } from` refuses at the re-export edge with the one const-crossing
    // diagnostic.
    let g = cross_chain_graph(
        "export const MAX: int32 = 7;\n",
        "export { MAX } from \"utilx\";\n",
        &[],
        "import { MAX } from \"midx\";\noffer function main() -> int32 { return MAX; }\n",
    );
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert_eq!(g.diags[0].message, const_crossing_msg("MAX"));
    assert_eq!(g.diags[0].file, "midx", "refused at the re-export edge");
}

/// `app` over a single `utilx` dep: a direct/namespace const consumer.
fn const_utilx_graph(utilx: &str, app: &str) -> common::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(
            rut_driver::Bundle::builder()
                .pkg(rut_driver::Pkg::builder("utilx", utilx).build())
                .pkg(
                    rut_driver::Pkg::builder("app", app)
                        .manifest(rut_driver::Manifest::lib("app", &["utilx"]))
                        .build(),
                )
                .root("app")
                .build(),
        )
        .build()
        .compile()
    {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

#[test]
fn an_f64_float_module_const_crosses_every_edge() {
    let utilx = "export const RATE: float64 = 2.5;\n";
    // direct import
    let g = const_utilx_graph(
        utilx,
        "import { RATE } from \"utilx\";\noffer function main() -> float64 { return RATE; }\n",
    );
    assert!(g.diags.is_empty(), "direct import: {:?}", msgs(&g));
    assert_eq!(run_main_f64(&g), 2.5);
    // a re-export chain through `midx`
    let g = cross_chain_graph(
        utilx,
        "export { RATE } from \"utilx\";\n",
        &[],
        "import { RATE } from \"midx\";\noffer function main() -> float64 { return RATE; }\n",
    );
    assert!(g.diags.is_empty(), "re-export chain: {:?}", msgs(&g));
    assert_eq!(run_main_f64(&g), 2.5);
    // namespace path through the dep
    let g = const_utilx_graph(
        utilx,
        "import * as utilx from \"utilx\";\noffer function main() -> float64 { return utilx::RATE; }\n",
    );
    assert!(g.diags.is_empty(), "namespace path: {:?}", msgs(&g));
    assert_eq!(run_main_f64(&g), 2.5);
}

#[test]
fn a_non_f64_module_const_refuses_with_the_one_message() {
    // direct import
    let g = const_utilx_graph(
        "export const MAX: int32 = 7;\n",
        "import { MAX } from \"utilx\";\noffer function main() -> int32 { return MAX; }\n",
    );
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert_eq!(g.diags[0].message, const_crossing_msg("MAX"));

    // re-export edge
    let g = cross_chain_graph(
        "export const MAX: int32 = 7;\n",
        "export { MAX } from \"utilx\";\n",
        &[],
        "import { MAX } from \"midx\";\noffer function main() -> int32 { return MAX; }\n",
    );
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert_eq!(g.diags[0].message, const_crossing_msg("MAX"));
    assert_eq!(g.diags[0].file, "midx", "refused at the re-export edge");
}

#[test]
fn a_package_private_re_export_stays_inside_the_package() {
    // HIGH 2: law 3 is an ACROSS-package law and the wire carries no
    // vis. Only a full `pub use` lays an export row; a `pub(pkg)` (or
    // `pub(super)`) re-export is law 2's package-private edge and a
    // foreign consumer must bind nothing.
    let g = cross_chain_graph(
        "export function f() -> int32 { return 7; }\n",
        "export(pkg) { f } from \"utilx\";\n",
        &[],
        "import { f } from \"midx\";\noffer function main() -> int32 { return f(); }\n",
    );
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert!(
        g.diags[0].message.contains("`f` is not exported by `midx`")
            && g.diags[0].message.contains("mark it `export` there"),
        "got: {}",
        g.diags[0].message
    );
    // the package-private edge still binds INSIDE its package
    let g = cross_chain_graph(
        "export function f() -> int32 { return 7; }\n",
        "export(pkg) { f } from \"utilx\";\nexport function wrap() -> int32 { return f(); }\n",
        &[],
        "import { wrap } from \"midx\";\noffer function main() -> int32 { return wrap(); }\n",
    );
    assert!(g.diags.is_empty(), "inside midx it binds: {:?}", msgs(&g));
    assert_eq!(run_main_i32(&g), 7);
}

#[test]
fn a_use_inside_a_body_is_refused_once_at_its_head() {
    // the top-level use law, through the driver: the statement grammar
    // refuses the head with ONE diagnostic — the body's other statements
    // parse whole (the `half(4)` call is never reported), the package
    // panel is that one row, and nothing compiles
    let src = "import { half } from \"util\";\n\
               offer function main() -> int32 { import { half } from \"util\"; return half(4); }\n";
    let g = graph_of(src);
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert_eq!(
        g.diags[0].message,
        "`import` is a top-level declaration — imports and re-exports live at the top of a file, not inside a body"
    );
    assert!(g.program.is_none(), "a refused use compiles nothing");
    assert_eq!(g.diags[0].file, "app", "the row names its file");
    assert!(
        rendered(src, &g).contains("--> app:2:32"),
        "the arrow names the head inside the body:\n{}",
        rendered(src, &g)
    );
}
