//! The surfacing law at the graph's host arm (`ensure_host`): a
//! mounted Host dep whose `mod.d.rut` collection yields problems names
//! them in the graph diags — the same consult the source lane spells.
//! The collection runs for the use validation anyway
//! (`dep_mod_table`'s cache pays for it once); the old silent drop
//! left the problems cached-only: the use-line walk stayed the loud
//! half, a mounted child no declaration declares never surfaced.
//!
//! The scenario rides the hand-stitch door the compose lane permits: a
//! VALID flat surface lowered through `Pkg::host_surface`, then
//! `PkgBuilder::children` overriding the mounted map with a child the
//! surface never declares — exactly the disagreement the mount doors
//! refuse to produce and the graph's collection exists to name (a
//! hand-offered pkg that disagrees is named, never guessed around).

use std::collections::BTreeMap;

use rut_ast::Vis;
use rut_driver::{Bundle, Manifest, ModSource, Mode, Pkg, Session};

#[test]
fn a_host_dep_collection_problem_surfaces_in_the_graph_diags() {
    // the host pkg: a clean flat surface, one stitched-in child no
    // `mod net;` declares
    let host = Pkg::host_surface(
        "myhost",
        "pub host fn ping() -> bool;\n",
        "myhost.d.rut",
        Default::default(),
    )
    .expect("the flat surface lowers")
    .children(BTreeMap::from([(
        "net".to_string(),
        ModSource {
            path: "net".to_string(),
            vis: Vis::Pub,
            text: "pub host fn connect(url: str) -> opaque;\n".to_string(),
            file: "net/mod.d.rut".to_string(),
        },
    )]))
    .manifest(Manifest::lib("myhost", &[]))
    .build();
    // the consumer uses a ROOT row: the use-line walk stays green —
    // only the collection knows the tree disagrees
    let app = Pkg::builder(
        "app",
        "use myhost::{ ping };\n\nentry fn main() -> bool {\n    return ping();\n}\n",
        Mode::Impl,
    )
    .manifest(Manifest::lib("app", &["myhost"]))
    .build();
    let compiled = Session::builder()
        .bundle(Bundle::builder().pkg(host).pkg(app).build())
        .entrypoint("app")
        .build()
        .compile()
        .expect("the compile carries the diags, it does not fail them away");
    let texts: Vec<&str> = compiled
        .graph
        .diags
        .iter()
        .map(|d| d.msg.as_str())
        .collect();
    assert!(
        texts.iter().any(|t| {
            t.contains("`myhost`'s `net/mod.d.rut` is mounted but no `mod net;` declares it")
        }),
        "the collection problem must name the stitched child: {texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|t| t.contains("declarations are the graph: spell `mod net;` in mod.d.rut")),
        "the problem names the declaring file and the fix: {texts:?}"
    );
}

#[test]
fn a_coherent_host_dep_stays_quiet() {
    // the same shape with the declaration present: no problem is
    // invented — the consult names disagreements, never mounts
    let host = Pkg::host_surface(
        "myhost",
        "pub mod net;\npub host fn ping() -> bool;\n",
        "myhost.d.rut",
        BTreeMap::from([(
            "net".to_string(),
            ModSource {
                path: "net".to_string(),
                vis: Vis::Pub,
                text: "pub host fn connect(url: str) -> opaque;\n".to_string(),
                file: "net/mod.d.rut".to_string(),
            },
        )]),
    )
    .expect("the declared tree lowers")
    .manifest(Manifest::lib("myhost", &[]))
    .build();
    let app = Pkg::builder(
        "app",
        "use myhost::{ ping };\n\nentry fn main() -> bool {\n    return ping();\n}\n",
        Mode::Impl,
    )
    .manifest(Manifest::lib("app", &["myhost"]))
    .build();
    let compiled = Session::builder()
        .bundle(Bundle::builder().pkg(host).pkg(app).build())
        .entrypoint("app")
        .build()
        .compile()
        .expect("compiles");
    assert!(
        compiled.graph.diags.is_empty(),
        "a coherent tree collects no problems: {:?}",
        compiled.graph.diags
    );
}
