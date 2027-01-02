//! The OWN-PACKAGE use lane: a use head that is no declared dep may
//! name the consumer's own package — its spec naming the root module
//! (`use app::{ helper };` from a child), or a `mod` edge walked from
//! the importing file's mod path (`use imp::{ TodoList, Task };`
//! beside `mod imp;`, the todolist shape). Binding semantics mirror
//! the qualified positions exactly: edges walk regardless of vis, the
//! LEAF visibility-gates under the crossing predicate (import is no
//! visibility bypass), bindings are per file (`use_sites` — a module
//! needs its own `use`), and a module name is not an import. A head
//! naming BOTH a declared dep and an own mod edge is the loud
//! ambiguity; a true miss keeps today's resolver texts.
//!
//! Both child spellings ride: the directory form (`imp/index.rut`) and
//! the single-file form (`imp.rut`) — the diagnostics spell the
//! physical name the loader mounted.

mod common;
use common as rut_vm;
use std::collections::BTreeMap;

use rut_driver::bundle::ModuleText;

fn mod_source(file: &str, text: &str) -> rut_driver::bundle::ModuleText {
    rut_driver::bundle::ModuleText {
        text: text.to_string(),
        module_path: file.to_string(),
    }
}

/// The todolist shape: `use imp::{ TodoList, Task };` + `mod imp;` in
/// the root, `imp/index.rut` beside it with `pub` members.
fn todo_app() -> rut_driver::Pkg {
    let mut p = source_pkg(
        "app",
        r#"import { TodoList, Task } from "@/imp";
import * as imp from "@/imp";


function boot() -> TodoList {
    let list = TodoList { count: 0, last: Task { id: 0, title: "none", done: false } };
    list.add("first");
    list.add("second");
    return list;
}

offer function main() -> int64 {
    let list = boot();
    let t: Task = list.last;
    return list.count + t.id;
}
"#,
    );
    p.mods.insert(
        "imp".to_string(),
        mod_source(
            "imp.rut",
            r#"export struct Task {
    public id: int64;
    public title: string;
    public done: boolean;
}

export struct TodoList {
    public count: int64;
    public last: Task;

    public function add(self, title: string) {
        self.count += 1;
        self.last = Task { id: self.count, title: title, done: false };
    }
}
"#,
        ),
    );
    p.freeze()
}

/// A pkg under composition — the builder wrapped so the hand-built
/// world's call shapes survive (`app.mods.insert(..)`), frozen into the
/// program value's open record.
#[derive(Default)]
struct PkgComp {
    name: Option<String>,
    src: Option<String>,
    mods: BTreeMap<String, ModuleText>,
    manifest: Option<rut_driver::Manifest>,
}

/// The lib body's compose head.
fn source_pkg(name: &str, src: &str) -> PkgComp {
    PkgComp {
        name: Some(name.to_string()),
        src: Some(src.to_string()),
        ..Default::default()
    }
}

impl PkgComp {
    /// The declaration restamp (the builder-style tail some sites spell).
    fn manifest(mut self, m: rut_driver::Manifest) -> PkgComp {
        self.manifest = Some(m);
        self
    }

    /// Freeze into the program value's open record.
    fn freeze(self) -> rut_driver::Pkg {
        let name = self.name.expect("pkg name");
        let mut b =
            rut_driver::Pkg::builder(&name, &self.src.unwrap_or_default()).children(self.mods);
        if let Some(m) = self.manifest {
            b = b.manifest(m);
        }
        b.build()
    }
}

