//! Dep hygiene — the nameability law (D5). Mounting stays transitive:
//! A's deps still pull B into the closure and A still compiles against
//! B's mounted rows. What is declaration-scoped is NAMEABILITY: a pkg
//! may `use` exactly the heads it declares itself — `deps` ∪
//! (`dev-deps` only when it is the program root) ∪
//! `core`. A head that is MOUNTED but UNDECLARED by the consumer is
//! D5, naming the mount edge and the fix; unmounted heads keep their
//! shapes (NoModule — pinned unchanged here).
//!
//! The law's doors, each pinned end to end:
//! - the walked world (the run chain's program check + the graph's
//!   `ensure_use`/`validate_qualified_uses` — one door,
//!   `Session::resolve_use`, feeds both);
//! - the dev arm (the root's dev-deps nameable at the root only);
//! - the bundle lane (a source group's in-archive dep: declared → ok,
//!   stripped → D5; the pack lane refuses through the same resolver);
//! - the hand-mounted world (the structural manifest is the one
//!   mechanism — `Manifest::lib(..)` / `parse_manifest(..)`; a missing
//!   row renders D5's host clause).

mod common;
use common::{empty, pack_zip};

use std::path::Path;

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("dep-hygiene-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

/// One manifest with the given `[deps]` rows (`"b": {"path": "../b"}`).
fn manifest(name: &str, deps: &[(&str, &str)]) -> String {
    let rows: Vec<String> = deps
        .iter()
        .map(|(k, v)| format!(r#""{k}": {{"path": "{v}""#).to_string() + "}")
        .collect();
    let table = if rows.is_empty() {
        String::new()
    } else {
        format!(", \"deps\": {{{}}}", rows.join(", "))
    };
    format!(r#"{{"name": "{name}"{table}}}"#)
}

/// A three-pkg walked world: `app` (the root: `[deps]` = `app_deps`,
/// `[dev-deps]` = `dev`), `a` (deps = `a_deps`), `b` (a leaf exporting
/// `pub fn x()`). Tests overwrite `app/src/index.rut` (and sometimes
/// `a`'s) before compiling.
fn world(
    tag: &str,
    app_deps: &[(&str, &str)],
    a_deps: &[(&str, &str)],
    dev: &[(&str, &str)],
) -> rut_testkit::Scratch {
    let root = scratch(tag);
    let app = root.join("app");
    let mut m = manifest("app", app_deps);
    if !dev.is_empty() {
        let rows: Vec<String> = dev
            .iter()
            .map(|(k, v)| format!(r#""{k}": {{"path": "{v}""#).to_string() + "}")
            .collect();
        m.insert_str(
            m.len() - 1,
            &format!(", \"dev-deps\": {{{}}}", rows.join(", ")),
        );
    }
    write(&app, "rut.jsonc", &m);
    write(
        &app,
        "src/index.rut",
        "offer function main() -> int32 { return 1; }\n",
    );
    let a = root.join("a");
    write(&a, "rut.jsonc", &manifest("a", a_deps));
    write(
        &a,
        "src/index.rut",
        "export function mid() -> int32 { return 2; }\n",
    );
    let b = root.join("b");
    write(&b, "rut.jsonc", &manifest("b", &[]));
    write(
        &b,
        "src/index.rut",
        "export function x() -> int32 { return 3; }\n",
    );
    root
}

fn load(dir: &Path) -> rut_driver::Bundle {
    common::load(dir, &empty()).expect("the walk mounts")
}

/// Compile the world's `app` root AS WRITTEN (tests overwrite
/// `app/src/index.rut` before this) — the run chain's composed graph
/// (a use-head miss rides `diags`, not a `RunError`).
fn compile_root(dir: &Path, src: &str) -> common::GraphOutput {
    write(&dir.join("app"), "src/index.rut", src);
    let loaded = load(&dir.join("app"));
    let program = loaded
        .pkgs()
        .iter()
        .cloned()
        .fold(
            rut_driver::Bundle::builder()
                .root(loaded.root_spec().expect("a parsed archive names its root")),
            |b, p| b.pkg(p),
        )
        .build();
    rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .map(common::GraphOutput::from_compiled)
        .expect("the run composes; the miss is a compile diagnostic")
}

/// [`compile_root`], refusing unless the compile produced a diagnostic
/// — the refusal leg (no program, first diag's message).
fn refuse_root(dir: &Path, src: &str) -> String {
    let g = compile_root(dir, src);
    assert!(g.program.is_none(), "expected a refusal, got a program");
    assert_eq!(
        g.diags.len(),
        1,
        "expected one refusal diag: {:?}",
        g.diags
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
    );
    g.diags[0].message.clone()
}

// ---------------------------------------------------------------------
// D5 — mounted but undeclared (the walked world)
// ---------------------------------------------------------------------

#[test]
fn transitive_head_is_mounted_but_undeclared_is_d5() {
    // app deps {a}; a deps {b}; app uses b — b IS in the closure
    // (transitive mounting is untouched), but app never declared it.
    // D5, byte-for-byte: the head, the mount edge ("declared by `a`"),
    // the consumer, and the fix.
    let root = world("d5-text", &[("a", "../a")], &[("b", "../b")], &[]);
    let err = refuse_root(
        &root,
        "import { x } from \"b\";\noffer function main() -> int32 { return x(); }\n",
    );
    assert_eq!(
        err,
        "cannot resolve `b` — `b` is in this program (declared by `a`) but `app` does not declare it; add \"b\": { \"path\": \"..\" } to `app`'s `rut.jsonc` `deps`",
    );
}

#[test]
fn declaring_the_transitive_head_compiles() {
    // the same world with the row added — the fix works: `b` joins
    // app's `deps`, the use is declared, everything compiles
    let root = world(
        "d5-fix",
        &[("a", "../a"), ("b", "../b")],
        &[("b", "../b")],
        &[],
    );
    let g = compile_root(
        &root,
        "import { x } from \"b\";\noffer function main() -> int32 { return x(); }\n",
    );
    assert!(g.diags.is_empty(), "the declared use compiles");
}

#[test]
fn the_use_law_is_the_consumers_own_word_at_every_depth() {
    // `a` (a NON-root pkg) using the mounted `b` it never declared is
    // the same D5, with `a` as the consumer — the program check reads
    // every mounted source's uses, not just the root's. (`b` mounts
    // through the ROOT's row here; `a` still may not name it.)
    let root = world("d5-mid", &[("a", "../a"), ("b", "../b")], &[], &[]);
    write(
        &root.join("a"),
        "src/index.rut",
        "import { x } from \"b\";\nexport function mid() -> int32 { return x(); }\n",
    );
    let err = refuse_root(
        &root,
        "import { mid } from \"a\";\noffer function main() -> int32 { return mid(); }\n",
    );
    assert_eq!(
        err,
        "cannot resolve `b` — `b` is in this program (declared by `app`) but `a` does not declare it; add \"b\": { \"path\": \"..\" } to `a`'s `rut.jsonc` `deps`",
    );
}

// ---------------------------------------------------------------------
// unmounted heads keep their shapes
// ---------------------------------------------------------------------

#[test]
fn unmounted_head_stays_the_bare_nomodule() {
    // D5 is MOUNTED-but-undeclared ONLY: a name nothing mounts is the
    // unchanged NoModule text (never a false D5)
    let root = world("nomodule", &[("a", "../a")], &[], &[]);
    let err = refuse_root(
        &root,
        "import { thing } from \"nosuch\";\noffer function main() -> int32 { return 1; }\n",
    );
    assert_eq!(
        err,
        "cannot resolve `nosuch` — no package of that name is loaded; declare it in your `rut.jsonc` `deps`",
    );
}

// ---------------------------------------------------------------------
// the dev arm — dev-deps are nameable at the root only
// ---------------------------------------------------------------------

#[test]
fn root_dev_deps_are_usable_at_the_root() {
    // app's `dev-deps` mount for the self-build, and the root may NAME
    // them: `use b::` at the root compiles
    let root = world("dev-root", &[("a", "../a")], &[], &[("b", "../b")]);
    let g = compile_root(
        &root,
        "import { x } from \"b\";\noffer function main() -> int32 { return x(); }\n",
    );
    assert!(g.diags.is_empty(), "the root's dev use compiles");
}

#[test]
fn the_same_dev_name_used_by_a_non_root_is_d5() {
    // the flip side: `a` (not the root) naming app's dev-dep is D5 —
    // dev tables mount only for a self-build, and nameability follows
    // the same root-only law (the puller edge is app's dev pass)
    let root = world("dev-nonroot", &[("a", "../a")], &[], &[("b", "../b")]);
    write(
        &root.join("a"),
        "src/index.rut",
        "import { x } from \"b\";\nexport function mid() -> int32 { return x(); }\n",
    );
    let err = refuse_root(
        &root,
        "import { mid } from \"a\";\noffer function main() -> int32 { return mid(); }\n",
    );
    assert_eq!(
        err,
        "cannot resolve `b` — `b` is in this program (declared by `app`) but `a` does not declare it; add \"b\": { \"path\": \"..\" } to `a`'s `rut.jsonc` `deps`",
    );
}

// ---------------------------------------------------------------------
// the bundle lane
// ---------------------------------------------------------------------

/// A packable world: `app` deps {u, g}; `g` deps {u} and USES it; `u`
/// a leaf. Packed, `u` and `g` ride as source groups under the
/// compiled root.
fn bundle_world(tag: &str) -> (rut_testkit::Scratch, Vec<u8>) {
    let root = scratch(tag);
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        r#"{"name": "app", "deps": {"u": {"path": "../u"}, "g": {"path": "../g"}}}"#,
    );
    write(
        &app,
        "src/index.rut",
        "import { leaf } from \"u\";\noffer function go() -> int32 { return leaf(); }\n",
    );
    let u = root.join("u");
    write(&u, "rut.jsonc", r#"{"name": "u"}"#);
    write(
        &u,
        "src/index.rut",
        "export function leaf() -> int32 { return 5; }\n",
    );
    let g = root.join("g");
    write(
        &g,
        "rut.jsonc",
        r#"{"name": "g", "deps": {"u": {"path": "../u"}}}"#,
    );
    write(
        &g,
        "src/index.rut",
        "import { leaf } from \"u\";\nexport function twice() -> int32 { return leaf() * 2; }\n",
    );
    let bytes = pack_zip(&app, &empty()).expect("pack");
    (root, bytes)
}

#[test]
fn bundle_group_names_its_declared_in_archive_dep() {
    // the packed manifest is byte-for-byte the directory's: `g`
    // declared `u`, the archive rides both, and compiling the bundle
    // (the compiled root's ledger walk re-ensures the source groups)
    // takes g's `use u::` through the same allowlist — declared, green
    let (_root, bytes) = bundle_world("bundle-ok");
    let loaded = rut_driver::Bundle::parse(&bytes).expect("load");
    let program = loaded
        .pkgs()
        .iter()
        .cloned()
        .fold(
            rut_driver::Bundle::builder()
                .root(loaded.root_spec().expect("a parsed archive names its root")),
            |b, p| b.pkg(p),
        )
        .build();
    let c = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("the declared bundle compiles");
    assert!(
        common::GraphOutput::from_compiled(c.clone())
            .diags
            .is_empty(),
        "{}",
        common::GraphOutput::from_compiled(c.clone())
            .diags
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn bundle_group_with_the_row_stripped_is_d5() {
    // the same archive, but the group's declaration row stripped
    // post-load (the pkg is pure data — the offer is the test's):
    // the source group's use of `u` is now mounted-but-undeclared →
    // D5, and the mount edge names the source-zip root
    let (_root, bytes) = bundle_world("bundle-d5");
    let loaded = rut_driver::Bundle::parse(&bytes).expect("load");
    // groups mount under their content identity — match by the bare
    // name half; the pkg is pure data, the strip is the test's own
    // offer (`with_manifest` restamps the row away)
    let pkgs: Vec<rut_driver::Pkg> = loaded
        .pkgs()
        .iter()
        .map(|p| {
            if p.name() == "g" {
                let mut m = p.manifest().clone();
                m.deps.remove("u");
                p.clone().with_manifest(m)
            } else {
                p.clone()
            }
        })
        .collect();
    let program = pkgs
        .into_iter()
        .fold(
            rut_driver::Bundle::builder()
                .root(loaded.root_spec().expect("a parsed archive names its root")),
            |b, p| b.pkg(p),
        )
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("the run composes; the miss is a compile diagnostic");
    assert!(common::GraphOutput::from_compiled(compiled.clone())
        .program
        .is_none());
    assert_eq!(
        common::GraphOutput::from_compiled(compiled.clone()).diags[0].message,
        "cannot resolve `u` — `u` is in this program (declared by `app`) but `g` does not declare it; add \"u\": { \"path\": \"..\" } to `g`'s `rut.jsonc` `deps`",
    );
}

#[test]
fn the_compile_door_refuses_through_the_same_resolver() {
    // the source pack stages, it does not compile — the run chain's
    // closure is `compile_pkgs`, whose use loops gate on the same
    // `resolve_use`: an undeclared transitive use is the D5 refusal at
    // the compile door
    let root = world("pack-d5", &[("a", "../a")], &[("b", "../b")], &[]);
    write(
        &root.join("app"),
        "src/index.rut",
        "import { x } from \"b\";\noffer function main() -> int32 { return x(); }\n",
    );
    // bundle keys: the pack lane needs them
    write(
        &root.join("app"),
        "rut.jsonc",
        r#"{"name": "app", "deps": {"a": {"path": "../a"}}}"#,
    );
    write(
        &root.join("a"),
        "rut.jsonc",
        r#"{"name": "a", "deps": {"b": {"path": "../b"}}}"#,
    );
    let bytes = pack_zip(&root.join("app"), &empty()).expect("the source pack succeeds");
    let program = rut_driver::Bundle::parse(&bytes).expect("load");
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("the run composes; the miss is a compile diagnostic");
    assert!(common::GraphOutput::from_compiled(compiled.clone())
        .program
        .is_none());
    let err = &common::GraphOutput::from_compiled(compiled.clone()).diags[0].message;
    assert!(
        err.contains("cannot resolve `b`")
            && err.contains("is in this program (declared by `a`)")
            && err.contains("`app` does not declare it"),
        "{err}"
    );
}

// ---------------------------------------------------------------------
// the hand-mounted world — the structural manifest is the one mechanism
// ---------------------------------------------------------------------

const B_SRC: &str = "export function x() -> int32 { return 3; }\n";
const C_USES_B: &str = "import { x } from \"b\";\noffer function main() -> int32 { return x(); }\n";

#[test]
fn hand_world_without_a_row_is_d5_host_clause() {
    // two hand offers, no manifest on the consumer: `b` is mounted
    // (offered by the host — no walk edge exists) and `c` never
    // declared it → D5's STRUCTURAL rendering
    let compiled = rut_driver::Session::builder()
        .bundle(
            rut_driver::Bundle::builder()
                .pkg(rut_driver::Pkg::builder("b", B_SRC).build())
                .pkg(rut_driver::Pkg::builder("c", C_USES_B).build())
                .root("c")
                .build(),
        )
        .build()
        .compile()
        .expect("the run composes; the miss is a compile diagnostic");
    assert!(common::GraphOutput::from_compiled(compiled.clone())
        .program
        .is_none());
    assert_eq!(
        common::GraphOutput::from_compiled(compiled.clone()).diags[0].message,
        "cannot resolve `b` — `b` is in this program (offered by the host) but `c` does not declare it; declare it in the pkg's manifest — `Manifest::lib(\"c\", &[\"b\"])` or a `\"deps\"` row through `parse_manifest(..)`",
    );
}

#[test]
fn manifest_lib_fills_the_tables_structurally() {
    // the builder door: `Pkg::builder(..).manifest(Manifest::lib(..))` stamps the
    // structural form — no json text anywhere — and the use is
    // declared
    let c = rut_driver::Pkg::builder("c", C_USES_B)
        .manifest(rut_driver::Manifest::lib("c", &["b"]))
        .build();
    assert!(
        c.manifest().deps.contains_key("b"),
        "the structural row rides"
    );
    let compiled = rut_driver::Session::builder()
        .bundle(
            rut_driver::Bundle::builder()
                .pkg(rut_driver::Pkg::builder("b", B_SRC).build())
                .pkg(c)
                .root("c")
                .build(),
        )
        .build()
        .compile()
        .expect("the declared hand world compiles");
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(compiled.clone()).diags
    );
}

#[test]
fn parse_manifest_stamps_the_same_law() {
    // the parsing door: `parse_manifest(embedded)` + `.manifest(..)` —
    // a real manifest text with a real descriptor — declares exactly
    // the same way
    let m = rut_driver::parse_manifest(r#"{"name": "c", "deps": {"b": {"path": "../b"}}}"#)
        .expect("the manifest parses");
    let compiled = rut_driver::Session::builder()
        .bundle(
            rut_driver::Bundle::builder()
                .pkg(rut_driver::Pkg::builder("b", B_SRC).build())
                .pkg(rut_driver::Pkg::builder("c", C_USES_B).manifest(m).build())
                .root("c")
                .build(),
        )
        .build()
        .compile()
        .expect("the parsed declaration declares");
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(compiled.clone()).diags
    );
}

#[test]
fn over_declaration_stays_legal() {
    // the law bounds uses by declarations, never declarations by
    // uses: a row naming a head the source never spells is inert —
    // declared-unused is legal (D4 guards the bad shape, deps ∩ dev-deps)
    let compiled = rut_driver::Session::builder()
        .bundle(
            rut_driver::Bundle::builder()
                .pkg(rut_driver::Pkg::builder("b", B_SRC).build())
                .pkg(
                    rut_driver::Pkg::builder("c", "offer function main() -> int32 { return 1; }\n")
                        .manifest(rut_driver::Manifest::lib("c", &["b"]))
                        .build(),
                )
                .root("c")
                .build(),
        )
        .build()
        .compile()
        .expect("declared-unused is legal");
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(compiled.clone()).diags
    );
}

// ---------------------------------------------------------------------
// core rides unconditionally
// ---------------------------------------------------------------------

#[test]
fn core_names_no_row() {
    // `use builtin::{ .. }` is legal with no declaration anywhere — the
    // graph rides the prelude into every unit, and the resolver passes
    // the head unconditionally
    let compiled = rut_driver::Session::builder()
        .bundle(
            rut_driver::BundleBuilder::module(
                "solo",
                "import { panic } from \"builtin\";\noffer function main() -> int32 { return 1; }\n",
            )
            .build(),
        )
        .build()
        .compile()
        .expect("core is free");
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(compiled.clone()).diags
    );
}
