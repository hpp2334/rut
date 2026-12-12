//! The host `.d.rut` MOD TREE, phase 2: QUALIFIED BINDING — a consumer
//! spells `use myhost::net::{ connect }` (deep paths included,
//! `myhost::net::tls::handshake`) and the leaf binds through the
//! externs gate against the dep surface's path-qualified row; calling
//! it executes the embedder-registered body end to end. The same
//! visibility law as lib deps holds: `pub mod` edges (a bare `mod` is
//! invisible from outside), `pub host fn` leaves (a bare `host fn` is
//! private), and each leaf must be declared in the walked module.
//!
//! The brace law (the residue plan's L3): a braced leaf binds exactly
//! as its unbraced kin — the grammar pops the single-name leaf into
//! `names` for both spellings (`use pkg::A::B::C;` and
//! `use pkg::A::B::{ C }` shape identically), so one binding key (the
//! head-stripped composed spelling, the decl table's mod-path key)
//! serves both, for the binding AND for the walked-module the
//! diagnostics name.
//!
//! Phase 1's flat lane rides unchanged: `use myhost::{ legacy_ping }`
//! binds the root row exactly as before, and flat host pkgs are
//! byte-identical.

use std::collections::BTreeMap;

use rut_vm::interp::Vm;
use rut_vm::HostPkg;

fn mod_source(path: &str, vis: rut_ast::Vis, text: &str) -> rut_compiler::ModSource {
    rut_compiler::ModSource {
        path: path.to_string(),
        vis,
        text: text.to_string(),
        file: format!("{path}/mod.d.rut"),
    }
}

/// The plan's target shape, hand-lowered: root + net + net/tls.
fn myhost() -> rut_driver::Pkg {
    let root = "pub mod net;\npub host fn legacy_ping() -> bool;\n";
    let mut children = BTreeMap::new();
    children.insert(
        "net".to_string(),
        mod_source(
            "net",
            rut_ast::Vis::Pub,
            "pub mod tls;\npub host fn connect(url: str) -> i64;\n",
        ),
    );
    children.insert(
        "net/tls".to_string(),
        mod_source(
            "net/tls",
            rut_ast::Vis::Pub,
            "pub host fn handshake(c: i64) -> i64;\n",
        ),
    );
    rut_driver::Pkg::host_surface("myhost", root, "myhost.d.rut", children)
        .expect("lowers")
        .build()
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

fn compile(host: rut_driver::Pkg, src: &str) -> rut_compiler::GraphOutput {
    let head = host.name().to_string();
    let program = rut_driver::Bundle::builder()
        .pkg(host)
        .pkg(
            // the app DECLARES its use (the host surface's spec)
            rut_driver::Pkg::builder("app", src, rut_driver::Mode::Impl)
                .manifest(rut_driver::Manifest::lib("app", &[&head]))
                .build(),
        )
        .root("app")
        .build();
    graph_of(
        rut_driver::Session::builder()
            .bundle(program)
            .build()
            .compile(),
    )
}

#[test]
fn a_qualified_host_use_binds_and_calls() {
    let out = compile(
        myhost(),
        "use myhost::net::{ connect };\n\nentry fn main() -> i64 {\n    return connect(\"hello\");\n}\n",
    );
    assert!(out.diags.is_empty(), "diags: {:?}", out.diags);
    assert!(out.program.is_some());
}

#[test]
fn a_deep_single_name_spelling_binds() {
    // `use myhost::net::tls::handshake;` — the deep path, the leaf
    // popped into names by the use grammar
    let out = compile(
        myhost(),
        "use myhost::net::tls::handshake;\n\nentry fn main() -> i64 {\n    return handshake(7);\n}\n",
    );
    assert!(out.diags.is_empty(), "diags: {:?}", out.diags);
}

#[test]
fn a_deep_braced_spelling_binds_like_its_unbraced_kin() {
    // the brace law (the residue plan's L3, task B): the braced twin of
    // the spelling above binds exactly as its kin. The plan pinned this
    // scenario as a flip — the braced form refused "`handshake` is not
    // part of `myhost`'s exported surface" while the unbraced form
    // bound — but the divergence verified GONE at this base: the use
    // grammar pops the single-name leaf into `names` for BOTH spellings
    // (`crates/rut-ast/src/parser/item.rs`, the `UseFrame` pop), so the
    // binding rows shape identically and one head-stripped composed key
    // (`net::tls::handshake` — the decl table's root-relative mod-path
    // key) serves binding and diagnostics alike. The scenario stays;
    // the expectation is binding.
    let out = compile(
        myhost(),
        "use myhost::net::tls::{ handshake };\n\nentry fn main() -> i64 {\n    return handshake(7);\n}\n",
    );
    assert!(out.diags.is_empty(), "diags: {:?}", out.diags);
    assert!(out.program.is_some());
}

#[test]
fn a_flat_root_row_binds_unchanged() {
    // phase 1's lane: the flat use of a ROOT row is today's shape
    let out = compile(
        myhost(),
        "use myhost::{ legacy_ping };\n\nentry fn main() -> nil {\n    let _ = legacy_ping();\n}\n",
    );
    assert!(out.diags.is_empty(), "diags: {:?}", out.diags);
}

#[test]
fn a_flat_use_never_reaches_into_the_tree() {
    // the mod row's surface spelling is `net::connect` — a FLAT use of
    // the bare leaf must not bind it (the qualified law's other half).
    // It never binds, and the use-line leaf gate now says so where the
    // import is written: myhost's ROOT module has no `connect` (the
    // row lives in `net`, the flat spelling walks no tree)
    let out = compile(
        myhost(),
        "use myhost::{ connect };\n\nentry fn main() -> nil {\n    let _ = connect(\"x\");\n}\n",
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("`myhost` has no `connect` — unknown import")),
        "the flat spelling of a mod row is rejected at the use line: {:?}",
        out.diags
    );
}

