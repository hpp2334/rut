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
//! Both child spellings ride: the directory form (`imp/mod.rut`) and
//! the single-file form (`imp.rut`) — the diagnostics spell the
//! physical name the loader mounted.

use std::collections::BTreeMap;

use rut_ast::Vis;
use rut_driver::{ModSource, Mode};

fn mod_source(path: &str, vis: Vis, text: &str) -> rut_driver::ModSource {
    mod_file_source(path, vis, text, "mod.rut")
}

/// The single-file flavor: the loader mounted `NAME.rut`, and the
/// diagnostics spell that physical name. The directory form records
/// the lane's root-relative path (`<path>/mod.rut`).
fn mod_file_source(path: &str, vis: Vis, text: &str, file: &str) -> rut_driver::ModSource {
    let record = if file == "mod.rut" || file == "mod.d.rut" {
        if path.is_empty() {
            file.to_string()
        } else {
            format!("{path}/{file}")
        }
    } else {
        file.to_string()
    };
    rut_driver::ModSource {
        path: path.to_string(),
        vis,
        text: text.to_string(),
        file: record,
    }
}

/// The todolist shape: `use imp::{ TodoList, Task };` + `mod imp;` in
/// the root, `imp/mod.rut` beside it with `pub` members.
fn todo_app() -> rut_driver::Pkg {
    let mut p = source_pkg(
        "app",
        r#"use imp::{ TodoList, Task };

mod imp;

fn boot() -> TodoList {
    let list = TodoList { count: 0, last: Task { id: 0, title: "none", done: false } };
    list.add("first");
    list.add("second");
    return list;
}

entry fn main() -> i64 {
    let list = boot();
    let t: Task = list.last;
    return list.count + t.id;
}
"#,
    );
    p.mods.insert(
        "imp".to_string(),
        mod_source(
            "imp",
            Vis::Self_,
            r#"pub struct Task {
    pub id: i64;
    pub title: str;
    pub done: bool;
}

pub struct TodoList {
    pub count: i64;
    pub last: Task;

    pub fn add(self, title: str) {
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
    mods: BTreeMap<String, ModSource>,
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
        let mut b = rut_driver::Pkg::builder(&name, &self.src.unwrap_or_default(), Mode::Impl)
            .children(self.mods);
        if let Some(m) = self.manifest {
            b = b.manifest(m);
        }
        b.build()
    }
}

fn graph_of(pkgs: Vec<rut_driver::Pkg>, root: &str) -> rut_driver::GraphOutput {
    let mut program = rut_driver::Bundle::builder();
    for p in pkgs {
        program = program.pkg(p);
    }
    match rut_driver::Session::builder()
        .bundle(program.build())
        .entrypoint(root)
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

fn msgs(g: &rut_driver::GraphOutput) -> Vec<String> {
    g.diags.iter().map(|d| d.msg.clone()).collect()
}

/// The rendered arrow for a root-file diag: the diag's file is the
/// spec, the source under it is the app's own text.
fn rendered(src: &str, g: &rut_driver::GraphOutput) -> String {
    rut_lexer::diag::render_diags_grouped(
        &g.diags,
        &BTreeMap::from([("app".to_string(), src)]),
        None,
    )
}

/// Compile, link, verify, and run `main` — the answer back.
fn run_main(g: rut_driver::GraphOutput, expected: i64) {
    assert!(g.diags.is_empty(), "zero diagnostics: {:?}", msgs(&g));
    let flat = rut_core::link::flatten(g.program.expect("linked program"));
    rut_vm::verify::verify(&flat).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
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
fn the_own_pkg_name_head_imports_from_the_root_module() {
    // a CHILD file imports through the package's own name: the root
    // module's `pub` names come to it
    let mut app = source_pkg(
        "app",
        r#"mod imp;
mod sub;

pub fn helper() -> i64 { return 4; }

entry fn main() -> i64 { return sub::use_helper(); }
"#,
    );
    app.mods.insert(
        "sub".to_string(),
        mod_source(
            "sub",
            Vis::Self_,
            r#"use app::{ helper };

pub fn use_helper() -> i64 { return helper() + 1; }
"#,
        ),
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source("imp", Vis::Self_, "pub fn ignored() -> i64 { return 0; }\n"),
    );
    let g = graph_of(vec![app.freeze()], "app");
    run_main(g, 5);
}

#[test]
fn interior_segments_walk_the_own_tree() {
    // `use imp::grid::{ Cell };` — the interior segment walks the
    // child mods from the head's module (edges walk regardless of
    // vis — `mod grid;` is plain — the LEAF visibility-gates)
    let mut app = source_pkg(
        "app",
        r#"use imp::grid::{ Cell };

mod imp;

entry fn main() -> i64 {
    let c = Cell { x: 3 };
    return c.x;
}
"#,
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source(
            "imp",
            Vis::Self_,
            "mod grid;\npub fn ignored() -> i64 { return 0; }\n",
        ),
    );
    app.mods.insert(
        "imp/grid".to_string(),
        mod_source("imp/grid", Vis::Self_, "pub struct Cell { pub x: i64; }\n"),
    );
    let g = graph_of(vec![app.freeze()], "app");
    run_main(g, 3);
}

#[test]
fn the_pkg_name_head_walks_interior_segments_too() {
    // `use app::sub::{ go };` from the root — the own pkg name names
    // the root module, then `sub` walks
    let mut app = source_pkg(
        "app",
        r#"use app::sub::{ go };

mod sub;

entry fn main() -> i64 { return go(); }
"#,
    );
    app.mods.insert(
        "sub".to_string(),
        mod_source("sub", Vis::Self_, "pub fn go() -> i64 { return 7; }\n"),
    );
    let g = graph_of(vec![app.freeze()], "app");
    run_main(g, 7);
}

#[test]
fn a_flat_packages_own_name_is_refused() {
    // a package with NO child module has no tree: the own name is no
    // use head at all (mod_head's flat law), so the compiler refuses
    // the whole use line with the mounted-but-undeclared message —
    // the refusal the LSP walk mirrors (a refused head answers
    // nothing). This refusal is the RUN closure gate's (the head is
    // neither a declared dep nor an own module edge, so `compile()`
    // returns the resolver's error before any unit compiles); it
    // carries no span of its own, which is why this pin asserts the
    // message alone. The graph compiler's own-use door is a separate
    // site with the use's span.
    let flat = source_pkg(
        "flat",
        r#"use flat::{ x };

pub fn x() -> i32 { return 1; }

entry fn main() -> i32 { return x(); }
"#,
    );
    let g = graph_of(vec![flat.freeze()], "flat");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert_eq!(
        g.diags[0].msg,
        "cannot resolve `flat` — `flat` is mounted in this program (offered by the host) \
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
        "use imp::{ Task };\n\
         mod imp;\n\
         entry fn main() -> i32 { return 0; }\n",
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source(
            "imp",
            Vis::Self_,
            "struct Task { pub id: i64; }\npub fn ignored() -> i64 { return 0; }\n",
        ),
    );
    let src = "use imp::{ Task };\n\
               mod imp;\n\
               entry fn main() -> i32 { return 0; }\n";
    let g = graph_of(vec![app.freeze()], "app");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    let d = &g.diags[0];
    assert_eq!(
        d.msg,
        "`Task` is not visible from `mod.rut` — mark it `pub` (or `pub(pkg)`) in `imp/mod.rut`"
    );
    assert_eq!(d.file.as_deref(), Some("app"));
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
        "use imp::{ Task };\n\
         mod imp;\n\
         entry fn main() -> i32 { return 0; }\n",
    );
    app.mods.insert(
        "imp".to_string(),
        mod_file_source(
            "imp",
            Vis::Self_,
            "struct Task { pub id: i64; }\npub fn ignored() -> i64 { return 0; }\n",
            "imp.rut",
        ),
    );
    let g = graph_of(vec![app.freeze()], "app");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert_eq!(
        g.diags[0].msg,
        "`Task` is not visible from `mod.rut` — mark it `pub` (or `pub(pkg)`) in `imp.rut`"
    );
}

#[test]
fn a_missing_leaf_is_the_unknown_import() {
    // a name the walked module never declared reads the walked module
    // the way the use spelled it
    let mut app = source_pkg(
        "app",
        "use imp::{ Ghost };\n\
         mod imp;\n\
         entry fn main() -> i32 { return 0; }\n",
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source("imp", Vis::Self_, "pub fn ignored() -> i64 { return 0; }\n"),
    );
    let g = graph_of(vec![app.freeze()], "app");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert_eq!(g.diags[0].msg, "`imp` has no `Ghost` — unknown import");
}

#[test]
fn a_missing_leaf_hint_names_the_module_it_lives_in() {
    // the name exists in the package but in a DIFFERENT module — the
    // hint names it (`TodoList` lives in `imp::grid`, the use spelled
    // `imp::{TodoList}`)
    let mut app = source_pkg(
        "app",
        "use imp::{ TodoList };\n\
         mod imp;\n\
         entry fn main() -> i32 { return 0; }\n",
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source(
            "imp",
            Vis::Self_,
            "mod grid;\npub fn ignored() -> i64 { return 0; }\n",
        ),
    );
    app.mods.insert(
        "imp/grid".to_string(),
        mod_source("imp/grid", Vis::Self_, "pub struct TodoList { n: i64; }\n"),
    );
    let g = graph_of(vec![app.freeze()], "app");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert_eq!(
        g.diags[0].msg,
        "`imp` has no `TodoList` — unknown import (declared in module `imp::grid`)"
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
        "use helpers::deep::{ triple };\n\
         mod helpers;\n\
         entry fn main() -> i32 { return triple(3) + twice(3); }\n",
    );
    app.mods.insert(
        "helpers".to_string(),
        mod_source(
            "helpers",
            Vis::Self_,
            "mod deep;\npub fn twice(x: i32) -> i32 { return x * 2; }\n",
        ),
    );
    app.mods.insert(
        "helpers/deep".to_string(),
        mod_source(
            "helpers/deep",
            Vis::Pub,
            "pub fn triple(x: i32) -> i32 { return x * 3; }\n",
        ),
    );
    let g = graph_of(vec![app.freeze()], "app");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert!(
        g.diags[0]
            .msg
            .contains("`twice` is declared in module `helpers`"),
        "got: {}",
        g.diags[0].msg
    );
}

#[test]
fn a_deep_walk_miss_reads_the_walked_module() {
    // `use imp::grid::{ Tool };` — the walked module spells `::`-joined
    let mut app = source_pkg(
        "app",
        "use imp::grid::{ Tool };\n\
         mod imp;\n\
         entry fn main() -> i32 { return 0; }\n",
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source(
            "imp",
            Vis::Self_,
            "mod grid;\npub fn ignored() -> i64 { return 0; }\n",
        ),
    );
    app.mods.insert(
        "imp/grid".to_string(),
        mod_source(
            "imp/grid",
            Vis::Self_,
            "pub fn ignored() -> i64 { return 0; }\n",
        ),
    );
    let g = graph_of(vec![app.freeze()], "app");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert_eq!(g.diags[0].msg, "`imp::grid` has no `Tool` — unknown import");
}

#[test]
fn a_pub_pkg_leaf_imports_within_the_package() {
    // `pub(pkg)` crosses inside the package — the import included
    let mut app = source_pkg(
        "app",
        r#"use imp::{ Counter };

mod imp;

entry fn main() -> i64 {
    let c = Counter { n: 40 };
    c.bump();
    return c.n;
}
"#,
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source(
            "imp",
            Vis::Self_,
            r#"pub(pkg) struct Counter {
    pub(pkg) n: i64;


    pub fn bump(self) {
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
fn a_head_naming_both_dep_and_mod_edge_is_ambiguous() {
    // mounts and mod edges are different namespaces: a head that
    // answers as BOTH the declared dep and the own module is the loud
    // ambiguity naming both — never a silent pick
    let mut app = source_pkg(
        "app",
        "use util::{ half };\n\
         mod util;\n\
         entry fn main() -> i32 { return 0; }\n",
    )
    .manifest(rut_driver::Manifest::lib("app", &["util"]));
    app.mods.insert(
        "util".to_string(),
        mod_source(
            "util",
            Vis::Self_,
            "pub fn ignored() -> i64 { return 0; }\n",
        ),
    );
    let dep = source_pkg("util", "pub fn half(x: i32) -> i32 { return x / 2; }\n");
    let g = graph_of(vec![dep.freeze(), app.freeze()], "app");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert!(
        g.diags[0]
            .msg
            .contains("`util` names both the declared dependency `util` and this package's own module `util` (util/mod.rut)")
            && g.diags[0].msg.contains("the use path is ambiguous; rename one of the two"),
        "got: {}",
        g.diags[0].msg
    );
    assert_eq!(g.diags[0].file.as_deref(), Some("app"));
    let src = "use util::{ half };\n\
               mod util;\n\
               entry fn main() -> i32 { return 0; }\n";
    assert!(
        rendered(src, &g).contains("--> app:1:1"),
        "the arrow names the use line:\n{}",
        rendered(src, &g)
    );
}

#[test]
fn bindings_do_not_leak_across_files() {
    // the per-file law: the root's `use imp::{ helper }` binds in the
    // ROOT only — a sibling module needs its own `use`, and the miss
    // says where the name is bound and what it was imported from
    let mut app = source_pkg(
        "app",
        r#"use imp::{ helper };

mod imp;
mod sub;

entry fn main() -> i64 { return sub::go(); }
"#,
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source("imp", Vis::Self_, "pub fn helper() -> i64 { return 4; }\n"),
    );
    app.mods.insert(
        "sub".to_string(),
        mod_source(
            "sub",
            Vis::Self_,
            "pub fn go() -> i64 { return helper(); }\n",
        ),
    );
    let g = graph_of(vec![app.freeze()], "app");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert!(
        g.diags[0].msg.contains(
            "`helper` is bound by a `use` in the root module (imported there from module `imp`) — write the `use` in this file"
        ),
        "got: {}",
        g.diags[0].msg
    );
}

#[test]
fn a_child_module_binds_with_its_own_use() {
    // the per-file law's fix: the child spells its own import and the
    // name binds there
    let mut app = source_pkg(
        "app",
        r#"mod imp;
mod sub;

entry fn main() -> i64 { return sub::go(); }
"#,
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source("imp", Vis::Self_, "pub fn helper() -> i64 { return 4; }\n"),
    );
    app.mods.insert(
        "sub".to_string(),
        mod_source(
            "sub",
            Vis::Self_,
            r#"use imp::{ helper };

pub fn go() -> i64 { return helper() + 1; }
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
        "use imp::{ grid };\n\
         mod imp;\n\
         entry fn main() -> i32 { return 0; }\n",
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source(
            "imp",
            Vis::Self_,
            "mod grid;\npub fn ignored() -> i64 { return 0; }\n",
        ),
    );
    app.mods.insert(
        "imp/grid".to_string(),
        mod_source(
            "imp/grid",
            Vis::Self_,
            "pub fn ignored() -> i64 { return 0; }\n",
        ),
    );
    let g = graph_of(vec![app.freeze()], "app");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert_eq!(
        g.diags[0].msg,
        "`grid` is a module of this package — a module is not imported; walk it: `use imp::grid::{ .. }`"
    );
}

#[test]
fn a_true_miss_keeps_todays_text() {
    // a head that is neither a declared dep nor an own lane keeps the
    // resolver's bare NoModule text
    let mut app = source_pkg(
        "app",
        "use nope::{ x };\n\
         entry fn main() -> i32 { return 0; }\n",
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source("imp", Vis::Self_, "pub fn ignored() -> i64 { return 0; }\n"),
    );
    let g = graph_of(vec![app.freeze()], "app");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert!(
        g.diags[0]
            .msg
            .contains("cannot resolve `nope` — no module with that name is mounted; declare it in your `rut.jsonc` `deps`"),
        "got: {}",
        g.diags[0].msg
    );
}

#[test]
fn the_own_lanes_bare_names_resolve_everywhere() {
    // the ladder: an own-imported enum (member path + when pattern),
    // module const, fn (call + value), and struct all resolve through
    // the target module
    let mut app = source_pkg(
        "app",
        r#"use imp::{ Color, MAX, bump, Boxed };

mod imp;

entry fn main() -> i64 {
    let c = Color::Green;
    let n: i64 = when (c) {
        Color::Red -> 1,
        Color::Green -> 2,
    };
    let f: fn(i64) -> i64 = bump;
    let b = Boxed { v: MAX };
    return f(b.v) + n;
}
"#,
    );
    app.mods.insert(
        "imp".to_string(),
        mod_source(
            "imp",
            Vis::Self_,
            r#"pub enum Color { Red, Green }

pub const MAX: i64 = 10;

pub fn bump(x: i64) -> i64 { return x + 1; }

pub struct Boxed { pub v: i64; }
"#,
        ),
    );
    let g = graph_of(vec![app.freeze()], "app");
    run_main(g, 13); // bump(10) = 11, Green = 2
}

#[test]
fn a_host_dep_keeps_the_d_rut_spelling() {
    // the DEP lanes keep their flavor: a host surface's walk misses
    // name `mod.d.rut` — the file that exists
    let root = "pub mod net;\npub host fn legacy_ping() -> bool;\n";
    let mut children = BTreeMap::new();
    children.insert(
        "net".to_string(),
        mod_source("net", Vis::Pub, "pub host fn connect(url: str) -> i64;\n"),
    );
    let host = rut_driver::Pkg::host_surface("myhost", root, "myhost.d.rut", children)
        .expect("lowers")
        .build();
    let app = source_pkg(
        "app",
        "use myhost::nope::{ x };\n\
         entry fn main() -> i32 { return 0; }\n",
    )
    .manifest(rut_driver::Manifest::lib("app", &["myhost"]))
    .freeze();
    let g = graph_of(vec![host, app], "app");
    assert_eq!(g.diags.len(), 1, "exactly one diagnostic: {:?}", msgs(&g));
    assert!(
        g.diags[0]
            .msg
            .contains("`nope` is not a module of `myhost` — no `mod nope;` under mod.d.rut"),
        "the miss names the Decl flavor's file — the file that exists: {}",
        g.diags[0].msg
    );
}

#[test]
fn a_qualified_fn_value_resolves() {
    // THE WALKED MODULE RESOLVES THE VALUE: a `mod..::fn` path in value
    // position is the fn the path walked to — the binding, the
    // higher-order argument, and the nested module's fn all resolve
    // (the private fn and the type keep their refusals)
    let m_src = r#"pub struct Color { pub r: i32; }

pub fn f(x: i32) -> i32 { return x + 1; }

fn secret() -> i32 { return 0; }

const hidden: i32 = 3;

enum Dim { Low }

pub mod deep;
"#;
    let deep_src = "pub fn twice(x: i32) -> i32 { return x * 2; }\n";
    let mut app = source_pkg(
        "app",
        r#"mod m;

fn apply(g: fn(i32) -> i32, v: i32) -> i32 { return g(v); }

entry fn main() -> i64 {
    let g = m::f;
    let h = m::deep::twice;
    return (g(1) + apply(m::f, 2) + h(5)) as i64;
}
"#,
    );
    app.mods
        .insert("m".to_string(), mod_source("m", Vis::Self_, m_src));
    app.mods.insert(
        "m/deep".to_string(),
        mod_source("m/deep", Vis::Self_, deep_src),
    );
    let g = graph_of(vec![app.freeze()], "app");
    run_main(g, 15); // f(1)=2, f(2)=3, twice(5)=10

    // the controls, over the same module source: the private fn, the
    // module const, the enum, the enum-member segment, and the type are
    // refused with today's messages — each qualified spelling is the
    // law's `m::name`, matching the call lane
    let mut app = source_pkg(
        "app",
        r#"mod m;

entry fn main() -> i64 {
    let g = m::secret;
    let c = m::Color;
    let h = m::hidden;
    let d = m::Dim;
    let l = m::Dim::Low;
    return 0;
}
"#,
    );
    app.mods
        .insert("m".to_string(), mod_source("m", Vis::Self_, m_src));
    app.mods.insert(
        "m/deep".to_string(),
        mod_source("m/deep", Vis::Self_, deep_src),
    );
    let g = graph_of(vec![app.freeze()], "app");
    assert_eq!(
        msgs(&g),
        vec![
            "`m::secret` — `secret` is private to module `m` — visible only inside it and its \
             submodules; declare it `pub` (or `pub(pkg)`) to widen"
                .to_string(),
            "`Color` is a type — construct it (a literal, a struct method, a designated \
             `[constructor]` call), never name it bare"
                .to_string(),
            "`m::hidden` — `hidden` is private to module `m` — visible only inside it and its \
             submodules; declare it `pub` (or `pub(pkg)`) to widen"
                .to_string(),
            "`m::Dim` — `Dim` is private to module `m` — visible only inside it and its \
             submodules; declare it `pub` (or `pub(pkg)`) to widen"
                .to_string(),
            "`m::Dim` — `Dim` is private to module `m` — visible only inside it and its \
             submodules; declare it `pub` (or `pub(pkg)`) to widen"
                .to_string(),
        ],
        "the private fn, module const, enum and member segment keep their refusals"
    );
}
