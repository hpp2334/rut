//! The host-row MOD TREE, phase 2: QUALIFIED BINDING — a consumer
//! spells `import { connect } from "myhost";` (deep paths included,
//! `myhost::net::tls::handshake`) and the leaf binds through the
//! foreigns gate against the dep exports' path-qualified row; calling
//! it executes the embedder-registered body end to end. The same
//! visibility law as lib deps holds: exported module edges
//! (`export * as net from "./net"`), exported `export host function`
//! leaves (an unannotated `host function` is file-private), and each
//! leaf must be declared in the walked module.
//!
//! The brace law (the residue plan's L3): a braced leaf binds exactly
//! as its unbraced kin — the grammar pops the single-name leaf into
//! `names` for both spellings (`import { C } from "pkg";` and
//! `import { C } from "pkg";` shape identically), so one binding key (the
//! head-stripped composed spelling, the decl table's mod-path key)
//! serves both, for the binding AND for the walked-module the
//! diagnostics name.
//!
//! Phase 1's flat lane rides unchanged: `import { legacy_ping } from "myhost";`
//! binds the root row exactly as before, and flat host pkgs are
//! byte-identical.

mod common;
use common as rut_vm;
use std::collections::BTreeMap;

fn mod_source(file: &str, text: &str) -> rut_driver::bundle::ModuleText {
    rut_driver::bundle::ModuleText {
        text: text.to_string(),
        module_path: file.to_string(),
    }
}

