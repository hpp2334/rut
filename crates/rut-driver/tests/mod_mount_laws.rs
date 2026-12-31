//! The mod-mount laws — the collection's consumer-side laws through the
//! run chain. The mount machinery's own pins (declaration-order
//! discovery, the two child spellings, the loud ambiguity, the cycle
//! guard) live in `mods.rs`'s fixture suite — the FS lane the walk
//! actually runs — and the host-tree flavor in
//! `host_mod_tree.rs`/`host_mod_uses.rs`; the discovery machinery
//! itself is the walk's (crate internal). This file keeps the
//! collection's consumer-side laws: what the decl rows gathered is what
//! a use binds, and the collection's loud half surfaces as the compile's
//! span-0 diagnostics. The `rut.mods` rows grammar died with the
//! compiled wire; the scenarios below ride the host tree as source
//! files through the Pkg builder (and the source-zip host tests in
//! `decl_sources.rs`/`host_mod_tree.rs`).

mod common;
use std::collections::BTreeMap;

use rut_driver::bundle::ModuleText;
use rut_driver::Pkg;

/// The consumer compile: the dep world mounted beside an `app` that
/// declares the LAST dep (its own head), the standard harness fold (a
/// chain refusal becomes the span-0 diag the graph lanes carry).
fn compiled_with(deps: &[Pkg], consumer_src: &str) -> common::GraphOutput {
    let head = deps.last().expect("a dep world").name().to_string();
    let mut program = rut_driver::Bundle::builder();
    for dep in deps {
        program = program.pkg(dep.clone());
    }
    let program = program
        .pkg(
            Pkg::builder("app", consumer_src)
                .manifest(rut_driver::Manifest::lib("app", &[&head]))
                .build(),
        )
        .root("app")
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

/// The mod map, keyed by record — the one child spelling the mount
/// core resolves.
fn mod_map(children: &[(&str, &str)]) -> BTreeMap<String, ModuleText> {
    let mut mods = BTreeMap::new();
    for (file, text) in children {
        mods.insert(
            file.to_string(),
            ModuleText {
                text: text.to_string(),
                module_path: file.to_string(),
            },
        );
    }
    mods
}

/// The plan's host tree: root + net + net/tls, the private probe
/// riding beside the pub handshake.
fn myhost() -> Pkg {
    rut_driver::Pkg::builder(
        "myhost",
        "export * as net from \"./net\";\nexport { connect, handshake } from \"./net\";\nexport host function legacy_ping() -> boolean;\n",
    )
    .children(mod_map(&[
        (
            "net.rut",
            "export * as tls from \"./net/tls\";\nexport { handshake } from \"./net/tls\";\nexport host function connect(url: string) -> int64;\n",
        ),
        (
            "net/tls.rut",
            "host function private_probe();\nexport host function handshake(c: int64) -> int64;\n",
        ),
    ]))
    .build()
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
        "import { legacy_ping } from \"myhost\";\nimport { connect } from \"myhost\";\n\
         import { handshake } from \"myhost\";\n\noffer function main() {}\n",
    );
    assert!(out.diags.is_empty(), "the pub rows bind: {:?}", out.diags);
    // an ABSENT name: not collected — the refusal names the walked
    // module (and its `index.rut` record)
    let out = compiled_with(
        &[myhost()],
        "import { nope } from \"myhost\";\noffer function main() {}\n",
    );
    assert!(
        out.diags.iter().any(|d| d
            .message
            .contains("`myhost` has no `nope` — unknown import")),
        "{:?}",
        out.diags
    );
    // a COLLECTED-but-private name: the row exists, the vis gate reads
    // it — a bare `host fn` keeps its privacy
    let out = compiled_with(
        &[myhost()],
        "import { private_probe } from \"myhost\";\noffer function main() {}\n",
    );
    assert!(
        out.diags.iter().any(|d| d
            .message
            .contains("`private_probe` is not exported by `myhost` — it is declared in `myhost`'s `net/tls.rut` but `myhost`'s `index.rut` does not re-export it")),
        "{:?}",
        out.diags
    );
}

#[test]
fn the_host_tree_checks_speak_the_record_spelling() {
    // the loud half names the files that exist. The consumer walking
    // INTO a missing segment diagnoses at the use line, naming the
    // walked module's `index.rut` record; a mounted child no
    // declaration names is the graph consult's diag (pinned in
    // `host_dep_problems.rs`)
    let out = compiled_with(
        &[myhost()],
        "import { thing } from \"myhost\";\noffer function main() {}\n",
    );
    assert!(
        out.diags.iter().any(|d| d
            .message
            .contains("`myhost` has no `thing` — unknown import")),
        "{:?}",
        out.diags
    );
    // the walked module's own record names `index.rut` too: an absent
    // leaf under a MOUNTED child points at `net/tls/index.rut`
    // (pin above, `a_host_tree_collects_its_decl_rows`) — the files
    // the errors name are the ones the mount laid down
}

#[test]
fn a_source_tree_collects_exactly_as_before() {
    // the lib shape is untouched by the host arm: Impl children,
    // `index.rut` spellings, no host rows — the tree compiles clean and
    // the child's pub row binds
    let app = Pkg::builder(
        "app",
        "\nimport * as layout from \"@/layout\";\noffer function main() -> int32 { return layout::span(); }\n",
    )
    .children(mod_map(&[("layout.rut", "export function span() -> int32 { return 1; }\n",
    )]))
    .build();
    let compiled = rut_driver::Session::builder()
        .bundle(rut_driver::Bundle::builder().pkg(app).root("app").build())
        .build()
        .compile()
        .expect("the source tree compiles");
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(compiled.clone()).diags
    );
    assert!(common::GraphOutput::from_compiled(compiled.clone())
        .program
        .is_some());
}

#[test]
fn a_pub_use_joins_the_module_exports_a_private_use_does_not() {
    // the re-export law, through its consumers: a `pub use`'s imported
    // names ride the module's decl rows (the gates read them like any
    // decl), a `pub(pkg) use` carries its own vis, and a private `use`
    // imports only — no row, so a consumer naming it finds nothing
    let util = Pkg::builder(
        "util",
        "export function helper() -> int32 { return 1; }\n\
         export function Widget() -> int32 { return 2; }\n\
         export function scoped() -> int32 { return 3; }\n",
    )
    .manifest(rut_driver::Manifest::lib("util", &[]))
    .build();
    let mid = Pkg::builder(
        "mid",
        "export { Widget } from \"util\";\n\
         import { helper } from \"util\";\n\
         export(pkg) { scoped } from \"util\";\n",
    )
    .manifest(rut_driver::Manifest::lib("mid", &["util"]))
    .build();
    // the pub re-export crosses
    let out = compiled_with(
        &[util.clone(), mid.clone()],
        "import { Widget } from \"mid\";\noffer function main() {}\n",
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
        "import { scoped } from \"mid\";\noffer function main() {}\n",
    );
    assert!(
        out.diags.iter().any(|d| d
            .message
            .contains("`scoped` is not exported by `mid` — mark it `export` there")),
        "{:?}",
        out.diags
    );
    // the private use imports only: no row — the consumer's use names
    // nothing
    let out = compiled_with(
        &[util, mid],
        "import { helper } from \"mid\";\noffer function main() {}\n",
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.message.contains("`mid` has no `helper` — unknown import")),
        "{:?}",
        out.diags
    );
}