fn graph_of(pkgs: Vec<rut_driver::Pkg>, root: &str) -> common::GraphOutput {
    let mut program = rut_driver::Bundle::builder().root(root);
    for p in pkgs {
        program = program.pkg(p);
    }
    match rut_driver::Session::builder()
        .bundle(program.build())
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

/// Compile, link, verify, and run `main` — the answer back.
fn run_main(g: common::GraphOutput, expected: i64) {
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
    assert_eq!(vm.call::<_, i64>("main", ()).expect("run"), expected);
}

#[test]
fn the_todolist_shape_imports_and_runs() {
    // `use imp::{ TodoList, Task };` beside `mod imp;` — the root
    // imports the child's pub struct and struct, constructs both,
    // calls the child's methods
    let g = graph_of(vec![todo_app()], "app");
    run_main(g, 4); // count 2 + last.id 2
}

#[test]
fn a_child_root_back_edge_refuses_g7() {
    // D24: the root is on the DFS path, so a child file's `"@"` import
    // is never a legal root-module head any more — it is the G7 back
    // edge, one diagnostic at the child's own record. Siblings reach
    // each other through `@/<record>` (pinned throughout this file);
    // no legal child-`"@"` shape remains.
    let mut app = source_pkg(
        "app",
        r#"

import * as sub from "@/sub";
export function helper() -> int64 { return 4; }

offer function main() -> int64 { return sub::use_helper(); }
"#,
    );
    app.mods.insert(
        "sub".to_string(),
        mod_source(
            "sub.rut",
            r#"import { helper } from "@";

export function use_helper() -> int64 { return helper() + 1; }
"#,
        ),
    );
    let g = graph_of(vec![app.freeze()], "app");
    assert_eq!(
        g.diags.len(),
        1,
        "exactly one G7 diagnostic: {:?}",
        msgs(&g)
    );
    assert_eq!(
        g.diags[0].message,
        "cyclic import: `index.rut` is already being resolved"
    );
    assert_eq!(g.diags[0].file, "app/sub");
    assert!(g.program.is_none(), "the root cycle links nothing");
}

#[test]
fn interior_segments_walk_the_own_tree() {
    // `import { Cell } from "imp";` — the interior segment walks the
    // child mods from the head's module (edges walk regardless of
    // vis — `mod grid;` is plain — the LEAF visibility-gates)
    let mut app = source_pkg(
        "app",
        r#"import { Cell } from "@/imp/grid";


offer function main() -> int64 {
    let c = Cell { x: 3 };
    return c.x;
}
"#,
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source(
            "imp.rut",
            "\nexport function ignored() -> int64 { return 0; }\n",
        ),
    );
    app.mods.insert(
        "imp/grid".to_string(),
        mod_source("imp/grid.rut", "export struct Cell { public x: int64; }\n"),
    );
    let g = graph_of(vec![app.freeze()], "app");
    run_main(g, 3);
}

#[test]
fn the_pkg_name_head_walks_interior_segments_too() {
    // `import { go } from "app";` from the root — the own pkg name names
    // the root module, then `sub` walks
    let mut app = source_pkg(
        "app",
        r#"import { go } from "@/sub";

offer function main() -> int64 { return go(); }
"#,
    );
    app.mods.insert(
        "sub".to_string(),
        mod_source("sub.rut", "export function go() -> int64 { return 7; }\n"),
    );
    let g = graph_of(vec![app.freeze()], "app");
    run_main(g, 7);
}

#[test]
fn a_flat_packages_own_name_is_refused() {
    // a package with NO child module has no tree: the own name is no
    // use head at all (mod_head's flat law), so the compile's program
    // check refuses the whole use line with the mounted-but-undeclared
    // message — the refusal the LSP walk mirrors (a refused head
    // answers nothing). It is a `GraphOutput` diag filed on the root
    // module and spanned at the use line, so `compile()` returns `Ok`
    // with `program: None`.
    let flat = source_pkg(
        "flat",
        r#"import { x } from "flat";

export function x() -> int32 { return 1; }

offer function main() -> int32 { return x(); }
"#,
    );
    let g = graph_of(vec![flat.freeze()], "flat");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert_eq!(g.diags[0].file, "flat");
    assert_eq!(
        g.diags[0].message,
        "cannot resolve `flat` — `flat` is in this program (offered by the host) \
         but `flat` does not declare it; declare it in the pkg's manifest — \
         `Manifest::lib(\"flat\", &[\"flat\"])` or a `\"deps\"` row through `parse_manifest(..)`"
    );
}

#[test]
fn a_private_leaf_is_not_importable() {
    // import is no visibility bypass: a bare (private) member of imp
    // is refused at the use line — the text names the importing file
    // and the declaring file (the physical name the loader recorded)
    let mut app = source_pkg(
        "app",
        "import { Task } from \"@/imp\";\nimport * as imp from \"@/imp\";\n\
         offer function main() -> int32 { return 0; }\n",
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source(
            "imp.rut",
            "struct Task { public id: int64; }\nexport function ignored() -> int64 { return 0; }\n",
        ),
    );
    let src = "import { Task } from \"@/imp\";\nimport * as imp from \"@/imp\";\n\
               offer function main() -> int32 { return 0; }\n";
    let g = graph_of(vec![app.freeze()], "app");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    let d = &g.diags[0];
    assert_eq!(
        d.message,
        "`Task` is not exported by `imp.rut` — mark it `export(pkg)` there"
    );
    assert_eq!(d.file, "app");
    assert!(
        rendered(src, &g).contains("--> app:1:1"),
        "the arrow names the use line:\n{}",
        rendered(src, &g)
    );
}

#[test]
fn a_private_leaf_spells_the_single_file_mount() {
    // the physical-name law: `imp` mounted as `imp.rut` (not the
    // directory-form guess) — the declaring file is spelled `imp.rut`
    let mut app = source_pkg(
        "app",
        "import { Task } from \"@/imp\";\nimport * as imp from \"@/imp\";\n\
         offer function main() -> int32 { return 0; }\n",
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source(
            "imp.rut",
            "struct Task { public id: int64; }\nexport function ignored() -> int64 { return 0; }\n",
        ),
    );
    let g = graph_of(vec![app.freeze()], "app");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert_eq!(
        g.diags[0].message,
        "`Task` is not exported by `imp.rut` — mark it `export(pkg)` there"
    );
}

#[test]
fn a_missing_leaf_is_the_unknown_import() {
    // a name the walked module never declared reads the walked module
    // the way the use spelled it
    let mut app = source_pkg(
        "app",
        "import { Ghost } from \"@/imp\";\nimport * as imp from \"@/imp\";\n\
         offer function main() -> int32 { return 0; }\n",
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source(
            "imp.rut",
            "export function ignored() -> int64 { return 0; }\n",
        ),
    );
    let g = graph_of(vec![app.freeze()], "app");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert_eq!(
        g.diags[0].message,
        "`imp.rut` has no `Ghost` — unknown import"
    );
}

#[test]
fn a_missing_leaf_hint_names_the_module_it_lives_in() {
    // the name exists in the package but in a DIFFERENT module — the
    // hint names it (`TodoList` lives in `imp::grid`, the use spelled
    // `imp::{TodoList}`)
    let mut app = source_pkg(
        "app",
        "import { TodoList } from \"@/imp\";\nimport * as imp from \"@/imp\";\n\
         offer function main() -> int32 { return 0; }\n",
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source(
            "imp.rut",
            "\nexport function ignored() -> int64 { return 0; }\n",
        ),
    );
    app.mods.insert(
        "imp/grid".to_string(),
        mod_source("imp/grid.rut", "export struct TodoList { n: int64; }\n"),
    );
    let g = graph_of(vec![app.freeze()], "app");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert_eq!(
        g.diags[0].message,
        "`imp.rut` has no `TodoList` — unknown import (declared in `imp/grid.rut`)"
    );
}

#[test]
fn a_bare_call_to_a_sibling_modules_name_names_the_module() {
    // the "declared elsewhere" hint — re-homed from the retired glob
    // suite (its only pin there): `use helpers::deep::{ triple }`
    // binds deep's leaf alone; helpers' own root fn `twice` stays
    // module-resident, and the miss names where it lives
    let mut app = source_pkg(
        "app",
        "import { triple } from \"@/helpers\";\nimport * as helpers from \"@/helpers\";\n\
         offer function main() -> int32 { return triple(3) + twice(3); }\n",
    );
    app.mods.insert(
        "helpers".to_string(),
        mod_source(
            "helpers.rut",
            "\nexport function twice(x: int32) -> int32 { return x * 2; }\n",
        ),
    );
    app.mods.insert(
        "helpers/deep".to_string(),
        mod_source(
            "helpers/deep.rut",
            "export function triple(x: int32) -> int32 { return x * 3; }\n",
        ),
    );
    let g = graph_of(vec![app.freeze()], "app");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert!(
        g.diags[0].message.contains(
            "`helpers.rut` has no `triple` — unknown import (declared in `helpers/deep.rut`)"
        ),
        "got: {}",
        g.diags[0].message
    );
}

#[test]
fn a_deep_walk_miss_reads_the_walked_module() {
    // `import { Tool } from "imp";` — the walked module spells `::`-joined
    let mut app = source_pkg(
        "app",
        "import { Tool } from \"@/imp\";\nimport * as imp from \"@/imp\";\n\
         offer function main() -> int32 { return 0; }\n",
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source(
            "imp.rut",
            "\nexport function ignored() -> int64 { return 0; }\n",
        ),
    );
    app.mods.insert(
        "imp/grid".to_string(),
        mod_source(
            "imp/grid.rut",
            "export function ignored() -> int64 { return 0; }\n",
        ),
    );
    let g = graph_of(vec![app.freeze()], "app");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert_eq!(
        g.diags[0].message,
        "`imp.rut` has no `Tool` — unknown import"
    );
}

#[test]
fn a_pub_pkg_leaf_imports_within_the_package() {
    // `pub(pkg)` crosses inside the package — the import included
    let mut app = source_pkg(
        "app",
        r#"import { Counter } from "@/imp";
import * as imp from "@/imp";


offer function main() -> int64 {
    let c = Counter { n: 40 };
    c.bump();
    return c.n;
}
"#,
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source(
            "imp.rut",
            r#"export(pkg) struct Counter {
    public(pkg) n: int64;


    public function bump(self) {
        self.n += 1;
    }
}

"#,
        ),
    );
    let g = graph_of(vec![app.freeze()], "app");
    run_main(g, 41);
}