/// The plan's target shape, hand-composed: root + net + net/tls.
fn myhost() -> rut_driver::Pkg {
    let root = "export * as net from \"./net\";\nexport { connect, handshake } from \"./net\";\nexport host function legacy_ping() -> boolean;\n";
    let mut children = BTreeMap::new();
    children.insert(
        "net".to_string(),
        mod_source(
            "net.rut",
            "export * as tls from \"./net/tls\";\nexport { handshake } from \"./net/tls\";\nexport host function connect(url: string) -> int64;\n",
        ),
    );
    children.insert(
        "net/tls".to_string(),
        mod_source(
            "net/tls.rut",
            "export host function handshake(c: int64) -> int64;\n",
        ),
    );
    rut_driver::Pkg::builder("myhost", root)
        .children(children)
        .build()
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

fn compile(host: rut_driver::Pkg, src: &str) -> common::GraphOutput {
    let head = host.name().to_string();
    let program = rut_driver::Bundle::builder()
        .pkg(host)
        .pkg(
            // the app DECLARES its use (the host surface's spec)
            rut_driver::Pkg::builder("app", src)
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
        "import { connect } from \"myhost\";\n\noffer function main() -> int64 {\n    return connect(\"hello\");\n}\n",
    );
    assert!(out.diags.is_empty(), "diags: {:?}", out.diags);
    assert!(out.program.is_some());
}

#[test]
fn a_deep_single_name_spelling_binds() {
    // `import { handshake } from "myhost";` — the deep path, the leaf
    // popped into names by the use grammar
    let out = compile(
        myhost(),
        "import { handshake } from \"myhost\";\n\noffer function main() -> int64 {\n    return handshake(7);\n}\n",
    );
    assert!(out.diags.is_empty(), "diags: {:?}", out.diags);
}

#[test]
fn a_deep_braced_spelling_binds_like_its_unbraced_kin() {
    // the brace law (the residue plan's L3, task B): the braced twin of
    // the spelling above binds exactly as its kin. The plan pinned this
    // scenario as a flip — the braced form refused "`handshake` is not
    // exported by `myhost`" while the unbraced form
    // bound — but the divergence verified GONE at this base: the use
    // grammar pops the single-name leaf into `names` for BOTH spellings
    // (`crates/rut-ast/src/parser/frame/import.rs`, the `UseFrame` pop), so the
    // binding rows shape identically and one head-stripped composed key
    // (`net::tls::handshake` — the decl table's root-relative mod-path
    // key) serves binding and diagnostics alike. The scenario stays;
    // the expectation is binding.
    let out = compile(
        myhost(),
        "import { handshake } from \"myhost\";\n\noffer function main() -> int64 {\n    return handshake(7);\n}\n",
    );
    assert!(out.diags.is_empty(), "diags: {:?}", out.diags);
    assert!(out.program.is_some());
}

#[test]
fn a_flat_root_row_binds_unchanged() {
    // phase 1's lane: the flat use of a ROOT row is today's shape
    let out = compile(
        myhost(),
        "import { legacy_ping } from \"myhost\";\n\noffer function main() -> nil {\n    let _ = legacy_ping();\n}\n",
    );
    assert!(out.diags.is_empty(), "diags: {:?}", out.diags);
}

#[test]
fn a_flat_use_never_reaches_into_the_tree() {
    // a child leaf reachable only through the `net` namespace is not a
    // flat export of the package root: without a barrel re-export the
    // flat spelling is the unknown import
    let host = {
        let root =
            "export * as net from \"./net\";\nexport host function legacy_ping() -> boolean;\n";
        let mut children = BTreeMap::new();
        children.insert(
            "net".to_string(),
            mod_source(
                "net.rut",
                "export host function connect(url: string) -> int64;\n",
            ),
        );
        rut_driver::Pkg::builder("myhost", root)
            .children(children)
            .build()
    };
    let out = compile(
        host,
        "import { connect } from \"myhost\";\n\noffer function main() -> nil {\n    let _ = connect(\"x\");\n}\n",
    );
    assert!(
        out.diags.iter().any(
            |d| d.message.contains("`connect` is not exported by `myhost`")
                && d.message.contains("does not re-export it")
        ),
        "the flat spelling of a child row is rejected at the use line: {:?}",
        out.diags
    );
}

#[test]
fn a_wrong_leaf_is_diagnosed_against_the_walked_module() {
    let out = compile(
        myhost(),
        "import { nope } from \"myhost\";\n\noffer function main() -> nil {}\n",
    );
    assert!(
        out.diags.iter().any(|d| d
            .message
            .contains("`myhost` has no `nope` — unknown import")),
        "the wrong leaf is named: {:?}",
        out.diags
    );
    // deep: the walked module is the child's child — braced AND
    // unbraced alike (the brace law's diag half: one walked-module key,
    // the root-relative `net/tls`, names the module for both spellings)
    let out = compile(
        myhost(),
        "import { nope } from \"myhost\";\n\noffer function main() -> nil {}\n",
    );
    assert!(
        out.diags.iter().any(|d| d
            .message
            .contains("`myhost` has no `nope` — unknown import")),
        "the deep wrong leaf names the walked module: {:?}",
        out.diags
    );
    let out = compile(
        myhost(),
        "import { nope } from \"myhost\";\n\noffer function main() -> nil {}\n",
    );
    assert!(
        out.diags.iter().any(|d| d
            .message
            .contains("`myhost` has no `nope` — unknown import")),
        "the unbraced deep wrong leaf names the same walked module: {:?}",
        out.diags
    );
}

#[test]
fn a_bare_host_fn_leaf_does_not_cross() {
    // `host fn` (no `pub`) in the child: the row is collected (the
    // declaration EXISTS) but is not `pub` — the leaf gate refuses
    let host = {
        let root = "export * as net from \"./net\";\n";
        let mut children = BTreeMap::new();
        children.insert(
            "net".to_string(),
            mod_source("net.rut", "host function connect(url: string) -> int64;\n"),
        );
        rut_driver::Pkg::builder("myhost", root)
            .children(children)
            .build()
    };
    let out = compile(
        host,
        "import { net } from \"myhost\";\n\noffer function main() -> nil {\n    let _ = net::connect(\"x\");\n}\n",
    );
    assert!(
        out.diags.iter().any(|d| d
            .message
            .contains("`net.connect` — `connect` is not exported by `net.rut`")),
        "a bare `host fn` leaf is private: {:?}",
        out.diags
    );
}

#[test]
fn a_bare_mod_edge_is_invisible_from_outside() {
    let host = {
        let root = "\nexport host function legacy_ping() -> boolean;\n";
        let mut children = BTreeMap::new();
        children.insert(
            "net".to_string(),
            mod_source(
                "net.rut",
                "export host function connect(url: string) -> int64;\n",
            ),
        );
        rut_driver::Pkg::builder("myhost", root)
            .children(children)
            .build()
    };
    let out = compile(
        host,
        "import { connect } from \"myhost\";\n\noffer function main() -> nil {\n    let _ = connect(\"x\");\n}\n",
    );
    assert!(
        out.diags.iter().any(
            |d| d.message.contains("`connect` is not exported by `myhost`")
                && d.message.contains("does not re-export it")
        ),
        "an unreached child is invisible from outside the package: {:?}",
        out.diags
    );
}

#[test]
fn a_qualified_host_call_runs_the_registered_body() {
    // the e2e: a rut unit imports the myhost fixture's rows and CALLS
    // them through the provider policy
    let src = "import { legacy_ping, net } from \"myhost\";\n\noffer function main() -> int64 {\n    if (!legacy_ping()) { return 1; }\n    let o = net::connect(\"abc\");\n    let _p = net::tls::handshake(o);\n    return 6;\n}\n";
    let mut b = rut_driver::Bundle::builder().root("app");
    for p in common::fixture_pkgs("myhost") {
        b = b.pkg(p.clone());
    }
    let program = b
        .pkg(
            rut_driver::Pkg::builder("app", src)
                .manifest(rut_driver::Manifest::lib("app", &["myhost"]))
                .build(),
        )
        .build();
    let limits = rut_vm::interp::Limits::default();
    let mut vm = common::boot_program(program, limits, None);
    let n: i64 = vm.call("main", ()).expect("runs");
    assert_eq!(n, 6, "the fixture bodies ran");
}

#[test]
fn the_fixture_generic_host_row_binds_named_and_namespace() {
    let src = "import { pick, net } from \"fixture\";\n\noffer function main() -> int32 {\n    return pick::<int32>(7) + net::pick::<int32>(9);\n}\n";
    let build = || {
        let mut b = rut_driver::Bundle::builder().root("app");
        for p in common::fixture_pkgs("fixture") {
            b = b.pkg(p.clone());
        }
        b.pkg(
            rut_driver::Pkg::builder("app", src)
                .manifest(rut_driver::Manifest::lib("app", &["fixture"]))
                .build(),
        )
        .build()
    };
    let compiled = rut_driver::Session::builder()
        .bundle(build())
        .build()
        .compile()
        .expect("composes");
    assert!(
        compiled.diags().is_empty(),
        "diags: {}",
        compiled.render_diags()
    );
    assert!(
        !compiled.render_diags().contains("(L1)"),
        "no internal (L1) tag:\n{}",
        compiled.render_diags()
    );
    let demands: Vec<_> = compiled
        .emitted()
        .expect("emitted")
        .host_demands
        .iter()
        .filter(|d| d.package_name == "fixture" && d.leaf == "pick")
        .collect();
    assert_eq!(demands.len(), 1, "one pick demand: {demands:?}");
    assert_eq!(demands[0].type_params, 1);
    assert_eq!(
        demands[0].params,
        vec![
            rut_abi::shape::Shape::elem(rut_abi::shape::TY_UINT32),
            rut_abi::shape::Shape::elem(rut_abi::shape::TY_INT32)
        ]
    );
    let mut vm = common::boot_program(build(), rut_vm::interp::Limits::default(), None);
    let n: i32 = vm.call("main", ()).expect("runs");
    assert_eq!(n, 16, "named and namespace generic host calls both ran");
}

#[test]
fn an_async_mod_row_binds_through_the_qualified_spelling() {
    // `host async fn` under a mod: the row family registers on the
    // path-qualified name and the qualified use binds the leaf (the
    // call site mints the host future at the async call site)
    let host = {
        let root = "export * as net from \"./net\";\nexport { probe } from \"./net\";\n";
        let mut children = BTreeMap::new();
        children.insert(
            "net".to_string(),
            mod_source(
                "net.rut",
                "export host async function probe(k: string) -> int64;\n",
            ),
        );
        rut_driver::Pkg::builder("fixture", root)
            .children(children)
            .build()
    };
    let mut program = rut_driver::Bundle::builder();
    program = program.pkg(host);
    program = program.pkg(
        // the app DECLARES its uses (the fixture surface)
        rut_driver::Pkg::builder(
            "app",
            "import { launch_future } from \"builtin\";\nimport { probe } from \"fixture\";\n\nasync function job() -> nil {\n    let n = await probe(\"k\");\n    let _ = n;\n}\n\noffer function main() -> nil {\n    launch_future(job());\n}\n",
        )
        .manifest(rut_driver::Manifest::lib("app", &["fixture"]))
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