#[test]
fn a_wrong_leaf_is_diagnosed_against_the_walked_module() {
    let out = compile(
        myhost(),
        "use myhost::net::{ nope };\n\nentry fn main() -> nil {}\n",
    );
    assert!(
        out.diags.iter().any(|d| d
            .msg
            .contains("`nope` is not declared in `myhost`'s module `net`")),
        "the wrong leaf is named: {:?}",
        out.diags
    );
    // deep: the walked module is the child's child — braced AND
    // unbraced alike (the brace law's diag half: one walked-module key,
    // the root-relative `net/tls`, names the module for both spellings)
    let out = compile(
        myhost(),
        "use myhost::net::tls::{ nope };\n\nentry fn main() -> nil {}\n",
    );
    assert!(
        out.diags.iter().any(|d| d
            .msg
            .contains("`nope` is not declared in `myhost`'s module `net/tls`")),
        "the deep wrong leaf names the walked module: {:?}",
        out.diags
    );
    let out = compile(
        myhost(),
        "use myhost::net::tls::nope;\n\nentry fn main() -> nil {}\n",
    );
    assert!(
        out.diags.iter().any(|d| d
            .msg
            .contains("`nope` is not declared in `myhost`'s module `net/tls`")),
        "the unbraced deep wrong leaf names the same walked module: {:?}",
        out.diags
    );
}

#[test]
fn a_bare_host_fn_leaf_does_not_cross() {
    // `host fn` (no `pub`) in the child: the row is collected (the
    // declaration EXISTS) but is not `pub` — the leaf gate refuses
    let host = {
        let root = "pub mod net;\n";
        let mut children = BTreeMap::new();
        children.insert(
            "net".to_string(),
            mod_source(
                "net",
                rut_ast::Vis::Pub,
                "host fn connect(url: str) -> i64;\n",
            ),
        );
        rut_driver::Pkg::host_surface("myhost", root, "myhost.d.rut", children)
            .expect("lowers")
            .build()
    };
    let out = compile(
        host,
        "use myhost::net::{ connect };\n\nentry fn main() -> nil {\n    let _ = connect(\"x\");\n}\n",
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("`connect` in `myhost::net` is not `pub`")),
        "a bare `host fn` leaf is private: {:?}",
        out.diags
    );
}