#[test]
fn a_dep_and_own_specifier_are_distinct() {
    // a bare specifier names the declared dep; `@/` names the own file
    // — no head can name both, the two spellings are disjoint
    let mut app = source_pkg(
        "app",
        "import { half } from \"util\";\nimport * as own from \"@/util\";\n\
         offer function main() -> int64 { return half(8) + own::extra(); }\n",
    )
    .manifest(rut_driver::Manifest::lib("app", &["util"]));
    app.mods.insert(
        "util".to_string(),
        mod_source(
            "util.rut",
            "export function extra() -> int64 { return 1; }\n",
        ),
    );
    let dep = source_pkg(
        "util",
        "export function half(x: int64) -> int64 { return x / 2; }\n",
    );
    let g = graph_of(vec![dep.freeze(), app.freeze()], "app");
    run_main(g, 5);
}

#[test]
fn bindings_do_not_leak_across_files() {
    // the per-file law: the root's `use imp::{ helper }` binds in the
    // ROOT only — a sibling module needs its own `use`, and the miss
    // says where the name is bound and what it was imported from
    let mut app = source_pkg(
        "app",
        r#"import { helper } from "@/imp";
import * as imp from "@/imp";
import * as sub from "@/sub";


offer function main() -> int64 { return sub::go(); }
"#,
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source(
            "imp.rut",
            "export function helper() -> int64 { return 4; }\n",
        ),
    );
    app.mods.insert(
        "sub".to_string(),
        mod_source(
            "sub.rut",
            "export function go() -> int64 { return helper(); }\n",
        ),
    );
    let g = graph_of(vec![app.freeze()], "app");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert!(
        g.diags[0].message.contains(
            "`helper` is bound by an `import` in the root file (imported there from `@/imp`) — write the `import` in this file"
        ),
        "got: {}",
        g.diags[0].message
    );
}

