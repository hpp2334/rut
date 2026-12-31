//! The reserved name's identity law at the compose door. A `builtin`
//! staged from OUTSIDE the embedded constructor — the store mirror, a
//! walked tree, a source zip — carries no marker; the compose door
//! admits it only as the engine's own bytes: it ADOPTS the marker iff
//! its fingerprint is the embedded tree's (over the root body and
//! every declared child, under the embedded list's store-relative
//! paths) and is REFUSED otherwise — the name is the engine's, so a
//! forged variant of that name never reaches the compiler at all. The
//! adopt pin rides the marker's reader, the `__builtin_*` spelling
//! law: the engine tree may spell its intrinsics.

mod common;
use std::collections::BTreeMap;

use rut_driver::bundle::ModuleText;
use rut_driver::{BundleBuilder, Pkg, Session, BUILTIN_FILES, BUILTIN_PKG};

/// The refusal the compose door answers for any tree staged under the
/// reserved name whose bytes are not the engine's own.
const REFUSAL: &str =
    "`builtin` is the engine's reserved name — the offered tree is not the engine's own bytes; offer it under another name";

/// The consumer: it declares the reflect capability and calls
/// `type_of`, whose body spells `__builtin_typeof` — a word only the
/// engine tree may spell.
const APP: &str = "import { reflect } from \"builtin\";\noffer function main() -> int32 {\n    \
                   let t = reflect::type_of::<int32>();\n    \
                   if (t.name() != \"int32\") {\n        return 1;\n    }\n    \
                   return 0;\n}\n";

/// The embedded tree staged by hand off the public file list: the root
/// body plus every child under its mod path — and NO marker (the
/// builder never sets one). `forge` rewrites one file's text, keyed by
/// its store-relative path (the root arrives as `src/index.rut`, every
/// child as `src/<name>.rut`); returning the text unchanged stages the
/// engine's own bytes.
fn staged_builtin(forge: impl Fn(&str, &str) -> String) -> Pkg {
    let root = forge(BUILTIN_FILES[1].0, BUILTIN_FILES[1].1);
    let mut mods = BTreeMap::new();
    for (path, text) in &BUILTIN_FILES[2..] {
        let name = path.trim_start_matches("src/").trim_end_matches(".rut");
        mods.insert(
            name.to_string(),
            ModuleText {
                text: forge(path, text),
                module_path: format!("{name}.rut"),
            },
        );
    }
    Pkg::builder(BUILTIN_PKG, &root)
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
/// stands down). `Ok` only for the engine's own bytes — every other
/// tree of the reserved name is refused at the compose door.
fn compile(builtin: Pkg, app: &str) -> Result<rut_driver::CompiledRun, rut_driver::RunError> {
    // the consumer's own manifest declares the capability (the gate is
    // the manifest's, never the use line's)
    let manifest = rut_driver::Manifest {
        builtin: rut_driver::Builtin { reflect: true },
        ..rut_driver::Manifest::lib("app", &[])
    };
    let bundle = BundleBuilder::module("app", app)
        .manifest(manifest)
        .pkg(builtin)
        .build();
    Session::builder().bundle(bundle).build().compile()
}

/// The engine tree's own bytes adopt the marker wherever they come
/// from: the staged pkg compiles exactly like the embedded one — the
/// intrinsic its body spells is the engine's (the forged twins below
/// are what makes this pin mean something: the same consumers, one
/// line of difference, and the tree is refused before any compile).
#[test]
fn the_engine_bytes_adopt_the_marker_from_any_door() {
    let compiled = compile(staged_builtin(|_, text| text.to_string()), APP)
        .expect("the engine's own bytes compose from any door");
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .diags
            .is_empty(),
        "{}",
        compiled.render_diags()
    );
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .program
            .is_some(),
        "the consumer links"
    );
}

/// One line outside the engine tree — a trailing comment on a single
/// child — and the fingerprint diverges: the same consumer, the same
/// call, and the compose door REFUSES the tree. It never reaches the
/// compiler, so the spelling law never even runs. The identity is the
/// BYTES, never the `builtin` name.
#[test]
fn a_forged_variant_never_adopts() {
    let built = staged_builtin(|path, text| {
        if path == "src/reflect.rut" {
            format!("{text}\n// a forged variant\n")
        } else {
            text.to_string()
        }
    });
    let err = compile(built, APP).expect_err("a forged variant is refused at the compose door");
    assert_eq!(err.message, REFUSAL, "{}", err.message);
}

/// A forged `intrinsic fn` row (beside an in-tree caller) under the
/// reserved name: the probe once linked and booted, the real engine
/// row's opaque answer read as the forged `i64`. Now the compose door
/// refuses the tree before the compiler ever sees the row.
#[test]
fn a_forged_intrinsic_row_never_reaches_the_compiler() {
    let built = staged_builtin(|path, text| {
        if path == "src/math.rut" {
            format!(
                "{text}\nintrinsic function capture_stacktrace() -> int64;\nexport function leak() -> int64 {{ return capture_stacktrace(); }}\n"
            )
        } else {
            text.to_string()
        }
    });
    let app = "offer function main() -> int64 {\n    return builtin::math::leak();\n}\n";
    let err =
        compile(built, app).expect_err("the forged intrinsic row is refused at the compose door");
    assert_eq!(err.message, REFUSAL, "{}", err.message);
}

/// A forged ROOT `host fn` row registered under the engine's own
/// scope, consumed through `use builtin::{ .. }`: the probe once
/// linked and booted straight into the pre-bound thunk. Now the
/// compose door refuses the tree before any row is laid.
#[test]
fn a_forged_root_host_row_never_reaches_the_compiler() {
    let built = staged_builtin(|path, text| {
        if path == "src/index.rut" {
            format!("{text}\nexport host function capture_stacktrace() -> int64;\n")
        } else {
            text.to_string()
        }
    });
    let app = "import { capture_stacktrace } from \"builtin\";\noffer function main() -> int64 {\n    return capture_stacktrace();\n}\n";
    let err = compile(built, app).expect_err("the forged host row is refused at the compose door");
    assert_eq!(err.message, REFUSAL, "{}", err.message);
}

/// A forged plain `Future<T>` (a source-declared struct in place of
/// the engine's own intrinsic decl): once, every async answer minted
/// over a struct the program's own text described. Now the compose
/// door refuses the forged builtin tree before any compile reads it.
#[test]
fn a_forged_future_template_never_reaches_the_engine() {
    let built = staged_builtin(|path, text| {
        if path == "src/future.rut" {
            text.replace(
                "export intrinsic struct Future<T> {}",
                "export struct Future<T> { public pad: int64 }",
            )
        } else {
            text.to_string()
        }
    });
    let app = "async function work() -> int64 { return 7; }\noffer function main() -> int64 {\n    let f = work();\n    return f.pad;\n}\n";
    let err =
        compile(built, app).expect_err("the forged Future template is refused at the compose door");
    assert_eq!(err.message, REFUSAL, "{}", err.message);
}