#[test]
fn a_bare_mod_edge_is_invisible_from_outside() {
    let host = {
        let root = "mod net;\npub host fn legacy_ping() -> bool;\n";
        let mut children = BTreeMap::new();
        children.insert(
            "net".to_string(),
            mod_source(
                "net",
                rut_ast::Vis::Self_,
                "pub host fn connect(url: str) -> i64;\n",
            ),
        );
        rut_driver::Pkg::host_surface("myhost", root, "myhost.d.rut", children)
            .expect("lowers")
            .build()
    };
    let out = compile(
        host,
        "use myhost::net::{ connect };\n\nentry fn main() -> nil {\n    let _ = connect(\"x\");\n}\n",
    );
    assert!(
        out.diags.iter().any(|d| d
            .msg
            .contains("`net` is not visible from outside the package")
            && d.msg.contains("`myhost`'s mod.d.rut")),
        "the edge gate names the surface file: {:?}",
        out.diags
    );
}

#[test]
fn a_qualified_host_call_runs_the_registered_body() {
    // the e2e: a rut unit imports `myhost::net::{ connect }` and CALLS
    // it; the mock row (`net::connect`) executes — the registered
    // body's answer comes back through the bound leaf
    let mut pkg = HostPkg::new("myhost");
    pkg.register::<_, (), bool, _>("legacy_ping", |_vm: &mut Vm| true);
    pkg.register::<_, (&str,), i64, _>("net::connect", |_vm: &mut Vm, url: &str| url.len() as i64);
    pkg.register::<_, (i64,), i64, _>("net::tls::handshake", |_vm: &mut Vm, c: i64| c * 2);
    let program = rut_driver::Bundle::builder()
        .pkg(myhost())
        .pkg(
            // the app DECLARES its use (the myhost host surface)
            rut_driver::Pkg::builder(
                "app",
                "use myhost::net::{ connect };\nuse myhost::net::tls::handshake;\nuse myhost::{ legacy_ping };\n\nentry fn main() -> i64 {\n    let _ = legacy_ping();\n    return handshake(connect(\"abc\"));\n}\n",
                rut_driver::Mode::Impl,
            )
            .manifest(rut_driver::Manifest::lib("app", &["myhost"]))
            .build(),
        )
        .root("app")
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .host(pkg.build())
        .build()
        .compile()
        .expect("compiles");
    assert!(
        compiled.graph.diags.is_empty(),
        "{:?}",
        compiled.graph.diags
    );
    let prog = std::rc::Rc::new(rut_compiler::link::flatten(
        compiled.graph.program.expect("linked"),
    ));
    let mut vm = rut_vm::interp::Vm::builder()
        .program(prog)
        .limits(rut_vm::interp::Limits::default())
        .hosts(compiled.hosts)
        .build()
        .expect("boots");
    let n: i64 = vm.call("main", ()).expect("runs");
    assert_eq!(
        n, 6,
        "connect(\"abc\") = 3, handshake(3) = 6 — the mock bodies ran"
    );
}

#[test]
fn an_async_mod_row_binds_through_the_qualified_spelling() {
    // `host async fn` under a mod: the row family registers on the
    // path-qualified name and the qualified use binds the leaf (the
    // call weaves into the host future at the async call site)
    let host = {
        let root = "pub mod net;\n";
        let mut children = BTreeMap::new();
        children.insert(
            "net".to_string(),
            mod_source(
                "net",
                rut_ast::Vis::Pub,
                "pub host async fn probe(k: str) -> i64;\n",
            ),
        );
        rut_driver::Pkg::host_surface("fixture", root, "fixture.d.rut", children)
            .expect("lowers")
            .build()
    };
    let futures = rut_native::dir_pkgs(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../rut/futures")
            .as_path(),
    )
    .expect("the futures pkg walks");
    let mut program = futures
        .pkgs()
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p));
    program = program.pkg(host);
    program = program.pkg(
        // the app DECLARES its uses (futures + the fixture surface)
        rut_driver::Pkg::builder(
            "app",
            "use futures::{ launch_future };\nuse fixture::net::{ probe };\n\nasync fn job() -> nil {\n    let n = await probe(\"k\");\n    let _ = n;\n}\n\nentry fn main() -> nil {\n    launch_future(job());\n}\n",
            rut_driver::Mode::Impl,
        )
        .manifest(rut_driver::Manifest::lib("app", &["fixture", "futures"]))
        .build(),
    );
    program = program.root("app");
    let out = graph_of(
        rut_driver::Session::builder()
            .bundle(program.build())
            .build()
            .compile(),
    );
    assert!(out.diags.is_empty(), "diags: {:?}", out.diags);
}