#[test]
fn a_child_module_binds_with_its_own_use() {
    // the per-file law's fix: the child spells its own import and the
    // name binds there
    let mut app = source_pkg(
        "app",
        r#"

import * as sub from "@/sub";
offer function main() -> int64 { return sub::go(); }
"#,
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source(
            "imp.rut",
            "export function helper() -> int64 { return 4; }\n",
        ),
    );
    app.mods.insert(
        "sub".to_string(),
        mod_source(
            "sub.rut",
            r#"import { helper } from "@/imp";

export function go() -> int64 { return helper() + 1; }
"#,
        ),
    );
    let g = graph_of(vec![app.freeze()], "app");
    run_main(g, 5);
}

#[test]
fn a_module_name_is_not_an_import() {
    // modules are namespaces, never values: the leaf gate refuses a
    // module name with the walk fix
    let mut app = source_pkg(
        "app",
        "import { grid } from \"@/imp\";\nimport * as imp from \"@/imp\";\n\
         offer function main() -> int32 { return 0; }\n",
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source(
            "imp.rut",
            "\nexport function ignored() -> int64 { return 0; }\n",
        ),
    );
    app.mods.insert(
        "imp/grid".to_string(),
        mod_source(
            "imp/grid.rut",
            "export function ignored() -> int64 { return 0; }\n",
        ),
    );
    let g = graph_of(vec![app.freeze()], "app");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert_eq!(
        g.diags[0].message,
        "`imp.rut` has no `grid` — unknown import"
    );
}

