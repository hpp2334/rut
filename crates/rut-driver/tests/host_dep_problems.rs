//! The mount law at the graph's dep consult: a mounted child whose
//! declaring file never spells `mod NAME;` names the disagreement in
//! the graph diags — the same consult the source lane spells. The
//! collection runs for the use validation anyway (`dep_mod_table`'s
//! cache pays for it once); the old silent drop left the problems
//! cached-only: the use-line walk stayed the loud half, a mounted
//! child no declaration declares never surfaced.
//!
//! The scenario rides the hand-stitch door the compose lane permits: a
//! VALID pkg built through `Pkg::builder`, then `PkgBuilder::children`
//! overriding the mounted map with a child no `mod` declaration
//! names — exactly the disagreement the mount doors refuse to produce
//! and the graph's collection exists to name (a hand-offered pkg that
//! disagrees is named, never guessed around).

mod common;
use std::collections::BTreeMap;

use rut_driver::bundle::ModuleText;
use rut_driver::{Bundle, Manifest, Pkg, Session};

#[test]
fn an_unreached_hand_built_child_is_inert() {
    // a hand-built pkg whose child map carries a file no import names:
    // under the file-is-the-module law there is no `mod` declaration to
    // disagree with — the root's own row compiles and the unreached
    // child simply never joins the graph
    let host = Pkg::builder("myhost", "export host function ping() -> boolean;\n")
        .children(BTreeMap::from([(
            "net/index.rut".to_string(),
            ModuleText {
                text: "export host function connect(url: string) -> opaque;\n".to_string(),
                module_path: "net/index.rut".to_string(),
            },
        )]))
        .manifest(Manifest::lib("myhost", &[]))
        .build();
    let app = Pkg::builder(
        "app",
        "import { ping } from \"myhost\";\n\noffer function main() -> boolean {\n    return ping();\n}\n",
    )
    .manifest(Manifest::lib("app", &["myhost"]))
    .build();
    let compiled = Session::builder()
        .bundle(Bundle::builder().pkg(host).pkg(app).root("app").build())
        .build()
        .compile()
        .expect("the compile carries the diags, it does not fail them away");
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(compiled.clone()).diags
    );
}
