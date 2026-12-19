//! The engine marker's identity law at the compose door. A `builtin`
//! staged from OUTSIDE the embedded constructor — the store mirror, a
//! walked tree, a source zip — carries no marker; it adopts one at the
//! mount iff its bytes are the engine tree's own: the fingerprint over
//! the root body and every declared child, under the embedded list's
//! store-relative paths. The pin rides the marker's reader, the
//! `__builtin_*` spelling law: the engine tree may spell its
//! intrinsics, a forged variant may not.

use std::collections::BTreeMap;

use rut_ast::Vis;
use rut_compiler::ModSource;
use rut_driver::{BundleBuilder, Pkg, Session, BUILTIN_FILES, BUILTIN_PKG};

/// The consumer: it declares the reflect capability and calls
/// `type_of`, whose body spells `__builtin_typeof` — a word only the
/// engine tree may spell.
const APP: &str = "offer fn main() -> i32 {\n    \
                   let t = builtin::reflect::type_of<i32>();\n    \
                   if (t.name() != \"i32\") {\n        return 1;\n    }\n    \
                   return 0;\n}\n";

/// The embedded tree staged by hand off the public file list: the root
/// body plus every child under its mod path — and NO marker (the
/// builder never sets one). `forge` names the child whose text gains
/// one trailing line: a forged variant of the tree.
fn staged_builtin(forge: Option<&str>) -> Pkg {
    // [0] is the manifest, [1] the root `src/mod.rut`, the rest the children
    let root = BUILTIN_FILES[1].1;
    let mut mods = BTreeMap::new();
    for (path, text) in &BUILTIN_FILES[2..] {
        let name = path.trim_start_matches("src/").trim_end_matches(".rut");
        let text = match forge {
            Some(f) if f == name => format!("{text}\n// a forged variant\n"),
            _ => text.to_string(),
        };
        mods.insert(
            name.to_string(),
            ModSource {
                path: name.to_string(),
                vis: Vis::Pub,
                text,
                file: format!("{name}.rut"),
            },
        );
    }
    Pkg::builder(BUILTIN_PKG, root)
        .children(mods)
        // the embedded manifest's one capability line rides too, as the
        // store mirror carries it — the gate's declaring side reads the
        // pkg's own manifest (the manifest is no part of the identity)
        .manifest(rut_driver::Manifest {
            builtin: rut_driver::Builtin { reflect: true },
            ..rut_driver::Manifest::lib(BUILTIN_PKG, &[])
        })
        .build()
}

/// `app` composed OVER the staged builtin (first-add wins: the staged
/// pkg is offered, so the compile's auto-offer of the embedded tree
/// stands down).
fn compile(builtin: Pkg) -> rut_driver::Compiled {
    // the consumer's own manifest declares the capability (the gate is
    // the manifest's, never the use line's)
    let manifest = rut_driver::Manifest {
        builtin: rut_driver::Builtin { reflect: true },
        ..rut_driver::Manifest::lib("app", &[])
    };
    let bundle = BundleBuilder::module("app", APP)
        .manifest(manifest)
        .pkg(builtin)
        .build();
    Session::builder()
        .bundle(bundle)
        .build()
        .compile()
        .expect("the world composes")
}

/// The engine tree's own bytes adopt the marker wherever they come
/// from: the staged pkg compiles exactly like the embedded one — the
/// intrinsic its body spells is the engine's (the forged twin below is
/// what makes this pin mean something: same consumer, one line of
/// difference, and the word is refused).
#[test]
fn the_engine_bytes_adopt_the_marker_from_any_door() {
    let compiled = compile(staged_builtin(None));
    assert!(
        compiled.graph.diags.is_empty(),
        "{}",
        compiled.render_diags()
    );
    assert!(compiled.graph.program.is_some(), "the consumer links");
}

/// One line outside the engine tree — a trailing comment on a single
/// child — and the fingerprint diverges: the same consumer, the same
/// call, and the variant never adopts, so the spelling law refuses the
/// intrinsic the body spells — in the engine's own file. The identity
/// is the BYTES, never the `builtin` name.
#[test]
fn a_forged_variant_never_adopts() {
    let compiled = compile(staged_builtin(Some("reflect")));
    assert!(
        compiled
            .graph
            .diags
            .iter()
            .any(|d| d.msg.contains("only `builtin` may spell it")
                && d.file.as_deref() == Some("builtin/reflect")),
        "{}",
        compiled.render_diags()
    );
}