#[test]
fn a_true_miss_keeps_todays_text() {
    // a head that is neither a declared dep nor an own lane keeps the
    // resolver's bare NoModule text
    let mut app = source_pkg(
        "app",
        "import { x } from \"nope\";\n\
         offer function main() -> int32 { return 0; }\n",
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source(
            "imp.rut",
            "export function ignored() -> int64 { return 0; }\n",
        ),
    );
    let g = graph_of(vec![app.freeze()], "app");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert!(
        g.diags[0]
            .message
            .contains("cannot resolve `nope` — no package of that name is loaded; declare it in your `rut.jsonc` `deps`"),
        "got: {}",
        g.diags[0].message
    );
}

#[test]
fn the_own_lanes_bare_names_resolve_everywhere() {
    // the ladder: an own-imported enum (member path + when pattern),
    // module const, fn (call + value), and struct all resolve through
    // the target module
    let mut app = source_pkg(
        "app",
        r#"import { Color, MAX, bump, Boxed } from "@/imp";
import * as imp from "@/imp";


offer function main() -> int64 {
    let c = Color::Green;
    let n: int64 = when (c) {
        Color::Red -> 1,
        Color::Green -> 2,
    };
    let f: function(int64) -> int64 = bump;
    let b = Boxed { v: MAX };
    return f(b.v) + n;
}
"#,
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source(
            "imp.rut",
            r#"export enum Color { Red, Green }

export const MAX: int64 = 10;

export function bump(x: int64) -> int64 { return x + 1; }

export struct Boxed { public v: int64; }
"#,
        ),
    );
    let g = graph_of(vec![app.freeze()], "app");
    run_main(g, 13); // bump(10) = 11, Green = 2
}

