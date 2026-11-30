//! The mod-mount laws — the `rut.mods` rows grammar and the
//! collection's laws through the run chain. The mount machinery's own
//! pins (declaration-order discovery, the two child spellings, the
//! loud ambiguity, the cycle guard) live in `mods.rs`'s fixture suite
//! — the FS lane the walk actually runs — and the host-tree flavor in
//! `host_mod_tree.rs`/`host_mod_uses.rs`; the discovery machinery
//! itself is the walk's (crate internal since Phase 8). This file
//! keeps the grammar door ([`parse_rows`]) and the collection's
//! consumer-side laws: what the decl rows gathered is what a use
//! binds, and the collection's loud half surfaces as the compile's
//! span-0 diagnostics.

use std::collections::BTreeMap;

use rut_ast::Vis;
use rut_driver::mods::{parse_rows, ModSource};
use rut_driver::{Mounted, MountedBody, RutRun};

/// The consumer compile: the dep world mounted beside an `app` that
/// declares the LAST dep (its own head), the standard harness fold (a
/// chain refusal becomes the span-0 diag the graph lanes carry).
fn compiled_with(deps: &[Mounted], consumer_src: &str) -> rut_driver::GraphOutput {
    let head = deps.last().expect("a dep world").spec.clone();
    let mut run = RutRun::new();
    for dep in deps {
        run = run.mount(dep.clone());
    }
    match run
        .mount(
            Mounted::source("app", consumer_src)
                .manifest(rut_driver::Manifest::lib("app", &[&head])),
        )
        .entrypoint("app")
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

/// The mod map, directory-form records (`NAME/mod.d.rut`) — the
/// Decl flavor the host lowering mounts.
fn mod_map(children: &[(&str, Vis, &str)]) -> BTreeMap<String, ModSource> {
    let mut mods = BTreeMap::new();
    for (path, vis, text) in children {
        mods.insert(
            path.to_string(),
            ModSource {
                path: path.to_string(),
                vis: *vis,
                text: text.to_string(),
                file: format!("{path}/mod.d.rut"),
            },
        );
    }
    mods
}

/// The hand-built spelling — a Host body with NO lowered rows, for
/// the shape the lowering refuses (a declared child with no mounted
/// module is the lowering's loud error): exactly the loud-half
/// fixture.
fn raw_host_pkg(root: &str, children: &[(&str, Vis, &str)]) -> Mounted {
    Mounted {
        spec: "myhost".to_string(),
        body: MountedBody::Host {
            host_funcs: vec![],
            consts: vec![],
            native_types: vec![],
            native_fns: vec![],
            native_impls: vec![],
            root_surface: Some(root.to_string()),
        },
        mods: mod_map(children),
        ..Default::default()
    }
}

/// The plan's host tree: root + net + net/tls, the private probe
/// riding beside the pub handshake.
fn myhost() -> Mounted {
    rut_driver::lower_decl_module(
        "pub mod net;\npub host fn legacy_ping() -> bool;\n",
        &mod_map(&[
            (
                "net",
                Vis::Pub,
                "pub mod tls;\npub host fn connect(url: str) -> i64;\n",
            ),
            (
                "net/tls",
                Vis::Pub,
                "host fn private_probe();\npub host fn handshake(c: i64) -> i64;\n",
            ),
        ]),
        "myhost.d.rut",
    )
    .expect("the host tree lowers")
    .named("myhost")
}

#[test]
fn rows_round_trip_and_laws() {
    // the `rut.mods` grammar's refusals — the parse door stays the
    // rows' public face (the write side is the packer's; the round
    // trip through a packed pkg rides `mods.rs`'s
    // `a_mod_package_packs_rows_and_loads_the_same_tree`)
    let err = parse_rows(r#"{"layout": "x"}"#).unwrap_err();
    assert!(err.contains("no `\"\"` row"), "{err}");
    let err = parse_rows(r#"{"": "x", "a/b/": "y"}"#).unwrap_err();
    assert!(err.contains("is not a module path"), "{err}");
    let err = parse_rows(r#"{"": "x", "a": 3}"#).unwrap_err();
    assert!(err.contains("expected the module's source text"), "{err}");
    // a carried-but-undeclared row: the children map attaches to the
    // pkg directly, and the mount lane's law surfaces where the
    // compile reports it (the span-0 diag names the carried file)
    let (_, rows) = parse_rows(
        r#"{"": "mod a;\n", "a": "pub fn one() -> i32 { return 1; }\n", "b": "pub fn two() -> i32 { return 2; }\n"}"#,
    )
    .unwrap();
    let mut pkg = Mounted::source("app", "mod a;\nentry fn main() {}\n");
    for (path, text) in rows {
        let file = format!("{path}/mod.rut");
        pkg.mods.insert(
            path.clone(),
            ModSource {
                path,
                vis: Vis::Self_,
                text,
                file,
            },
        );
    }
    let compiled = RutRun::new()
        .mount(pkg)
        .entrypoint("app")
        .compile()
        .expect("the compile carries the diags");
    assert!(
        compiled.graph.diags.iter().any(|d| d
            .msg
            .contains("`b/mod.rut` is carried but no `mod b;` declares it")
            || d.msg
                .contains("`b/mod.rut` is mounted but no `mod b;` declares it")),
        "{:?}",
        compiled.graph.diags
    );
}

#[test]
fn a_host_tree_collects_its_decl_rows() {
    // the phase-2 collection, seen through its consumer: every row the
    // per-module collection gathered (root flat rows, the `net` edge,
    // the `net/tls` leaves) is exactly what a use binds — the pub
    // rows cross at every depth, and the leaf gate's verdicts read the
    // rows it collected (an absent name vs a collected-but-private one
    // diagnose differently)
    let out = compiled_with(
        &[myhost()],
        "use myhost::{ legacy_ping };\nuse myhost::net::{ connect };\n\
         use myhost::net::tls::handshake;\n\nentry fn main() {}\n",
    );
    assert!(out.diags.is_empty(), "the pub rows bind: {:?}", out.diags);
    // an ABSENT name: not collected — the refusal names the walked
    // module (and its `mod.d.rut` record)
    let out = compiled_with(
        &[myhost()],
        "use myhost::net::tls::nope;\nentry fn main() {}\n",
    );
    assert!(
        out.diags.iter().any(|d| d
            .msg
            .contains("`nope` is not declared in `myhost`'s module `net/tls` (net/tls/mod.d.rut)")),
        "{:?}",
        out.diags
    );
    // a COLLECTED-but-private name: the row exists, the vis gate reads
    // it — a bare `host fn` keeps its privacy
    let out = compiled_with(
        &[myhost()],
        "use myhost::net::tls::private_probe;\nentry fn main() {}\n",
    );
    assert!(
        out.diags.iter().any(|d| d.msg.contains(
            "`private_probe` in `myhost::net::tls` is not `pub` — only `pub` names cross packages"
        )),
        "{:?}",
        out.diags
    );
}

#[test]
fn the_host_tree_checks_speak_the_mod_d_rut_spelling() {
    // the loud half names the Decl flavor's files — the records the
    // errors point at are the ones that exist. Through the run chain
    // the walk is the loud half: a consumer walking INTO a declared
    // child the tree does not carry diagnoses at the use line, naming
    // the declaring file's `mod.d.rut` record (the same file the
    // collection's own problem list spells)
    let out = compiled_with(
        &[raw_host_pkg(
            "pub mod net;\npub host fn legacy_ping() -> bool;\n",
            &[(
                "net",
                Vis::Pub,
                "pub mod tls;\npub host fn connect(url: str) -> i64;\n",
            )],
        )],
        "use myhost::net::tls::handshake2;\nentry fn main() {}\n",
    );
    assert!(
        out.diags.iter().any(|d| d
            .msg
            .contains("`tls` is not a module of `myhost` — no `mod tls;` under net/mod.d.rut")),
        "{:?}",
        out.diags
    );
    // the walked module's own record names `mod.d.rut` too: an absent
    // leaf under a MOUNTED child points at `net/tls/mod.d.rut`
    // (pin above, `a_host_tree_collects_its_decl_rows`) — the files
    // the errors name are the ones the flavor mounted
}

#[test]
fn a_source_tree_collects_exactly_as_before() {
    // the lib shape is untouched by the host arm: Impl children,
    // `mod.rut` spellings, no host rows — the tree compiles clean and
    // the child's pub row binds
    let mut app = Mounted::source(
        "app",
        "mod layout;\nentry fn main() -> i32 { return layout::span(); }\n",
    );
    app.mods.insert(
        "layout".to_string(),
        ModSource {
            path: "layout".into(),
            vis: Vis::Pub,
            text: "pub fn span() -> i32 { return 1; }\n".into(),
            file: "layout/mod.rut".into(),
        },
    );
    let compiled = RutRun::new()
        .mount(app)
        .entrypoint("app")
        .compile()
        .expect("the source tree compiles");
    assert!(
        compiled.graph.diags.is_empty(),
        "{:?}",
        compiled.graph.diags
    );
    assert!(compiled.graph.program.is_some());
}

#[test]
fn a_pub_use_joins_the_module_surface_a_private_use_does_not() {
    // the re-export law, through its consumers: a `pub use`'s imported
    // names ride the module's decl rows (the gates read them like any
    // decl), a `pub(pkg) use` carries its own vis, and a private `use`
    // imports only — no row, so a consumer naming it finds nothing
    let util = Mounted::source(
        "util",
        "pub fn helper() -> i32 { return 1; }\n\
         pub fn Widget() -> i32 { return 2; }\n\
         pub fn scoped() -> i32 { return 3; }\n",
    )
    .manifest(rut_driver::Manifest::lib("util", &[]));
    let mid = Mounted::source(
        "mid",
        "pub use util::{ Widget };\n\
         use util::{ helper };\n\
         pub(pkg) use util::{ scoped };\n",
    )
    .manifest(rut_driver::Manifest::lib("mid", &["util"]));
    // the pub re-export crosses
    let out = compiled_with(
        &[util.clone(), mid.clone()],
        "use mid::{ Widget };\nentry fn main() {}\n",
    );
    assert!(
        out.diags.is_empty(),
        "the pub re-export binds: {:?}",
        out.diags
    );
    // the scoped spelling carries its own vis — the gate reads it (a
    // `pub(pkg)` row does not cross a package boundary)
    let out = compiled_with(
        &[util.clone(), mid.clone()],
        "use mid::{ scoped };\nentry fn main() {}\n",
    );
    assert!(
        out.diags.iter().any(|d| d
            .msg
            .contains("`scoped` is not exported by `mid` — mark it `pub` there")),
        "{:?}",
        out.diags
    );
    // the private use imports only: no row — the consumer's use names
    // nothing
    let out = compiled_with(&[util, mid], "use mid::{ helper };\nentry fn main() {}\n");
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("`mid` has no `helper` — unknown import")),
        "{:?}",
        out.diags
    );
}