#[test]
fn a_host_dep_keeps_the_d_rut_spelling() {
    // the DEP lanes keep their flavor: a host-row pkg's walk misses
    // name `index.rut` — the file that exists
    let root = "export * as net from \"./net\";\nexport host function legacy_ping() -> boolean;\n";
    let mut children = BTreeMap::new();
    children.insert(
        "net".to_string(),
        mod_source(
            "net.rut",
            "export host function connect(url: string) -> int64;\n",
        ),
    );
    let host = rut_driver::Pkg::builder("myhost", root)
        .children(children)
        .build();
    let app = source_pkg(
        "app",
        "import { x } from \"myhost\";\n\
         offer function main() -> int32 { return 0; }\n",
    )
    .manifest(rut_driver::Manifest::lib("app", &["myhost"]))
    .freeze();
    let g = graph_of(vec![host, app], "app");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert!(
        g.diags[0]
            .message
            .contains("`myhost` has no `x` — unknown import"),
        "the miss names the file the mount laid down: {}",
        g.diags[0].message
    );
}

#[test]
fn a_qualified_fn_value_resolves() {
    // THE WALKED MODULE RESOLVES THE VALUE: a `mod..::fn` path in value
    // position is the fn the path walked to — the binding, the
    // higher-order argument, and the nested module's fn all resolve
    // (the private fn and the type keep their refusals)
    let m_src = r#"export struct Color { public r: int32; }

export function f(x: int32) -> int32 { return x + 1; }

function secret() -> int32 { return 0; }

const hidden: int32 = 3;

enum Dim { Low }

export * as deep from "./m/deep";
"#;
    let deep_src = "export function twice(x: int32) -> int32 { return x * 2; }\n";
    let mut app = source_pkg(
        "app",
        r#"

import * as m from "@/m";
function apply(g: function(int32) -> int32, v: int32) -> int32 { return g(v); }

offer function main() -> int64 {
    let g = m::f;
    let h = m::deep::twice;
    return (g(1) + apply(m::f, 2) + h(5)) as int64;
}
"#,
    );
    app.mods.insert("m".to_string(), mod_source("m.rut", m_src));
    app.mods
        .insert("m/deep".to_string(), mod_source("m/deep.rut", deep_src));
    let g = graph_of(vec![app.freeze()], "app");
    run_main(g, 15); // f(1)=2, f(2)=3, twice(5)=10

    // the controls, over the same module source: the private fn, the
    // module const, the enum, the enum-member segment, and the type are
    // refused with today's messages — each qualified spelling is the
    // law's `m::name`, matching the call lane
    let mut app = source_pkg(
        "app",
        r#"

import * as m from "@/m";
offer function main() -> int64 {
    let g = m::secret;
    let c = m::Color;
    let h = m::hidden;
    let d = m::Dim;
    let l = m::Dim::Low;
    return 0;
}
"#,
    );
    app.mods.insert("m".to_string(), mod_source("m.rut", m_src));
    app.mods
        .insert("m/deep".to_string(), mod_source("m/deep.rut", deep_src));
    let g = graph_of(vec![app.freeze()], "app");
    assert_eq!(
        msgs(&g),
        vec![
            "`m::secret` — `secret` is private to `m.rut` — visible only inside it; declare it `public` (or `public(pkg)`) to widen"
                .to_string(),
            "`Color` is a type — construct it (a record literal or a struct method call), \
             never name it bare"
                .to_string(),
            "`m::hidden` — `hidden` is private to `m.rut` — visible only inside it; declare it `public` (or `public(pkg)`) to widen"
                .to_string(),
            "`m::Dim` — `Dim` is private to `m.rut` — visible only inside it; declare it `public` (or `public(pkg)`) to widen"
                .to_string(),
            "`m::Dim` — `Dim` is private to `m.rut` — visible only inside it; declare it `public` (or `public(pkg)`) to widen"
                .to_string(),
        ],
        "the private fn, module const, enum and member segment keep their refusals"
    );
}

#[test]
fn named_own_import_supports_static_member_record_annotation_and_enum() {
    let mut app = source_pkg(
        "app",
        r#"import { Item, Mode, ONE, bump } from "@/model";

offer function main() -> int64 {
    let a = Item::new(2);
    let b: Item = Item { id: a.id };
    let m = Mode::Fast;
    let n = when (m) {
        Mode::Fast -> 1,
        Mode::Slow -> 2,
    };
    let f: function(int32) -> int32 = bump;
    let g: function() -> int32 = Item::zero;
    let h = Item::new;
    let c = h(4);
    return (b.id + f(ONE) + g() + n + c.id) as int64;
}
"#,
    );
    app.mods.insert(
        "model".to_string(),
        mod_source(
            "model.rut",
            r#"export struct Item {
    public id: int32;
    public function new(id: int32) -> Self { return Self { id: id }; }
    public function zero() -> int32 { return 7; }
}
export enum Mode { Fast, Slow }
export const ONE: int32 = 3;
export function bump(x: int32) -> int32 { return x + 10; }
"#,
        ),
    );
    let g = graph_of(vec![app.freeze()], "app");
    // b.id 2 + f(3)=13 + zero 7 + n 1 + new(4).id 4
    run_main(g, 27);
}

#[test]
fn own_aliases_resolve_types_static_calls_values_consts_and_generics() {
    let mut app = source_pkg(
        "app",
        r#"import { Thing as T2, Box as B, Color as C, helper as h, ONE as O } from "@/model";

offer function main() -> int64 {
    let t = T2 { x: 1 };
    let n: T2 = t;
    let b = T2::new(2);
    let bx: B<int32> = B::new(3);
    let bx2: B<int32> = B { v: 4 };
    let c = C::Blue;
    let p = when (c) {
        C::Blue -> 1,
        C::Red -> 2,
    };
    let v = h() + O;
    let g: function() -> int32 = h;
    return (n.x + b.get() + bx.v + bx2.v + p + v + g()) as int64;
}
"#,
    );
    app.mods.insert(
        "model".to_string(),
        mod_source(
            "model.rut",
            r#"export struct Thing {
    public x: int32;
    public function new(x: int32) -> Self { return Self { x: x }; }
    public function get(self) -> int32 { return self.x; }
}
export struct Box<T> {
    public v: T;
    public function new(v: T) -> Self { return Self { v: v }; }
}
export enum Color { Red, Blue }
export function helper() -> int32 { return 7; }
export const ONE: int32 = 1;
"#,
        ),
    );
    let g = graph_of(vec![app.freeze()], "app");
    // 1 + 2 + 3 + 4 + 1 + 8 + 7
    run_main(g, 26);
}

#[test]
fn own_child_index_import_and_namespace_forms_both_work() {
    let mut app = source_pkg(
        "app",
        r#"import { Box, Mode } from "@/lib";
import * as lib from "@/lib";

offer function main() -> int64 {
    let b = Box::new(3);
    let m = Mode::Fast;
    let n = when (m) {
        Mode::Fast -> 1,
        Mode::Slow -> 2,
    };
    let nb = lib::Box::new(4);
    let nm = lib::Mode::Slow;
    let w = when (nm) {
        Mode::Fast -> 10,
        Mode::Slow -> 20,
    };
    return (b.n + n + nb.n + w) as int64;
}
"#,
    );
    app.mods.insert(
        "lib".to_string(),
        mod_source(
            "lib/index.rut",
            r#"export struct Box {
    public n: int32;
    public function new(n: int32) -> Self { return Self { n: n }; }
}
export enum Mode { Fast, Slow }
"#,
        ),
    );
    let g = graph_of(vec![app.freeze()], "app");
    run_main(g, 28); // 3 + 1 + 4 + 20
}

#[test]
fn own_import_public_pkg_crosses_and_private_method_refuses() {
    let model = r#"export(pkg) struct Vault {
    public(pkg) n: int32;
    public function new(n: int32) -> Self { return Self { n: n }; }
    public(pkg) function pkg_m(self) -> int32 { return self.n + 1; }
    function secret(self) -> int32 { return self.n + 2; }
    function hidden() -> int32 { return 9; }
}
"#;
    let mut app = source_pkg(
        "app",
        r#"import { Vault } from "@/vault";

offer function main() -> int64 {
    let v = Vault::new(40);
    return (v.pkg_m() + v.n) as int64;
}
"#,
    );
    app.mods
        .insert("vault".to_string(), mod_source("vault.rut", model));
    run_main(graph_of(vec![app.freeze()], "app"), 81);

    let mut app = source_pkg(
        "app",
        r#"import { Vault } from "@/vault";

offer function main() -> int64 {
    let v = Vault::new(1);
    let a = v.secret();
    let b = Vault::hidden();
    return (a + b) as int64;
}
"#,
    );
    app.mods
        .insert("vault".to_string(), mod_source("vault.rut", model));
    let g = graph_of(vec![app.freeze()], "app");
    let ms = msgs(&g);
    assert_eq!(ms.len(), 2, "two private refusals: {ms:?}");
    assert!(
        ms.iter()
            .any(|m| m.contains("`secret` is private to `vault.rut`")),
        "{ms:?}"
    );
    assert!(
        ms.iter()
            .any(|m| m.contains("`hidden` is private to `vault.rut`")),
        "{ms:?}"
    );
}

#[test]
fn own_import_unknown_variant_and_unimported_hint_controls() {
    let mut app = source_pkg(
        "app",
        r#"import { JobKind } from "@/jobs";

offer function main() -> int64 {
    let m = JobKind::Retry;
    return 0;
}
"#,
    );
    app.mods.insert(
        "jobs".to_string(),
        mod_source("jobs.rut", "export enum JobKind { Fetch, Parse }\n"),
    );
    let g = graph_of(vec![app.freeze()], "app");
    assert_eq!(
        msgs(&g),
        vec!["no member `Retry` on enum `JobKind`".to_string()]
    );

    let mut app = source_pkg(
        "app",
        r#"offer function main() -> int64 {
    let x = Item::new(1);
    return 0;
}
"#,
    );
    app.mods.insert(
        "model".to_string(),
        mod_source(
            "model.rut",
            r#"export struct Item {
    public id: int32;
    public function new(id: int32) -> Self { return Self { id: id }; }
}
"#,
        ),
    );
    let g = graph_of(vec![app.freeze()], "app");
    let ms = msgs(&g);
    assert_eq!(ms.len(), 1, "one import-hint miss: {ms:?}");
    assert!(
        ms[0].contains("`Item` is declared in `model.rut`")
            && ms[0].contains("import it: `import { Item } from \"@/model\"`"),
        "the true miss keeps the import hint: {ms:?}"
    );
}

#[test]
fn an_aliased_reexport_chain_binds_the_declaration() {
    // `export { helper as x } from "./a"` — the edge carries the name
    // it walked to; the leaf binds a's `helper` under the local `x`
    let mut app = source_pkg(
        "app",
        r#"import { x } from "@/lib";

offer function main() -> int64 { return x(); }
"#,
    );
    app.mods.insert(
        "lib".to_string(),
        mod_source("lib.rut", "export { helper as x } from \"./a\";\n"),
    );
    app.mods.insert(
        "a".to_string(),
        mod_source("a.rut", "export function helper() -> int64 { return 6; }\n"),
    );
    let g = graph_of(vec![app.freeze()], "app");
    run_main(g, 6);
}

#[test]
fn a_consumer_alias_on_a_reexported_name_binds() {
    // the consumer's alias rides the leaf; the walk reads the EXPORTED
    // name (`helper`), the binding spells the local one (`z`)
    let mut app = source_pkg(
        "app",
        r#"import { helper as z } from "@/lib";

offer function main() -> int64 { return z(); }
"#,
    );
    app.mods.insert(
        "lib".to_string(),
        mod_source("lib.rut", "export { helper } from \"./a\";\n"),
    );
    app.mods.insert(
        "a".to_string(),
        mod_source("a.rut", "export function helper() -> int64 { return 6; }\n"),
    );
    let g = graph_of(vec![app.freeze()], "app");
    run_main(g, 6);
}
