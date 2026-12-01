//! File modules — the `mod.rut` mount (phase 2 of the file-modules
//! batch). Pinned here:
//!
//! - the mount: `mod layout;` → `layout/mod.rut` → `mod grid;` →
//!   `layout/grid/mod.rut`, two levels, each file its own module root,
//!   `pub mod` vs `mod` carried on the edge;
//! - the single-file spelling: `mod imp;` mounts `imp.rut` beside the
//!   declaring file (mixed trees mount both forms), both spellings
//!   present is the recorded ambiguity row, and a cycle through a
//!   file child is still the loud `cyclic mod` error;
//! - the mounting laws (the policy law): a lookup miss is a ledger
//!   row — the source lane carries it, the bin door refuses on it
//!   naming the child, the declaring file, and the expectation (a
//!   directory without its `mod.rut` says so; the symlinked alias
//!   included);
//! - the collection: every mounted file's declarations gathered with
//!   the mod path attached (the plumbing phase 3 gates on) — and a
//!   mounted module nothing declares is named at compile;
//! - the entry repeal: the root module is `src/mod.rut` in the
//!   package's `src/` shell — the body keys refuse in a directory, the
//!   surface-only dev state stands when no `mod.rut` exists, and the
//!   ambiguity (`entry.type`, no kind, no body) names both fixes;
//! - bundles: a mod package packs its tree as the `rut.mods` rows
//!   section and loads mounting the same tree; retired keys refuse at
//!   the manifest door — no lane crosses a wire era (the old-envelope
//!   splice forges the refusal synthetically; the committed envelope
//!   lane is gone) — and a flat package repacks byte-identically;
//! - a mod file's `use` statements join the run chain's closure check.

use std::path::{Path, PathBuf};

use rut_ast::Vis;
use rut_driver::mods::ModSource;
use rut_driver::{Mode, Pkg};

mod common;
use common::{dep_dir, empty, pack_bin, pkg_named};

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("mods-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

/// The two-level fixture: `pkg/src/mod.rut` declares `layout`;
/// `layout` declares `pub mod grid`. `bundle` stays in the signature
/// for the pack lanes' call sites — the bundle wire pair retired from
/// the directory grammar (the pack door stamps it), so both spellings
/// write the same plain manifest now.
fn world(tag: &str, _bundle: bool) -> rut_testkit::Scratch {
    let root = scratch(tag);
    let pkg = root.join("pkg");
    write(&pkg, "rut.jsonc", "{\"name\": \"pkg\"}");
    write(
        &pkg,
        "src/mod.rut",
        "// pkg root — the root module\nmod layout;\nentry fn main() -> i32 { return 7; }\n",
    );
    write(
        &pkg,
        "src/layout/mod.rut",
        "// layout — declares the grandchild\npub mod grid;\npub fn span() -> i32 { return 1; }\n",
    );
    write(
        &pkg,
        "src/layout/grid/mod.rut",
        "// grid\npub fn cell() -> i32 { return 2; }\n",
    );
    root
}

fn load(dir: &Path) -> rut_driver::Bundle {
    common::load(dir, &empty()).expect("load the walk")
}

fn run_main(program: rut_driver::Bundle) -> i64 {
    let root = program.root().to_string();
    let c = rut_driver::Session::builder()
        .bundle(program)
        .entrypoint(&root)
        .build()
        .compile()
        .expect("compile the walk");
    assert!(c.graph.diags.is_empty(), "{:?}", c.graph.diags);
    let flat = rut_core::link::flatten(c.graph.program.expect("linked program"));
    rut_vm::verify::verify(&flat).expect("verify");
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(rut_vm::interp::Limits {
            fuel: Some(2_000_000),
            heap_limit_bytes: Some(16 * 1024 * 1024),
            interrupt_every: 1024,
        })
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("run main").into()
}

// ---------------------------------------------------------------------
// the mount
// ---------------------------------------------------------------------

#[test]
fn mod_tree_mounts_two_levels_and_runs() {
    let root = world("two-levels", false);
    let loaded = load(&root.join("pkg"));
    assert_eq!(loaded.root(), "pkg");
    let pkg = loaded
        .pkgs()
        .iter()
        .find(|p| p.name() == "pkg")
        .expect("pkg mounted");
    // the root file IS the body — never spliced, never a child row
    assert_eq!(pkg.mode(), Mode::Impl, "the body is an implementation body");
    assert!(pkg.src().starts_with("// pkg root"), "{:?}", pkg.src());
    // the children: declarations are the graph — both levels mounted
    let keys: Vec<&str> = pkg.children().keys().map(String::as_str).collect();
    assert_eq!(keys, vec!["layout", "layout/grid"]);
    // `pub mod` vs `mod` carried faithfully on the edge
    assert_eq!(pkg.children()["layout"].vis, Vis::Self_);
    assert_eq!(pkg.children()["layout/grid"].vis, Vis::Pub);
    assert!(pkg.children()["layout/grid"].text.contains("pub fn cell()"));
    // the root compiles (the decl is inert — resolution is phase 3)
    // and runs
    assert_eq!(run_main(loaded), 7);
}

#[test]
fn a_file_module_mounts_and_runs() {
    // the single-file spelling: `mod imp;` mounts `imp.rut` beside the
    // declaring file — the logical mod path is unchanged (`imp`), so
    // the qualified walk and the own-package use lanes ride it as-is
    let root = scratch("file-form");
    let pkg = root.join("pkg");
    write(&pkg, "rut.jsonc", r#"{"name": "pkg"}"#);
    write(
        &pkg,
        "src/mod.rut",
        "use imp::{ span };\nmod imp;\nentry fn main() -> i32 { return span() + imp::plus(2); }\n",
    );
    write(
        &pkg,
        "src/imp.rut",
        "pub fn span() -> i32 { return 5; }\npub fn plus(v: i32) -> i32 { return v + 40; }\n",
    );
    let loaded = load(&pkg);
    let pkg = loaded
        .pkgs()
        .iter()
        .find(|p| p.name() == "pkg")
        .expect("pkg mounted");
    let keys: Vec<&str> = pkg.children().keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        vec!["imp"],
        "the file child mounts at its logical mod path"
    );
    assert!(pkg.children()["imp"].text.contains("pub fn span"));
    assert_eq!(run_main(loaded), 47);
}

#[test]
fn a_mixed_tree_mounts_both_forms_at_every_level() {
    // dir form and file form interleave: `layout/` is a directory
    // child, `helper.rut` a file child beside it, and the directory
    // child declares a file child of its own
    let root = scratch("mixed-tree");
    let pkg = root.join("pkg");
    write(&pkg, "rut.jsonc", r#"{"name": "pkg"}"#);
    write(
        &pkg,
        "src/mod.rut",
        "mod layout;\nmod helper;\nentry fn main() -> i32 { return layout::span() + helper::two() + layout::grid::cell(); }\n",
    );
    write(
        &pkg,
        "src/layout/mod.rut",
        "mod grid;\npub fn span() -> i32 { return 1; }\n",
    );
    write(
        &pkg,
        "src/layout/grid.rut",
        "pub fn cell() -> i32 { return 2; }\n",
    );
    write(
        &pkg,
        "src/helper.rut",
        "pub fn two() -> i32 { return 20; }\n",
    );
    let loaded = load(&pkg);
    let pkg = loaded
        .pkgs()
        .iter()
        .find(|p| p.name() == "pkg")
        .expect("pkg mounted");
    let keys: Vec<&str> = pkg.children().keys().map(String::as_str).collect();
    assert_eq!(keys, vec!["helper", "layout", "layout/grid"]);
    assert_eq!(run_main(loaded), 23);
}

#[test]
fn both_forms_are_the_loud_ambiguity() {
    // `layout/grid/mod.rut` AND `layout/grid.rut` — which mounts is
    // undecidable; the mount RECORDS the miss, and the bin door
    // refuses naming both spellings (the source lane's own tree gate
    // refuses the unread files, so the row's rendering lives at the
    // bin door)
    let root = world("ambiguous", false);
    let pkg = root.join("pkg");
    write(
        &pkg,
        "src/layout/grid.rut",
        "pub fn cell() -> i32 { return 2; }\n",
    );
    let err = pack_bin(&pkg, &empty()).unwrap_err().to_string();
    assert!(
        err.contains("`mod grid;` in layout/mod.rut — both `grid/mod.rut` and `grid.rut` exist"),
        "{err}"
    );
    assert!(err.contains("keep one"), "{err}");
}

#[test]
fn a_cycle_through_a_file_child_is_the_loud_cyclic_mod_error() {
    // a.rut declares `mod b;`; `b.rut` aliases `a.rut` itself — the
    // canonical identity repeats inside the mount chain (the file
    // child's real name rides the message)
    let root = scratch("file-cycle");
    let pkg = root.join("pkg");
    write(&pkg, "rut.jsonc", r#"{"name": "pkg"}"#);
    write(
        &pkg,
        "src/mod.rut",
        "mod a;\nentry fn main() -> i32 { return 7; }\n",
    );
    write(
        &pkg,
        "src/a.rut",
        "mod b;\npub fn one() -> i32 { return 1; }\n",
    );
    std::os::unix::fs::symlink(
        pkg.join("src/a.rut").canonicalize().unwrap(),
        pkg.join("src/b.rut"),
    )
    .unwrap();
    let err = common::load(&pkg, &empty()).unwrap_err().to_string();
    assert!(err.contains("cyclic mod:"), "{err}");
    assert!(err.contains("`b` (b.rut)"), "{err}");
}

#[test]
fn a_missing_child_is_a_ledger_row_and_the_bin_door_refuses() {
    // `layout/grid/` gone entirely: the mount records the mid-edit row
    // (the source lane carries it; the tree mounts childless — the
    // use-site miss is the compile's loud half), and the bin door
    // refuses naming the child, the declaring file, and the expectation
    let root = world("missing", false);
    let pkg = root.join("pkg");
    std::fs::remove_dir_all(pkg.join("src/layout/grid")).unwrap();
    let (program, missing) =
        common::load_packed(&pkg, &empty()).expect("the source lane carries the row");
    assert_eq!(missing.len(), 1, "one recorded miss: {missing:?}");
    let rut_driver::MissWhy::MidEdit {
        name,
        declaring,
        expected,
    } = missing[0].why()
    else {
        panic!("the mid-edit arm: {:?}", missing[0].why());
    };
    assert_eq!(name, "grid");
    assert_eq!(declaring, "layout/mod.rut");
    assert_eq!(expected, "no `grid/mod.rut` beside it");
    let root_pkg = program
        .pkgs()
        .iter()
        .find(|p| p.name() == "pkg")
        .expect("pkg mounted");
    assert_eq!(
        root_pkg.children().keys().collect::<Vec<_>>(),
        vec!["layout"],
        "the missed child mounts childless"
    );
    let err = pack_bin(&pkg, &empty()).unwrap_err().to_string();
    assert!(
        err.contains("`mod grid;` in layout/mod.rut — no `grid/mod.rut` beside it"),
        "{err}"
    );
}

#[test]
fn a_directory_without_mod_rut_records_and_the_bin_door_refuses() {
    let root = world("nomodrut", false);
    let pkg = root.join("pkg");
    std::fs::remove_file(pkg.join("src/layout/grid/mod.rut")).unwrap();
    write(&pkg, "src/layout/grid/helpers.rut", "// no mod.rut here\n");
    // THE BIN DOOR'S POLICY: the recorded row refuses the compiled wire
    // (the ledger door fires before the tree gate)
    let err = pack_bin(&pkg, &empty()).unwrap_err().to_string();
    assert!(
        err.contains("`mod grid;` in layout/mod.rut — `grid/` has no `mod.rut`"),
        "{err}"
    );
    // the source lane's tree gate refuses the unread file its own way —
    // never a silent ride-along
    let err = common::load_packed(&pkg, &empty())
        .map(|_| ())
        .unwrap_err()
        .to_string();
    assert!(err.contains("nothing declares this module"), "{err}");
}

#[test]
fn a_symlinked_child_dir_is_not_descended() {
    let root = world("cycle", false);
    let pkg = root.join("pkg");
    // the root declares `mod a;`; a/mod.rut declares `mod b;`; `b`
    // aliases `a` itself. The UNFOLLOWED listing: a symlink is a file
    // entry, not a dir — the walk never descends links, so the cycle
    // is a MISSING child at the mount door (the lexical key's identity
    // is sound because links never enter the tree)
    write(
        &pkg,
        "src/mod.rut",
        "mod a;\nentry fn main() -> i32 { return 7; }\n",
    );
    write(
        &pkg,
        "src/a/mod.rut",
        "mod b;\npub fn one() -> i32 { return 1; }\n",
    );
    std::os::unix::fs::symlink(
        pkg.join("src/a").canonicalize().unwrap(),
        pkg.join("src/a/b"),
    )
    .unwrap();
    let err = pack_bin(&pkg, &empty()).unwrap_err().to_string();
    assert!(err.contains("mod b;"), "{err}");
    assert!(
        err.contains("no `b/mod.rut` beside it"),
        "the linked alias is not a dir: {err}"
    );
}

// ---------------------------------------------------------------------
// the collection (the compile lane's plumbing)
// ---------------------------------------------------------------------

#[test]
fn collection_gathers_every_file_with_its_mod_path() {
    // the collection (the compile lane's plumbing) through the door:
    // the decl rows the walk mounted — root, `layout`, `layout/grid`,
    // each with its mod path attached — are what a qualified
    // own-package use binds (every leaf found at the mod path it was
    // collected under)
    let root = world("collect", false);
    let loaded = load(&root.join("pkg"));
    let pkg = loaded
        .pkgs()
        .iter()
        .find(|p| p.name() == "pkg")
        .expect("pkg mounted");
    assert_eq!(pkg.mode(), Mode::Impl, "the body is an implementation body");
    let pkg = Pkg::builder(
        "pkg",
        "mod layout;\nentry fn main() -> i32 { return layout::grid::cell(); }\n",
        Mode::Impl,
    )
    .children(pkg.children().clone())
    .manifest(pkg.manifest().clone())
    .build();
    let c = rut_driver::Session::builder()
        .bundle(rut_driver::Bundle::builder().pkg(pkg).build())
        .entrypoint("pkg")
        .build()
        .compile()
        .expect("the collected rows bind the qualified use");
    assert!(c.graph.diags.is_empty(), "{:?}", c.graph.diags);
    assert!(c.graph.program.is_some());
}

#[test]
fn a_broken_child_file_is_diagnosed_at_its_own_file() {
    // the broken child's loud half is the compile's: the mount stays
    // silent (decl-walking a broken file would guess), and the compile
    // names the broken file — the display law, the file the error
    // points at is the one that exists
    let root = world("broken-child", false);
    let pkg = root.join("pkg");
    // the LEAF breaks (a broken parent could not stage its own
    // children — the pack's declaration walk needs the parent's
    // edges); the compile still names the broken file
    write(&pkg, "src/layout/grid/mod.rut", "pub fn broken( {{\n");
    let program = load(&root.join("pkg"));
    let root = program.root().to_string();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .entrypoint(&root)
        .build()
        .compile()
        .expect("the compile carries the diags");
    assert!(
        compiled
            .graph
            .diags
            .iter()
            .any(|d| d.file.as_deref() == Some("pkg/layout/grid")),
        "the broken child's syntax is the compile's loud half, at the child: {:?}",
        compiled.graph.diags
    );
}

#[test]
fn a_mounted_module_nothing_declares_is_named_at_compile() {
    let root = world("undeclared", false);
    let loaded = load(&root.join("pkg"));
    let pkg = loaded
        .pkgs()
        .iter()
        .find(|p| p.name() == "pkg")
        .expect("pkg mounted");
    // a hand-offered disagreement: the loader never mounts one of
    // these, so the compile lane names it instead of guessing around —
    // the pkg's declaration restamps with the ghost row (the compose
    // door carries the children map)
    let mut children = pkg.children().clone();
    children.insert(
        "ghost".to_string(),
        ModSource {
            path: "ghost".to_string(),
            vis: Vis::Self_,
            text: "pub fn boo() -> i32 { return 0; }\n".to_string(),
            file: "ghost/mod.rut".to_string(),
        },
    );
    let pkg = Pkg::builder("pkg", pkg.src(), Mode::Impl)
        .children(children)
        .manifest(pkg.manifest().clone())
        .build();
    let c = rut_driver::Session::builder()
        .bundle(rut_driver::Bundle::builder().pkg(pkg).build())
        .entrypoint("pkg")
        .build()
        .compile()
        .expect("compile carries the diags");
    assert!(
        c.graph.diags.iter().any(|d| d
            .msg
            .contains("`ghost/mod.rut` is mounted but no `mod ghost;` declares it")),
        "{:?}",
        c.graph.diags
    );
}

#[test]
fn a_mod_files_uses_join_the_closure_check() {
    let root = world("child-uses", false);
    let pkg = root.join("pkg");
    write(
        &pkg,
        "src/layout/mod.rut",
        "pub mod grid;\nuse nosuch::{Thing};\npub fn span() -> i32 { return 1; }\n",
    );
    let program = load(&pkg);
    let root = program.root().to_string();
    let err = rut_driver::Session::builder()
        .bundle(program)
        .entrypoint(&root)
        .build()
        .compile()
        .unwrap_err()
        .to_string();
    assert!(err.contains("nosuch"), "{err}");
    assert!(err.contains("layout"), "{err}");
}

// ---------------------------------------------------------------------
// the entry repeal (the root module is `src/mod.rut`; the keys refuse)
// ----------------------------------------------------------------------

#[test]
fn entry_lib_manifests_refuse_loudly_naming_the_fix() {
    // THE REPEAL: a directory manifest spelling the body keys refuses
    // at parse — each message names the fix
    let root = scratch("entry-lib");
    let pkg = root.join("pkg");
    write(
        &pkg,
        "rut.jsonc",
        r#"{"name": "pkg", "entry": {"lib": "./lib.rut"}}"#,
    );
    write(
        &pkg,
        "src/lib.rut",
        "entry fn main() -> i32 { return 7; }\n",
    );
    let err = common::load(&pkg, &empty()).unwrap_err().to_string();
    assert!(err.contains("entry.lib: repealed"), "{err}");
    assert!(
        err.contains("the root module is `mod.rut` beside the manifest"),
        "{err}"
    );
    assert!(err.contains("rename the file, drop the key"), "{err}");

    // `entry.libs` — structure lives in `mod` directories
    let pkg2 = root.join("pkg2");
    write(
        &pkg2,
        "rut.jsonc",
        r#"{"name": "pkg", "entry": {"libs": ["./tail.rut"]}}"#,
    );
    write(&pkg2, "src/tail.rut", "// the splice tail\n");
    let err = common::load(&pkg2, &empty()).unwrap_err().to_string();
    assert!(err.contains("entry.libs: repealed"), "{err}");
    assert!(
        err.contains("structure lives in `mod` directories"),
        "{err}"
    );
}

#[test]
fn mod_rut_beside_an_entry_type_surface_is_the_root() {
    // no `entry.lib`, an `entry.type` surface, AND a `mod.rut` — the
    // root module is the `mod.rut` (the surface rides `entry.type`)
    let root = scratch("type-and-mod");
    let pkg = root.join("pkg");
    write(
        &pkg,
        "rut.jsonc",
        r#"{"name": "pkg", "type": "lib", "entry": {"type": "./pkg.d.rut"}}"#,
    );
    write(
        &pkg,
        "src/pkg.d.rut",
        "/// documented surface, no body yet.\n",
    );
    write(
        &pkg,
        "src/mod.rut",
        "entry fn main() -> i32 { return 7; }\n",
    );
    let loaded = load(&pkg);
    let pkg = loaded
        .pkgs()
        .iter()
        .find(|p| p.name() == "pkg")
        .expect("pkg mounted");
    assert_eq!(
        pkg.mode(),
        Mode::Impl,
        "the mod.rut is a body, not the dev state"
    );
    assert_eq!(pkg.src(), "entry fn main() -> i32 { return 7; }\n");
    assert_eq!(run_main(loaded), 7);
}

#[test]
fn entry_type_only_without_mod_rut_is_still_the_dev_state() {
    let root = scratch("dev-state");
    let pkg = root.join("pkg");
    write(
        &pkg,
        "rut.jsonc",
        r#"{"name": "pkg", "type": "lib", "entry": {"type": "./pkg.d.rut"}}"#,
    );
    write(
        &pkg,
        "src/pkg.d.rut",
        "/// documented surface, no body yet.\n",
    );
    let loaded = load(&pkg);
    let pkg = loaded
        .pkgs()
        .iter()
        .find(|p| p.name() == "pkg")
        .expect("pkg mounted");
    assert!(
        pkg.mode() == Mode::Decl,
        "no `mod.rut` — today's surface-only dev state stands"
    );
    assert!(pkg.children().is_empty());
}

#[test]
fn no_entry_at_all_names_the_mod_rut_recipe() {
    let root = scratch("no-entry");
    let pkg = root.join("pkg");
    write(&pkg, "rut.jsonc", r#"{"name": "pkg"}"#);
    let err = common::load(&pkg, &empty()).unwrap_err().to_string();
    assert!(err.contains("has no entry"), "{err}");
    assert!(err.contains("`src/mod.rut`"), "{err}");
}

// ---------------------------------------------------------------------
// bundles: the rows section, the round trip, the old envelope
// ----------------------------------------------------------------------

#[test]
fn a_mod_package_packs_rows_and_loads_the_same_tree() {
    let root = world("pack", true);
    let bytes = pack_bin(&root.join("pkg"), &empty()).expect("pack");
    // deterministic: same dir ⇒ byte-identical bundle
    assert_eq!(bytes, pack_bin(&root.join("pkg"), &empty()).unwrap());
    // the additive section: the rows entry rides the compiled root
    let names: Vec<String> = rut_driver::bundle::parse_bundle(&bytes)
        .unwrap()
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert!(names.contains(&"rut.mods".to_string()), "{names:?}");
    // loading the bundle mounts the tree exactly as the directory did
    // (the group mounts under its content identity)
    let loaded = rut_driver::Bundle::parse(&bytes).expect("load");
    let bundled = pkg_named(&loaded, "pkg");
    let dir = load(&root.join("pkg"));
    let on_disk = dir
        .pkgs()
        .iter()
        .find(|p| p.name() == "pkg")
        .expect("pkg mounted");
    assert_eq!(
        bundled.children(),
        on_disk.children(),
        "the bundle mounts the same tree"
    );
    assert_eq!(run_main(loaded), 7);
}

#[test]
fn flat_packages_pack_without_a_rows_entry() {
    // a package with no mod children: no `rut.mods` — the flat
    // envelope's pack shape (every std tree's pack gates the same)
    let root = scratch("flat-pack");
    let pkg = root.join("pkg");
    write(&pkg, "rut.jsonc", r#"{"name": "pkg"}"#);
    write(
        &pkg,
        "src/mod.rut",
        "entry fn main() -> i32 { return 7; }\n",
    );
    let bytes = pack_bin(&pkg, &empty()).expect("pack");
    let names: Vec<String> = rut_driver::bundle::parse_bundle(&bytes)
        .unwrap()
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert!(!names.iter().any(|n| n.ends_with("rut.mods")), "{names:?}");
}

#[test]
fn an_unknown_dep_table_refuses_at_the_manifest_door() {
    // the strict-keys law: the one grammar grants NO retired lane —
    // `[peer-deps]` (the old bundle grammar's side table) refuses as
    // the unknown key it is, exactly like any key the grammar never
    // spelled. Old artifacts riding the keys must be re-packed.
    let err = rut_driver::bundle::parse_manifest(
        r#"{"name": "j", "peer-deps": {"pouch": {"path": "../pouch"}}}"#,
    )
    .unwrap_err();
    assert_eq!(err.to_string(), "manifest: unknown key 'peer-deps'");
}

#[test]
fn a_mod_dep_group_packs_its_rows_and_mounts_as_a_dep() {
    // the consumer shape: a mod-rooted pkg as a [deps] group — its
    // rows ride under `pkg/rut.mods` and mount at the consumer's load
    let root = world("group", true);
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        r#"{"name": "app", "deps": {"pkg": {"path": "../pkg"}}}"#,
    );
    write(
        &app,
        "src/mod.rut",
        "use pkg::{who};\nentry fn main() -> str { return who(); }\n",
    );
    // pkg needs a pub fn the app imports — add it to the root module
    write(
        &root.join("pkg"),
        "src/mod.rut",
        "mod layout;\npub fn who() -> str { return \"pkg\"; }\nentry fn main() -> i32 { return 7; }\n",
    );
    let bytes = pack_bin(&app, &empty()).expect("pack");
    let names: Vec<String> = rut_driver::bundle::parse_bundle(&bytes)
        .unwrap()
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert!(
        names.contains(&format!("{}/rut.mods", dep_dir(&names, "pkg"))),
        "{names:?}"
    );
    let loaded = rut_driver::Bundle::parse(&bytes).expect("load");
    let pkg = pkg_named(&loaded, "pkg");
    let keys: Vec<&str> = pkg.children().keys().map(String::as_str).collect();
    assert_eq!(keys, vec!["layout", "layout/grid"]);
}

#[test]
fn an_old_envelopes_legacy_splice_refuses() {
    // THE REPEAL, wire flavor: an OLD-envelope manifest (the repealed
    // keys, the source at the legacy names) refuses at parse — no
    // lane splices the old shape back, whatever wire number it
    // stamps. Forged honestly: a real pack of the toolchain's pouch,
    // re-spelled into the flat envelope (the manifest swaps to the
    // legacy keys, the root source takes the legacy name, the rows
    // section is dropped).
    let bytes = pack_bin(
        &PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../rut/pouch")),
        &empty(),
    )
    .expect("pack the tree pouch");
    let legacy = r#"{"format": "rutbundle", "format_version": 13, "name": "pouch", "entry": {"lib": "./pouch.rut", "libs": ["./extra.rut"]}}"#;
    let entries: Vec<(String, Vec<u8>)> = rut_driver::bundle::parse_bundle(&bytes)
        .unwrap()
        .into_iter()
        .filter(|(n, _)| n != "rut.mods" && n != "mod.rut")
        .flat_map(|(n, b)| {
            if n == "rut.jsonc" {
                vec![("rut.jsonc".to_string(), legacy.as_bytes().to_vec())]
            } else {
                vec![(n, b)]
            }
        })
        .collect();
    let legacy_bytes = rut_driver::bundle::write_bundle(&entries).unwrap();
    let err = rut_driver::Bundle::parse(&legacy_bytes)
        .err()
        .unwrap()
        .to_string();
    assert!(
        err.contains("entry.lib: repealed"),
        "the old envelope refuses at the manifest door: {err}"
    );
}

// =====================================================================
// phase 3 — lir/resolution: visibility tiers, qualified positions,
// use-through-mods
//
// Spelling note: positions qualify with `.` (`a.Pair`, `layout::mk(3)`,
// `a.c.sup()`); `use` statements qualify with `::`. Positions never
// take a package head — uses are the only cross-package door.
// =====================================================================

/// A mod pkg composed by hand (the program value's open record — no
/// filesystem).
fn modpkg(spec: &str, root: &str, mods: Vec<(&str, Vis, &str)>) -> rut_driver::Pkg {
    Pkg::builder(spec, root, Mode::Impl)
        .children(
            mods.into_iter()
                .map(|(p, v, t)| {
                    (
                        p.to_string(),
                        ModSource {
                            path: p.to_string(),
                            vis: v,
                            text: t.to_string(),
                            file: format!("{p}/mod.rut"),
                        },
                    )
                })
                .collect(),
        )
        .build()
}

/// Compile the offered pkgs (entrypoint `spec`), handing back the
/// diagnostic messages.
fn compile_with_diags(pkgs: &[rut_driver::Pkg], entry: &str) -> Vec<String> {
    compile_with_diags_spanned(pkgs, entry)
        .into_iter()
        .map(|d| d.msg)
        .collect()
}

/// [`compile_with_diags`] with the spans kept — the "at the call" half
/// of a diagnostic's law is unreadable through the messages alone.
fn compile_with_diags_spanned(pkgs: &[rut_driver::Pkg], entry: &str) -> Vec<rut_lexer::diag::Diag> {
    let mut program = rut_driver::Bundle::builder();
    // the hand world declares loosely: every pkg names every other
    // (the law bounds uses by declarations, never declarations by
    // uses — these tests pin visibility/positions, not nameability)
    for p in pkgs {
        let heads: Vec<&str> = pkgs
            .iter()
            .map(|q| q.name())
            .filter(|s| *s != p.name())
            .collect();
        program = program.pkg(
            p.clone()
                .with_manifest(rut_driver::Manifest::lib(p.name(), &heads)),
        );
    }
    let c = rut_driver::Session::builder()
        .bundle(program.build())
        .entrypoint(entry)
        .build()
        .compile()
        .expect("compile carries the diags");
    c.graph.diags
}

/// Assert a diagnostic's span sits inside `needle`'s occurrence in `src`
/// — the call site, not a 0,0 or a neighbour's span.
fn assert_diag_at(src: &str, d: &rut_lexer::diag::Diag, needle: &str) {
    let at = src.find(needle).expect("the call is in the source");
    assert!(
        d.span.lo as usize >= at
            && d.span.hi as usize <= at + needle.len()
            && d.span.hi > d.span.lo,
        "diag span {:?} is not inside `{needle}` at byte {at}: {}",
        d.span,
        d.msg
    );
}

fn run_main_pkgs(pkgs: &[rut_driver::Pkg], entry: &str) -> i64 {
    let mut program = rut_driver::Bundle::builder();
    // the same loose table as [`compile_with_diags`]
    for p in pkgs {
        let heads: Vec<&str> = pkgs
            .iter()
            .map(|q| q.name())
            .filter(|s| *s != p.name())
            .collect();
        program = program.pkg(
            p.clone()
                .with_manifest(rut_driver::Manifest::lib(p.name(), &heads)),
        );
    }
    let c = rut_driver::Session::builder()
        .bundle(program.build())
        .entrypoint(entry)
        .build()
        .compile()
        .expect("compile the walk");
    assert!(c.graph.diags.is_empty(), "{:?}", c.graph.diags);
    let flat = rut_core::link::flatten(c.graph.program.expect("linked program"));
    rut_vm::verify::verify(&flat).expect("verify");
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(rut_vm::interp::Limits {
            fuel: Some(2_000_000),
            heap_limit_bytes: Some(16 * 1024 * 1024),
            interrupt_every: 1024,
        })
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("run main").into()
}

#[test]
fn qualified_positions_resolve_type_and_value() {
    // the consumer's root: a's fn by qualified call, a's type by
    // qualified annotation — the field ride proves the type crossed
    let pkgs = vec![
        modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 {\n    let r: a::Pair = a::pair(3);\n    return r.x + r.y;\n}\n",
            vec![(
                "a",
                Vis::Self_,
                "pub struct Pair { x: i32, y: i32 }\npub fn pair(v: i32) -> Pair { return Pair { x: v, y: v + 1 }; }\n",
            )],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 7);
}

#[test]
fn qualified_calls_walk_ancestors_and_siblings() {
    // from a/c/c2: the root's fn via the pkg head (the ancestor walk's
    // root spelling), a's fn via the walked chain — and the root calls
    // the deep `a.c.c2.seven()` by qualified path
    let pkgs = vec![
        modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "mod a;\npub fn root_side() -> i32 { return 30; }\nentry fn main() -> i32 { return a::c::c2::seven(); }\n",
            vec![
                ("a", Vis::Self_, "pub mod c;\npub fn five() -> i32 { return 5; }\n"),
                ("a/c", Vis::Pub, "pub mod c2;\n"),
                (
                    "a/c/c2",
                    Vis::Pub,
                    "pub fn seven() -> i32 {\n    return pkg::root_side() + pkg::a::five() + 7;\n}\n",
                ),
            ],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 30 + 5 + 7);
}

#[test]
fn leaf_not_found_names_the_module() {
    let pkgs = vec![
        modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { return a::ghost(); }\n",
            vec![("a", Vis::Self_, "pub fn five() -> i32 { return 5; }\n")],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`ghost` is not declared in module `a` (a/mod.rut)")),
        "{diags:?}"
    );
}

#[test]
fn visibility_matrix_private_pub_super_pub_pkg_pub() {
    // private-in-mod: a's private fn is invisible from the root
    // (qualified or not) but visible inside a's own subtree
    let pkgs = vec![
        modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { return a::inner(); }\n",
            vec![(
                "a",
                Vis::Self_,
                "fn inner() -> i32 { return 1; }\npub fn uses_inner() -> i32 { return inner(); }\n",
            )],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags.iter().any(|d| d.contains("private to module `a`")),
        "{diags:?}"
    );
    // the same decl inside its module: fine
    let pkgs = vec![
        modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { return a::uses_inner(); }\n",
            vec![(
                "a",
                Vis::Self_,
                "fn inner() -> i32 { return 1; }\npub fn uses_inner() -> i32 { return inner(); }\n",
            )],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 1);

    // pub(super) one level: a/c's pub(super) fn is visible in a's
    // subtree (a, a/c) and NOWHERE else (not the root, not the sibling)
    // visible from a (the parent's subtree): a calls c.sup()
    let world = vec![
        modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { return a::go(); }\n",
            vec![
                (
                    "a",
                    Vis::Self_,
                    "pub mod c;\npub fn go() -> i32 { return c::sup(); }\n",
                ),
                (
                    "a/c",
                    Vis::Pub,
                    "pub(super) fn sup() -> i32 { return 11; }\n",
                ),
            ],
        ),
    ];
    assert_eq!(run_main_pkgs(&world, "pkg"), 11);
    // invisible from the root directly
    let world = vec![
        modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { return a::c::sup(); }\n",
            vec![
                ("a", Vis::Self_, "pub mod c;\n"),
                (
                    "a/c",
                    Vis::Pub,
                    "pub(super) fn sup() -> i32 { return 11; }\n",
                ),
            ],
        ),
    ];
    let diags = compile_with_diags(&world, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`pub(super)` — visible only in `a`'s subtree")),
        "{diags:?}"
    );
    // visible from the SIBLING subtree: pub(super) on a/c's decl is
    // the parent module's (a's) whole subtree — a/d reaches it through
    // the qualified path, exactly like Rust's pub(super)
    let d_world = vec![
        modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { return a::go(); }\n",
            vec![
                (
                    "a",
                    Vis::Self_,
                    "pub mod c;\npub mod d;\npub fn go() -> i32 { return d::reach(); }\n",
                ),
                (
                    "a/c",
                    Vis::Pub,
                    "pub(super) fn sup() -> i32 { return 11; }\n",
                ),
                (
                    "a/d",
                    Vis::Pub,
                    "pub fn reach() -> i32 { return a::c::sup(); }\n",
                ),
            ],
        ),
    ];
    assert_eq!(run_main_pkgs(&d_world, "pkg"), 11);
}

#[test]
fn pub_pkg_stays_inside_its_package() {
    // dep's alpha declares pub(pkg) fn inside(): visible THROUGHOUT
    // dep (the root file, via the pkg head), never across the use door
    let dep = modpkg(
        "dep",
        "pub mod alpha;\nentry fn main() -> i32 { return dep::alpha::inside(); }\n",
        vec![(
            "alpha",
            Vis::Pub,
            "pub(pkg) fn inside() -> i32 { return 44; }\n",
        )],
    );
    assert_eq!(run_main_pkgs(std::slice::from_ref(&dep), "dep"), 44);
    // across the use door: refused — pub(pkg) does not cross packages
    let consumer = modpkg(
        "pkg",
        "use dep::alpha::{inside};\nentry fn main() -> i32 { return inside(); }\n",
        vec![],
    );
    let diags = compile_with_diags(&[dep, consumer], "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("is not `pub` — only `pub` names cross packages")),
        "{diags:?}"
    );
}

// =====================================================================
// the member-visibility law — METHODS (classes/enums take the `pub`
// dial: `pub fn` exports cross-module, a plain `fn` is module-private —
// the declaring module and its descendants). Fields and class literals
// gate in the section below.
// =====================================================================

/// The Counter-on-`a` fixture: a `pub class` whose inherent impl carries
/// a `bump` member spelled `vis` (`None` = plain `fn`), a `pub` maker,
/// and a same-module `inside` that exercises the member in its own
/// module.
fn counter_mod(vis: Option<&str>) -> String {
    let dial = vis.unwrap_or("");
    format!(
        "pub class Counter {{ n: i32 }}\n\
         impl Counter {{\n\
         \x20   {dial}fn bump(self) -> i32 {{ return self.n + 1; }}\n\
         }}\n\
         pub fn mk(n: i32) -> Counter {{ return Counter {{ n: n }}; }}\n\
         pub fn inside() -> i32 {{ let c = Counter {{ n: 41 }}; return c.bump(); }}\n"
    )
}

#[test]
fn member_visibility_methods_matrix() {
    let dep = modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]);
    let root_calls = "mod a;\nentry fn main() -> i32 { let c = a::mk(41); return c.bump(); }\n";

    // plain method from the ROOT: the new diagnostic — the owner
    // prefixed, the free-fn wording family after the dash
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            root_calls,
            vec![("a", Vis::Self_, counter_mod(None).as_str())],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags.iter().any(
            |d| d.contains("`Counter.bump` — `bump` is private to module `a`")
                && d.contains("declare it `pub` (or `pub(pkg)`) to widen")
        ),
        "{diags:?}"
    );

    // plain method from a SIBLING subtree (class in `a/c`, call in
    // `a/d`): refused — `a/d` is no descendant of `a/c`
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { return a::d::go(); }\n",
            vec![
                ("a", Vis::Self_, "pub mod c;\npub mod d;\n"),
                ("a/c", Vis::Pub, counter_mod(None).as_str()),
                (
                    "a/d",
                    Vis::Pub,
                    "pub fn go() -> i32 { let c = a::c::mk(41); return c.bump(); }\n",
                ),
            ],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`Counter.bump` — `bump` is private to module `a/c`")),
        "{diags:?}"
    );

    // plain method SAME-MODULE: the ordinary law, it runs
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { return a::inside(); }\n",
            vec![("a", Vis::Self_, counter_mod(None).as_str())],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 42);

    // plain method from a DESCENDANT (call site in `a/sub`, class in
    // `a`): the declaring module's subtree sees it
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { return a::sub::reach(); }\n",
            vec![
                (
                    "a",
                    Vis::Self_,
                    format!("pub mod sub;\n{}", counter_mod(None)).as_str(),
                ),
                (
                    "a/sub",
                    Vis::Pub,
                    "pub fn reach() -> i32 { let c = a::mk(41); return c.bump(); }\n",
                ),
            ],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 42);

    // `pub`: crosses to the root
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            root_calls,
            vec![("a", Vis::Self_, counter_mod(Some("pub ")).as_str())],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 42);

    // `pub(pkg)`: crosses within the package
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            root_calls,
            vec![("a", Vis::Self_, counter_mod(Some("pub(pkg) ")).as_str())],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 42);

    // `pub(super)` (class in `a/c`): the parent module's subtree —
    // `a` reaches it, `a/d` (the sibling subtree) reaches it, the root
    // does not
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { return a::go(); }\n",
            vec![
                (
                    "a",
                    Vis::Self_,
                    "pub mod c;\npub fn go() -> i32 { let c = a::c::mk(41); return c.bump(); }\n",
                ),
                ("a/c", Vis::Pub, counter_mod(Some("pub(super) ")).as_str()),
            ],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 42);

    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { return a::d::go(); }\n",
            vec![
                ("a", Vis::Self_, "pub mod c;\npub mod d;\n"),
                ("a/c", Vis::Pub, counter_mod(Some("pub(super) ")).as_str()),
                (
                    "a/d",
                    Vis::Pub,
                    "pub fn go() -> i32 { let c = a::c::mk(41); return c.bump(); }\n",
                ),
            ],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 42);

    let pkgs = vec![
        dep,
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { let c = a::c::mk(41); return c.bump(); }\n",
            vec![
                ("a", Vis::Self_, "pub mod c;\n"),
                ("a/c", Vis::Pub, counter_mod(Some("pub(super) ")).as_str()),
            ],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags.iter().any(|d| d
            .contains("`Counter.bump` — `bump` is `pub(super)` — visible only in `a`'s subtree")),
        "{diags:?}"
    );
}

#[test]
fn member_visibility_static_calls() {
    let dep = modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]);
    // a private static from the root: refused, owner prefixed
    let acc = String::from(
        "pub class Acc { n: i32 }\n\
         impl Acc {\n\
         \x20   fn make(n: i32) -> Acc { return Acc { n: n }; }\n\
         \x20   pub fn bump(self) -> i32 { return self.n + 1; }\n\
         }\n\
         pub fn inside() -> i32 { return Acc::make(41).bump(); }\n",
    );
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { return a::Acc::make(41).bump(); }\n",
            vec![("a", Vis::Self_, acc.as_str())],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`Acc.make` — `make` is private to module `a`")),
        "{diags:?}"
    );
    // ...and the same static SAME-MODULE runs
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { return a::inside(); }\n",
            vec![("a", Vis::Self_, acc.as_str())],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 42);

    // the `[constructor]` sugar `Type(..)` IS the class-method call —
    // the seal rides the member's `pub`: a private ctor refuses from
    // the root, answers in its own module
    let point = String::from(
        "pub class Point { x: i32; y: i32 }\n\
         impl Point {\n\
         \x20   [constructor] fn from_xy(x: i32, y: i32) -> Self { return Self { x: x, y: y }; }\n\
         }\n\
         pub fn inside() -> i32 { return Point(40, 2).x + 2; }\n",
    );
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { let p = a::Point(40, 2); return p.x; }\n",
            vec![("a", Vis::Self_, point.as_str())],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`Point.from_xy` — `from_xy` is private to module `a`")),
        "{diags:?}"
    );
    let pkgs = vec![
        dep,
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { return a::inside(); }\n",
            vec![("a", Vis::Self_, point.as_str())],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 42);
}

#[test]
fn member_visibility_enum_methods() {
    let dep = modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]);
    // `flip`/`start` spell the two members' dials
    let mood = |flip: &str, start: &str| {
        format!(
            "pub enum Mood {{ Low, High }}\n\
             impl Mood {{\n\
             \x20   {flip}fn flipped(self) -> Mood {{ return when (self) {{ Mood::Low -> Mood::High, Mood::High -> Mood::Low }}; }}\n\
             \x20   {start}fn start() -> Self {{ return Mood::Low; }}\n\
             }}\n\
             pub fn low() -> Mood {{ return Mood::Low; }}\n\
             impl Mood {{ pub fn into_i(self) -> i32 {{ return 7; }} }}\n"
        )
    };
    // the RECEIVER lane, `pub`: crosses to the root
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { let m = a::low(); return m.flipped().into_i(); }\n",
            vec![("a", Vis::Self_, mood("pub ", "pub ").as_str())],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 7);

    // ...private: refused with the member diagnostic
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { let m = a::low(); return m.flipped().into_i(); }\n",
            vec![("a", Vis::Self_, mood("", "pub ").as_str())],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`Mood.flipped` — `flipped` is private to module `a`")),
        "{diags:?}"
    );

    // the STATIC lane: a private enum static refuses, a pub one crosses
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { return a::Mood::start().into_i(); }\n",
            vec![("a", Vis::Self_, mood("pub ", "").as_str())],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`Mood.start` — `start` is private to module `a`")),
        "{diags:?}"
    );

    let pkgs = vec![
        dep,
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { return a::Mood::start().into_i(); }\n",
            vec![("a", Vis::Self_, mood("pub ", "pub ").as_str())],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 7);
}

#[test]
fn the_todolist_shape_private_impl_methods_are_errors() {
    // the repro's METHOD shape: `imp` declares a `pub class` whose
    // inherent impl members are plain `fn` — the root's `append_task`/
    // `toggle_task` calls refuse with the member diagnostic (the
    // field/literal halves land in the field phase)
    let imp = String::from(
        "pub class TodoList { _id: u64 }\n\
         impl TodoList {\n\
         \x20   fn toggle_task(self, id: u64) { self._id += id; }\n\
         \x20   fn append_task(self, t: str) { self._id += 1; }\n\
         }\n\
         pub fn mk() -> TodoList { return TodoList { _id: 0 }; }\n",
    );
    let main_src = "mod imp;\nentry fn main() -> i32 {\n\
                    \x20   let list = imp::mk();\n\
                    \x20   list.toggle_task(1);\n\
                    \x20   list.append_task(\"Shutdown\");\n\
                    \x20   return 0;\n\
                    }\n";
    let pkgs = vec![
        modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]),
        modpkg("pkg", main_src, vec![("imp", Vis::Self_, imp.as_str())]),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags.iter().any(
            |d| d.contains("`TodoList.toggle_task` — `toggle_task` is private to module `imp`")
        ),
        "{diags:?}"
    );
    assert!(
        diags.iter().any(
            |d| d.contains("`TodoList.append_task` — `append_task` is private to module `imp`")
        ),
        "{diags:?}"
    );
    // the same class with `pub` members runs — the law is the dial,
    // never the class
    let pub_imp = imp
        .replace("fn toggle_task", "pub fn toggle_task")
        .replace("fn append_task", "pub fn append_task");
    let pkgs = vec![
        modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]),
        modpkg("pkg", main_src, vec![("imp", Vis::Self_, pub_imp.as_str())]),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 0);
}

#[test]
fn for_of_gates_the_iterable_member() {
    // the designated `[iterable]` member takes the `pub` dial: the
    // weave's `xs.<member>(emit)` binds at the for-of site. The
    // accumulator rides a struct cell (the every-field-defaulted
    // literal) — the shape the for-of capture law drives cleanly.
    let count = |dial: &str| {
        format!(
            "pub struct Acc {{ hits: i32 = 0; }}\n\
             pub class Count {{ n: i32 }}\n\
             impl Count {{\n\
             \x20   fn new(n: i32) -> Self {{ return Self {{ n: n }}; }}\n\
             \x20   [iterable] {dial}fn iterate(self, emit: fn(i32) -> bool) {{\n\
             \x20       let i = 1;\n\
             \x20       while (i <= self.n) {{\n\
             \x20           if (!emit(i)) {{ return; }}\n\
             \x20           i += 1;\n\
             \x20       }}\n\
             \x20   }}\n\
             }}\n\
             pub fn mk(n: i32) -> Count {{ return Count::new(n); }}\n\
             pub fn new_acc() -> Acc {{ return Acc {{ }}; }}\n\
             pub fn sum_to(n: i32) -> i32 {{\n\
             \x20   let acc: ?Acc = Acc {{ }};\n\
             \x20   let c = Count::new(n);\n\
             \x20   for (let v of c) {{ acc!.hits += 1; }}\n\
             \x20   return acc!.hits;\n\
             }}\n"
        )
    };
    let root_loop = "mod a;\nentry fn main() -> i32 {\n\
                     \x20   let acc = a::new_acc();\n\
                     \x20   let c = a::mk(3);\n\
                     \x20   for (let v of c) { acc.hits += 1; }\n\
                     \x20   return acc.hits;\n\
                     }\n";
    let dep = modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]);
    // a private marked member refuses the root's for-of
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            root_loop,
            vec![("a", Vis::Self_, count("").as_str())],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`Count.iterate` — `iterate` is private to module `a`")),
        "{diags:?}"
    );
    // same-module for-of over the private member: runs (3 iterations)
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { return a::sum_to(3); }\n",
            vec![("a", Vis::Self_, count("").as_str())],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 3);
    // and a `pub` marked member crosses: the root's for-of runs
    let pkgs = vec![
        dep,
        modpkg(
            "pkg",
            root_loop,
            vec![("a", Vis::Self_, count("pub ").as_str())],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 3);
}

// =====================================================================
// the member-visibility law — FIELDS + LITERALS (the field lanes): a
// class field's read, its write, and a literal NAMING it take the same
// `pub` dial the methods took above. Struct fields stay always-pub —
// the law's DataKind::Struct exemption is pinned separately below.
// =====================================================================

/// The Box-on-`a` fixture: a `pub class` with one field spelled `vis`
/// (`None` = plain), a `pub` getter, a `pub` maker, and the
/// same-module `inside_*` cells for every lane (read, write, literal,
/// and the `::`-spelled path read).
fn box_mod(vis: &str) -> String {
    format!(
        "pub class Box {{ {vis}v: i32 }}\n\
         impl Box {{ pub fn get(self) -> i32 {{ return self.v; }} }}\n\
         pub fn mk(n: i32) -> Box {{ return Box {{ v: n }}; }}\n\
         pub fn inside_read() -> i32 {{ let b = mk(41); return b.v; }}\n\
         pub fn inside_write() -> i32 {{ let b = mk(41); b.v = 42; return b.v; }}\n\
         pub fn inside_lit() -> i32 {{ let b = Box {{ v: 41 }}; return b.get(); }}\n\
         pub fn inside_colon() -> i32 {{ let b = mk(41); return b::v; }}\n"
    )
}

/// A site module's three cross-module lane fns against `pfx` (the
/// class module's qualified head) plus the `go` that sums them. The
/// fn names carry `tag` (fn names are package-global — two site
/// modules in one world must not collide). The literal head is a bare
/// ident, so that lane rides a `use` of the class; every fn body
/// type-checks even unpublished, so one compile reports each lane's
/// verdict and one run sums 41 + 42 + 41.
fn box_site(pfx: &str, tag: &str) -> String {
    format!(
        "use {pfx}::{{ Box }};\n\
         pub fn {tag}_read() -> i32 {{ let b = {pfx}::mk(41); return b.v; }}\n\
         pub fn {tag}_write() -> i32 {{ let b = {pfx}::mk(41); b.v = 42; return b.get(); }}\n\
         pub fn {tag}_lit() -> i32 {{ let b = Box {{ v: 41 }}; return b.get(); }}\n\
         pub fn {tag}_go() -> i32 {{ return {tag}_read() + {tag}_write() + {tag}_lit(); }}\n"
    )
}

#[test]
fn member_visibility_fields_matrix() {
    let dep = modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]);

    // the declaring module's own cells, every dial: the law is the
    // dial, never the class — same-module reads, writes, literals,
    // and the `::` path form all run (41 + 42 + 41 + 41)
    for dial in ["", "pub ", "pub(pkg) ", "pub(super) "] {
        let pkgs = vec![
            dep.clone(),
            modpkg(
                "pkg",
                "mod a;\nentry fn main() -> i32 { return a::inside_read() + a::inside_write() + a::inside_lit() + a::inside_colon(); }\n",
                vec![("a", Vis::Self_, box_mod(dial).as_str())],
            ),
        ];
        assert_eq!(run_main_pkgs(&pkgs, "pkg"), 165, "same-module `{dial}v`");
    }

    // plain field from the ROOT: all three lanes refuse with the
    // phase-1 wording family — the owner prefixed, the free-fn hint
    // after the dash
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "use a::{ Box };\nmod a;\n\
             fn r() -> i32 { let b = a::mk(41); return b.v; }\n\
             fn w() -> i32 { let b = a::mk(41); b.v = 42; return b.get(); }\n\
             fn l() -> i32 { let b = Box { v: 41 }; return b.get(); }\n\
             entry fn main() -> i32 { return r() + w() + l(); }\n",
            vec![("a", Vis::Self_, box_mod("").as_str())],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.contains("`Box.v` — `v` is private to module `a`"))
            .count(),
        3,
        "read, write, and literal each diagnose: {diags:?}"
    );
    assert!(
        diags
            .iter()
            .any(|d| d.contains("declare it `pub` (or `pub(pkg)`) to widen")),
        "{diags:?}"
    );

    // plain field from a DESCENDANT (site in `a/sub`, class in `a`):
    // the declaring module's subtree sees it — all three lanes run
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { return a::sub::sub_go(); }\n",
            vec![
                (
                    "a",
                    Vis::Self_,
                    format!("pub mod sub;\n{}", box_mod("")).as_str(),
                ),
                ("a/sub", Vis::Pub, box_site("a", "sub").as_str()),
            ],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 124);

    // plain field from a SIBLING subtree (class in `a/c`, site in
    // `a/d`): refused — `a/d` is no descendant of `a/c`
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { return a::d::d_go(); }\n",
            vec![
                ("a", Vis::Self_, "pub mod c;\npub mod d;\n"),
                ("a/c", Vis::Pub, box_mod("").as_str()),
                ("a/d", Vis::Pub, box_site("a::c", "d").as_str()),
            ],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.contains("`Box.v` — `v` is private to module `a/c`"))
            .count(),
        3,
        "{diags:?}"
    );

    // `pub` and `pub(pkg)`: cross to the root, a sibling subtree, and
    // another top-level module alike
    for dial in ["pub ", "pub(pkg) "] {
        let pkgs =
            vec![
            dep.clone(),
            modpkg(
                "pkg",
                "mod a;\nmod b;\nentry fn main() -> i32 { return a::b::ab_go() + b::b_go(); }\n",
                vec![
                    ("a", Vis::Self_, format!("pub mod b;\n{}", box_mod(dial)).as_str()),
                    ("a/b", Vis::Pub, box_site("a", "ab").as_str()),
                    ("b", Vis::Pub, box_site("a", "b").as_str()),
                ],
            ),
        ];
        assert_eq!(run_main_pkgs(&pkgs, "pkg"), 124 + 124, "`{dial}v` crosses");
    }

    // `pub(super)` (class in `a/c`): the parent module's subtree —
    // `a` and `a/d` reach the field, the root does not
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { return a::a_go() + a::d::d_go(); }\n",
            vec![
                (
                    "a",
                    Vis::Self_,
                    format!("pub mod c;\npub mod d;\n{}", box_site("a::c", "a")).as_str(),
                ),
                ("a/c", Vis::Pub, box_mod("pub(super) ").as_str()),
                ("a/d", Vis::Pub, box_site("a::c", "d").as_str()),
            ],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 124 + 124);

    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "use a::c::{ Box };\nmod a;\n\
             fn r() -> i32 { let b = a::c::mk(41); return b.v; }\n\
             fn w() -> i32 { let b = a::c::mk(41); b.v = 42; return b.get(); }\n\
             fn l() -> i32 { let b = Box { v: 41 }; return b.get(); }\n\
             entry fn main() -> i32 { return r() + w() + l(); }\n",
            vec![
                ("a", Vis::Self_, "pub mod c;\n"),
                ("a/c", Vis::Pub, box_mod("pub(super) ").as_str()),
            ],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert_eq!(
        diags
            .iter()
            .filter(|d| {
                d.contains("`Box.v` — `v` is `pub(super)` — visible only in `a`'s subtree")
            })
            .count(),
        3,
        "the read, the write, and the literal each diagnose: {diags:?}"
    );

    // the `::`-spelled path form rides the same dial (the path-chain
    // lanes: a `b::v` read, a `b::v = ..` write)
    let pkgs = vec![
        dep,
        modpkg(
            "pkg",
            "mod a;\n\
             fn r() -> i32 { let b = a::mk(41); return b::v; }\n\
             fn w() -> i32 { let b = a::mk(41); b::v = 42; return b.get(); }\n\
             entry fn main() -> i32 { return r() + w(); }\n",
            vec![("a", Vis::Self_, box_mod("").as_str())],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.contains("`Box.v` — `v` is private to module `a`"))
            .count(),
        2,
        "the path-form read and write each diagnose: {diags:?}"
    );
}

// =====================================================================
// the member-visibility law — FIELDS, the cross-package half (the
// carried dial): a record the consumer holds no decl for answers from
// the surface-carried rows. `pub` passes (structs stamp it AT THE
// STAMP); every other dial refuses — strictly, `pub(pkg)`/`pub(super)`
// included.
// =====================================================================

/// The exporting package's fixture: the class module `a` (the
/// `box_mod` shape) under a `pub mod a;` root — the consumer's
/// `use dep::a::{ .. }` door.
fn box_pkg(dial: &str) -> rut_driver::Pkg {
    modpkg(
        "dep",
        "pub mod a;\nentry fn main() -> i32 { return 0; }\n",
        vec![("a", Vis::Pub, box_mod(dial).as_str())],
    )
}

/// The consumer's three cross-package lane fns against the dep door:
/// read, write, literal (`Box` bare through the use). The go sums the
/// runnable pair + the literal's getter.
fn box_pkg_site() -> String {
    "use dep::a::{ Box, mk };\n\
     fn r() -> i32 { let b = mk(41); return b.v; }\n\
     fn w() -> i32 { let b = mk(41); b.v = 42; return b.get(); }\n\
     fn l() -> i32 { let b = Box { v: 41 }; return b.get(); }\n\
     entry fn main() -> i32 { return r() + w() + l(); }\n"
        .to_string()
}

#[test]
fn member_visibility_fields_cross_package() {
    // private field across the use door: the read and the write refuse
    // with the carried wording — the origin package named, `pub` the
    // one widening that crosses; the literal refuses at the class gate
    // (a used class has no instance literal — construction is the
    // class's own statics)
    let pkgs = vec![box_pkg(""), modpkg("pkg", box_pkg_site().as_str(), vec![])];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert_eq!(
        diags
            .iter()
            .filter(|d| d
                .contains("`Box.v` — `v` is private to package `dep` — declare it `pub` to cross"))
            .count(),
        2,
        "the read and the write each diagnose: {diags:?}"
    );
    assert!(
        diags
            .iter()
            .any(|d| d.contains("classes have no instance literal")),
        "the literal stays refused at the class gate: {diags:?}"
    );

    // `pub` field: crosses — the read and the write compile clean (the
    // literal stays refused at the class gate for ANY dial — a used
    // class has no instance literal; the runtime half rides the real
    // walk flow, pinned below)
    let pkg_body = "use dep::a::{ Box, mk };\n\
                    fn r() -> i32 { let b = mk(41); return b.v; }\n\
                    fn w() -> i32 { let b = mk(41); b.v = 42; return b.get(); }\n\
                    entry fn main() -> i32 { return r() + w(); }\n"
        .to_string();
    let pkgs = vec![box_pkg("pub "), modpkg("pkg", pkg_body.as_str(), vec![])];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(diags.is_empty(), "`pub v` crosses: {diags:?}");

    // struct fields across the use door: the always-pub law rides the
    // carried rows (structs stamp `Pub` AT THE STAMP) — read, write,
    // literal all compile clean
    let point = "pub struct Point { x: i32; y: i32 }\n\
                 pub fn mk(x: i32) -> Point { return Point { x: x, y: 0 }; }\n";
    let dep = modpkg(
        "dep",
        "pub mod a;\nentry fn main() -> i32 { return 0; }\n",
        vec![("a", Vis::Pub, point)],
    );
    let pkgs = vec![
        dep,
        modpkg(
            "pkg",
            "use dep::a::{ Point, mk };\n\
             entry fn main() -> i32 {\n\
             \x20   let p = mk(40);\n\
             \x20   p.y = 2;\n\
             \x20   let q = Point { x: 40, y: 2 };\n\
             \x20   return p.x + p.y + q.x + q.y;\n\
             }\n",
            vec![],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(diags.is_empty(), "struct fields cross: {diags:?}");

    // `pub(pkg)`: package-wide AT HOME, refused across the door — the
    // strict carried check, never the module predicate (whose
    // `Pkg => true` arm would wrongly pass)
    for dial in ["pub(pkg) ", "pub(super) "] {
        let expect = if dial.starts_with("pub(pkg)") {
            "`Box.v` — `v` is `pub(pkg)` — visible only inside package `dep`; declare it `pub` to cross"
        } else {
            "`Box.v` — `v` is `pub(super)` — visible only in its parent module's subtree inside package `dep`; declare it `pub` to cross"
        };
        let pkgs = vec![
            box_pkg(dial),
            modpkg("pkg", box_pkg_site().as_str(), vec![]),
        ];
        let diags = compile_with_diags(&pkgs, "pkg");
        assert_eq!(
            diags.iter().filter(|d| d.contains(expect)).count(),
            2,
            "`{dial}v` refuses across the door: {diags:?}"
        );
    }

    // the method control: a used class's inherent-method surface
    // carries only `pub` fns, so a private (and a `pub(pkg)` /
    // `pub(super)`) member call refuses across the door exactly as
    // before this phase — the field change gates nothing there
    for dial in [None, Some("pub(pkg) "), Some("pub(super) ")] {
        let pkgs = vec![
            modpkg(
                "dep",
                "pub mod a;\nentry fn main() -> i32 { return 0; }\n",
                vec![("a", Vis::Pub, counter_mod(dial).as_str())],
            ),
            modpkg(
                "pkg",
                "use dep::a::{ Counter, mk };\n\
                 entry fn main() -> i32 { let c = mk(41); return c.bump(); }\n",
                vec![],
            ),
        ];
        let diags = compile_with_diags(&pkgs, "pkg");
        assert!(!diags.is_empty(), "`{dial:?} bump` refuses across the door");
    }

    // the closed mirror hole: a used GENERIC class's literal routes
    // through the mirror arm (the instantiation row IS the layout) —
    // the carried dial gates it now, the phase's wording
    let node = "pub class Node<T> { v: T }\n\
                pub fn mkv(v: i32) -> Node<i32> { return Node<i32> { v: v }; }\n";
    let pkgs = vec![
        modpkg(
            "dep",
            "pub mod a;\nentry fn main() -> i32 { return 0; }\n",
            vec![("a", Vis::Pub, node)],
        ),
        modpkg(
            "pkg",
            "use dep::a::{ Node };\n\
             entry fn main() -> i32 { let n = Node<i32> { v: 41 }; return n.v; }\n",
            vec![],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags.iter().any(|d| d
            .contains("`Node.v` — `v` is private to package `dep` — declare it `pub` to cross")),
        "the mirror-arm literal gates on the carried dial: {diags:?}"
    );
}

/// The cross-package field law, END TO END over the real walk flow (the
/// hand two-lib world above is the gate's shape; this one packs the dep
/// as a source zip and mounts it the way a manifest dep mounts): the
/// carried dial crosses the wire AND the runtime reads/writes the pub
/// field; the private dial refuses at compile with the carried wording.
#[test]
fn member_visibility_fields_cross_package_runs() {
    use common::{load, pack_zip, Table};
    use std::collections::BTreeMap;

    let box_dep = |dial: &str, root: &Path| {
        let dep = root.join("dep");
        write(&dep, "rut.jsonc", r#"{ "name": "dep" }"#);
        write(&dep, "src/mod.rut", box_mod(dial).as_str());
        pack_zip(&dep, &empty()).expect("pack the dep")
    };
    let app_with = |body: &str, root: &Path| {
        let app = root.join("app");
        write(
            &app,
            "rut.jsonc",
            r#"{ "name": "app", "deps": { "dep": { "url": "https://cdn.example/x/dep.zip" } } }"#,
        );
        write(&app, "src/mod.rut", body);
        app
    };
    let mount = |app: &Path, zip: &[u8]| {
        let sha: String = {
            use sha2::{Digest, Sha256};
            let mut h = Sha256::new();
            h.update(zip);
            h.finalize().iter().map(|b| format!("{b:02x}")).collect()
        };
        write(
            app,
            "rut.lock",
            &format!(
                r#"{{ "format": "rutlock", "format_version": 1, "deps": [{{ "pkg": "dep", "url": "https://cdn.example/x/dep.zip", "sha256": "{sha}" }}] }}"#
            ),
        );
        let mut map = BTreeMap::new();
        map.insert("https://cdn.example/x/dep.zip".to_string(), zip.to_vec());
        load(app, &Table::from(map).depot()).expect("mount the dep zip")
    };
    let run_go = |program: rut_driver::Bundle| -> i32 {
        let root = program.root().to_string();
        let g = rut_driver::Session::builder()
            .bundle(program)
            .entrypoint(&root)
            .build()
            .compile()
            .expect("compile the walk");
        assert!(
            g.graph.diags.is_empty(),
            "{:?}",
            g.graph.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
        );
        let flat = rut_core::link::flatten(g.graph.program.expect("linked program"));
        rut_vm::verify::verify(&flat).expect("verify");
        let mut vm = rut_vm::interp::Vm::builder()
            .program(std::rc::Rc::new(flat))
            .limits(rut_vm::interp::Limits {
                fuel: Some(2_000_000),
                heap_limit_bytes: Some(16 * 1024 * 1024),
                interrupt_every: 1024,
            })
            .hosts(rut_vm::interp::HostRegistry::new())
            .build()
            .expect("vm");
        vm.call::<_, i32>("go", ()).expect("run go")
    };

    let root = scratch("fields-xpkg-run");
    // `pub`: the read crosses and RUNS — the value made by the dep's
    // `mk` reads back through the consumer's GetF (41)
    let zip = box_dep("pub ", &root);
    let app = app_with(
        "use dep::{ Box, mk };\n\
         entry fn go() -> i32 { let b = mk(41); return b.v; }\n",
        &root,
    );
    assert_eq!(run_go(mount(&app, &zip)), 41, "`pub v` reads across");

    // the write crosses too: 41 in, 42 back out through the dep's getter
    let app = app_with(
        "use dep::{ mk };\n\
         entry fn go() -> i32 { let b = mk(41); b.v = 42; return b.get(); }\n",
        &root,
    );
    assert_eq!(run_go(mount(&app, &zip)), 42, "`pub v` writes across");

    // private: the compile refuses with the carried wording — the
    // runtime never sees it
    let zip = box_dep("", &root);
    let app = app_with(
        "use dep::{ mk };\n\
         entry fn go() -> i32 { let b = mk(41); return b.v; }\n",
        &root,
    );
    let loaded = mount(&app, &zip);
    let program_root = loaded.root().to_string();
    let g = rut_driver::Session::builder()
        .bundle(loaded)
        .entrypoint(&program_root)
        .build()
        .compile()
        .expect("compile carries the diags");
    assert!(
        g.graph.diags.iter().any(|d| d
            .msg
            .contains("`Box.v` — `v` is private to package `dep` — declare it `pub` to cross")),
        "{:?}",
        g.graph.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );

    // `pub(pkg)`: refused across the door in the real flow too
    let zip = box_dep("pub(pkg) ", &root);
    let app = app_with(
        "use dep::{ mk };\n\
         entry fn go() -> i32 { let b = mk(41); return b.v; }\n",
        &root,
    );
    let loaded = mount(&app, &zip);
    let program_root = loaded.root().to_string();
    let g = rut_driver::Session::builder()
        .bundle(loaded)
        .entrypoint(&program_root)
        .build()
        .compile()
        .expect("compile carries the diags");
    assert!(
        g.graph
            .diags
            .iter()
            .any(|d| d.msg.contains(
                "`Box.v` — `v` is `pub(pkg)` — visible only inside package `dep`; declare it `pub` to cross"
            )),
        "{:?}",
        g.graph.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
}

#[test]
fn struct_fields_stay_public_cross_module() {
    // the always-pub law pinned: `DataKind::Struct` has no dial — a
    // struct field reads, writes, and literal-spells from another
    // module exactly as before this phase
    let point = "pub struct Point { x: i32; y: i32 }\n\
                 pub fn mk(x: i32) -> Point { return Point { x: x, y: 0 }; }\n";
    let pkgs = vec![
        modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "use a::{ Point };\nmod a;\nentry fn main() -> i32 {\n\
             \x20   let p = a::mk(40);\n\
             \x20   p.y = 2;\n\
             \x20   let q = Point { x: 40, y: 2 };\n\
             \x20   return p.x + p.y + q.x + q.y;\n\
             }\n",
            vec![("a", Vis::Self_, point)],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 84);
}

/// The repro's `imp` module with its members' dials spelled: `pubf`
/// fronts the two methods, `pubfld` the two fields.
fn todolist_mod(pubf: &str, pubfld: &str) -> String {
    format!(
        "pub class TodoList {{ {pubfld}_id: i32; {pubfld}tasks: str }}\n\
         impl TodoList {{\n\
         \x20   {pubf}fn toggle_task(self, id: i32) {{ self._id += id; }}\n\
         \x20   {pubf}fn append_task(self, t: str) {{ self.tasks = t; }}\n\
         }}\n\
         pub fn mk() -> TodoList {{ return TodoList {{ _id: 0, tasks: \"\" }}; }}\n"
    )
}

#[test]
fn the_todolist_shape_private_fields_are_errors() {
    // the repro's FIELD/LITERAL half, methods already `pub`: the
    // root's `list.tasks` read and the literals' `_id`/`tasks`
    // spellings refuse with the member diagnostic (each probe fn
    // binds its own list — a failed literal poisons its name)
    let imp = todolist_mod("pub ", "");
    let main_src = "use imp::{ TodoList };\nmod imp;\n\
                    fn peek() -> i32 { let l = imp::mk(); return l.tasks.len(); }\n\
                    fn lit_b() -> i32 { let l = TodoList { tasks: \"\", _id: 0 }; return l.tasks.len(); }\n\
                    entry fn main() -> i32 {\n\
                    \x20   let list = TodoList { _id: 5, tasks: \"\" };\n\
                    \x20   return peek() + lit_b() + list.tasks.len();\n\
                    }\n";
    let pkgs = vec![
        modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]),
        modpkg("pkg", main_src, vec![("imp", Vis::Self_, imp.as_str())]),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`TodoList.tasks` — `tasks` is private to module `imp`")),
        "{diags:?}"
    );
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`TodoList._id` — `_id` is private to module `imp`")),
        "{diags:?}"
    );

    // spelling `pub` on the fields turns the same program green and
    // correct: the root reads and writes the fields, appends through
    // the (already pub) method ("Shutdown" = 8 codepoints, _id 5 + 3)
    let pub_imp = todolist_mod("pub ", "pub ");
    let main_src = "use imp::{ TodoList };\nmod imp;\n\
                    fn peek(list: TodoList) -> i32 { return list.tasks.len(); }\n\
                    entry fn main() -> i32 {\n\
                    \x20   let list = TodoList { _id: 5, tasks: \"\" };\n\
                    \x20   list.append_task(\"Shutdown\");\n\
                    \x20   list.toggle_task(3);\n\
                    \x20   return peek(list) + list._id;\n\
                    }\n";
    let pkgs = vec![
        modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]),
        modpkg("pkg", main_src, vec![("imp", Vis::Self_, pub_imp.as_str())]),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 16);
}

#[test]
fn the_todolist_shape_private_members_full_two_file_shape() {
    // the repro's FULL two-file shape — the phase-1 methods PLUS this
    // phase's fields and literal: the root's toggle_task/append_task
    // calls, its `list.tasks` read, and the literal's `_id`/`tasks`
    // spellings ALL refuse in one compile (each site is its own fn —
    // the sibling-recovery walk reports every lane)
    let imp = todolist_mod("", "");
    let main_src = "use imp::{ TodoList };\nmod imp;\n\
                    fn peek() -> i32 { let l = imp::mk(); return l.tasks.len(); }\n\
                    fn lit_b() -> i32 { let l = TodoList { tasks: \"\", _id: 0 }; return 0; }\n\
                    entry fn main() -> i32 {\n\
                    \x20   let list = TodoList { _id: 5, tasks: \"\" };\n\
                    \x20   let other = imp::mk();\n\
                    \x20   other.toggle_task(1);\n\
                    \x20   other.append_task(\"Shutdown\");\n\
                    \x20   return peek() + lit_b();\n\
                    }\n";
    let pkgs = vec![
        modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]),
        modpkg("pkg", main_src, vec![("imp", Vis::Self_, imp.as_str())]),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    for want in [
        "`TodoList.toggle_task` — `toggle_task` is private to module `imp`",
        "`TodoList.append_task` — `append_task` is private to module `imp`",
        "`TodoList.tasks` — `tasks` is private to module `imp`",
        "`TodoList._id` — `_id` is private to module `imp`",
    ] {
        assert!(
            diags.iter().any(|d| d.contains(want)),
            "missing `{want}`: {diags:?}"
        );
    }

    // spelling `pub` on all four members turns the program green with
    // the correct output ("Shutdown" = 8 codepoints, _id 5 + 3)
    let pub_imp = todolist_mod("pub ", "pub ");
    let main_src = "use imp::{ TodoList };\nmod imp;\n\
                    entry fn main() -> i32 {\n\
                    \x20   let list = TodoList { _id: 5, tasks: \"\" };\n\
                    \x20   list.append_task(\"Shutdown\");\n\
                    \x20   list.toggle_task(3);\n\
                    \x20   return list.tasks.len() + list._id;\n\
                    }\n";
    let pkgs = vec![
        modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]),
        modpkg("pkg", main_src, vec![("imp", Vis::Self_, pub_imp.as_str())]),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 16);
}

#[test]
fn use_through_pub_mod_chain_two_levels() {
    // `use dep::alpha::beta::{cell}` — the two-level pub mod walk,
    // then the leaf binds and the bare call resolves
    let dep = modpkg(
        "dep",
        "pub mod alpha;\n",
        vec![
            (
                "alpha",
                Vis::Pub,
                "pub mod beta;\npub fn top() -> i32 { return 10; }\n",
            ),
            (
                "alpha/beta",
                Vis::Pub,
                "pub fn cell() -> i32 { return 2; }\n",
            ),
        ],
    );
    let consumer = modpkg(
        "pkg",
        "use dep::alpha::beta::{cell};\nuse dep::alpha::{top};\nentry fn main() -> i32 { return cell() + top(); }\n",
        vec![],
    );
    assert_eq!(run_main_pkgs(&[dep, consumer], "pkg"), 12);
}

#[test]
fn use_of_a_non_pub_mod_is_rejected() {
    let diags = compile_with_diags(
        &[
            modpkg(
                "dep",
                "pub mod alpha;\nmod secret;\n",
                vec![
                    ("alpha", Vis::Pub, "pub fn top() -> i32 { return 10; }\n"),
                    (
                        "secret",
                        Vis::Self_,
                        "pub fn whisper() -> i32 { return 1; }\n",
                    ),
                ],
            ),
            modpkg(
                "pkg",
                "use dep::secret::{whisper};\nentry fn main() -> i32 { return whisper(); }\n",
                vec![],
            ),
        ],
        "pkg",
    );
    assert!(
        diags.iter().any(|d| d
            .contains("`secret` is not visible from outside the package (`mod`, not `pub mod`)")),
        "{diags:?}"
    );
}

#[test]
fn an_inherent_impl_in_the_wrong_module_is_rejected() {
    let pkgs = vec![
        modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "mod a;\nimpl Counter { pub fn bump(self) -> i32 { return self.n + 1; } }\nentry fn main() -> i32 { return 0; }\n",
            vec![("a", Vis::Self_, "pub struct Counter { n: i32 }\n")],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags.iter().any(|d| d.contains(
            "an inherent impl for `Counter` must live in `Counter`'s module (a/mod.rut)"
        )),
        "{diags:?}"
    );
    // the impl in ITS module compiles and runs
    let ok = vec![
        modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { return a::bumped(); }\n",
            vec![(
                "a",
                Vis::Self_,
                "pub struct Counter { n: i32 }\nimpl Counter { pub fn bump(self) -> i32 { return self.n + 1; } }\npub fn bumped() -> i32 { let c = Counter { n: 41 }; return c.bump(); }\n",
            )],
        ),
    ];
    assert_eq!(run_main_pkgs(&ok, "pkg"), 42);
}

#[test]
fn a_package_head_in_a_position_names_the_use_fix() {
    // dep is use-bound in pkg; a FLAT dep's root fn written directly
    // in a position (`dep::top()`) refuses — a module path never
    // rooted inside a flat dep, so uses stay its only door
    let pkgs = vec![
        modpkg("dep", "pub fn top() -> i32 { return 10; }\n", vec![]),
        modpkg(
            "pkg",
            "use dep::{};\nentry fn main() -> i32 { return dep::top(); }\n",
            vec![],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("uses are the only cross-package door")
                && d.contains("use dep::{ top }")),
        "{diags:?}"
    );
}

#[test]
fn the_fully_qualified_module_path_needs_no_use() {
    // a TREE-carrying dep's module path is the manifest's own naming:
    // `dep::alpha::top()` resolves with NO use spelling the module
    // (the plan's second caller form), and the module binding rides a
    // use too (`use dep::{ alpha }` + `alpha::top()`)
    let pkgs = vec![
        modpkg(
            "dep",
            "pub mod alpha;\n",
            vec![("alpha", Vis::Pub, "pub fn top() -> i32 { return 10; }\n")],
        ),
        modpkg(
            "pkg",
            "entry fn main() -> i32 { return dep::alpha::top(); }\n",
            vec![],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 10);
    let pkgs = vec![
        modpkg(
            "dep",
            "pub mod alpha;\n",
            vec![("alpha", Vis::Pub, "pub fn top() -> i32 { return 10; }\n")],
        ),
        modpkg(
            "pkg",
            "use dep::{ alpha };\nentry fn main() -> i32 { return alpha::top(); }\n",
            vec![],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 10);
}

#[test]
fn use_bindings_are_per_file() {
    // the root binds `cell` from dep; a's file does NOT — its bare
    // `cell()` stays unknown, naming where the binding lives
    let pkgs = vec![
        modpkg(
            "dep",
            "pub mod alpha;\n",
            vec![("alpha", Vis::Pub, "pub fn cell() -> i32 { return 2; }\n")],
        ),
        modpkg(
            "pkg",
            "use dep::alpha::{cell};\nmod a;\nentry fn main() -> i32 { return cell() + a::go(); }\n",
            vec![("a", Vis::Self_, "pub fn go() -> i32 { return cell(); }\n")],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags.iter().any(
            |d| d.contains("`cell` is bound by a `use` in the root module")
                && d.contains("write the `use` in this file")
        ),
        "{diags:?}"
    );
}

#[test]
fn cross_file_methods_and_members_collect() {
    // a's class carries its methods; the ROOT constructs and calls
    // them through the qualified path — the type's module owns the
    // surface, the compiling file is just the entry
    let pkgs = vec![
        modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { let c: a::Acc = a::mk(40); return c.bump2(); }\n",
            vec![(
                "a",
                Vis::Self_,
                "pub struct Acc { n: i32 }\nimpl Acc {\n    pub fn bump2(self) -> i32 { return self.n + 2; }\n}\npub fn mk(n: i32) -> Acc { return Acc { n: n }; }\n",
            )],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 42);
}

#[test]
fn duplicate_names_across_modules_are_loud() {
    let pkgs = vec![
        modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "mod a;\nmod b;\nentry fn main() -> i32 { return 0; }\n",
            vec![
                ("a", Vis::Self_, "pub struct Thing { v: i32 }\n"),
                ("b", Vis::Self_, "pub struct Thing { v: i32 }\n"),
            ],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("duplicate type name `Thing`")
                && d.contains("already declared in module `a`")),
        "{diags:?}"
    );
}

#[test]
fn qualified_iface_and_generic_types_resolve() {
    // a's interface as a qualified param type; a's generic class
    // instantiated through the qualified spelling
    let pkgs = vec![
        modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 {\n    let b: a::Box<i32> = a::mkbox(40);\n    return a::widen(b) + 2;\n}\n",
            vec![(
                "a",
                Vis::Self_,
                "pub interface Sized { fn size(self) -> i32; }\npub class Box<T> { item: T }\npub fn mkbox(v: i32) -> Box<i32> { return Box { item: v }; }\npub fn widen(b: Box<i32>) -> i32 { return b.item; }\n",
            )],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 42);
}

#[test]
fn qualified_static_call_through_the_mod_path() {
    // `a.Counter.make(41).bump()` — the static form on the walked
    // module's type (`a.Counter`), then the instance call
    let pkgs = vec![
        modpkg("dep", "entry fn main() -> i32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "mod a;\nentry fn main() -> i32 { let c = a::Counter::make(41); return c.bump(); }\n",
            vec![(
                "a",
                Vis::Self_,
                "pub struct Counter { n: i32 }\nimpl Counter {\n    pub fn make(n: i32) -> Counter { return Counter { n: n }; }\n    pub fn bump(self) -> i32 { return self.n + 1; }\n}\n",
            )],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 42);
}

// =====================================================================
// the per-file binding law (plan10 phase 1): every `use` binds its own
// file — two files' same-named imports are two live rows; a leaf bound
// twice in ONE file is the second spelling's error; nothing binds
// ambient except the flagged prelude rows.
// =====================================================================

#[test]
fn two_files_same_name_both_live() {
    // the E3 world, now green: the root's `use pkga::{dup}` and the
    // child's `use pkgb::{dup}` are two live bindings — the root's
    // dup(41) calls pkga's (+1), the child's dup(10) calls pkgb's (×2).
    // Under the old unit-global last-writer-wins the root's call stole
    // pkgb's row (`argument 1 is i64, str expected`); today each file
    // resolves through its own import.
    let pkgs = vec![
        modpkg(
            "pkga",
            "pub fn dup(x: i32) -> i32 { return x + 1; }\n",
            vec![],
        ),
        modpkg(
            "pkgb",
            "pub fn dup(x: i32) -> i32 { return x * 2; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "mod child;\nuse pkga::{ dup };\nuse child::{ go };\nentry fn main() -> i32 {\n    return dup(41) + go();\n}\n",
            vec![(
                "child",
                Vis::Pub,
                "use pkgb::{ dup };\npub fn go() -> i32 { return dup(10); }\n",
            )],
        ),
    ];
    // 42 (pkga's dup at the root) + 20 (pkgb's dup in the child)
    assert_eq!(run_main_pkgs(&pkgs, "app"), 62);
}

#[test]
fn one_file_two_heads_same_leaf_errors() {
    // the NAME law: `dup` spelled by two use leaves in the SAME file —
    // different heads, same file — errors at the second spelling,
    // citing the first
    let pkgs = vec![
        modpkg(
            "pkga",
            "pub fn dup(x: i32) -> i32 { return x + 1; }\n",
            vec![],
        ),
        modpkg("pkgb", "pub fn dup(s: str) -> str { return s; }\n", vec![]),
        modpkg(
            "app",
            "use pkga::{ dup };\nuse pkgb::{ dup };\nentry fn main() -> i32 { return dup(41); }\n",
            vec![],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "app");
    assert!(
        diags.iter().any(|d| d.contains("duplicate name `dup`")
            && d.contains("`use pkga::{ dup }`")
            && d.contains("already binds it in this file")),
        "{diags:?}"
    );
}

#[test]
fn one_file_same_head_same_leaf_twice_errors() {
    // the user's exact ruling: `use a::{x}; use a::{x, y}` errors —
    // the leaf `x` is spelled twice in this file, the package is
    // irrelevant. A single list's self-duplicate (`use a::{ x, x }`)
    // gets the same treatment.
    let a = modpkg(
        "pkga",
        "pub fn x() -> i32 { return 1; }\npub fn y() -> i32 { return 2; }\n",
        vec![],
    );
    // two statements, one head, same leaf
    let twice = vec![
        a.clone(),
        modpkg(
            "app",
            "use pkga::{ x };\nuse pkga::{ x, y };\nentry fn main() -> i32 { return x(); }\n",
            vec![],
        ),
    ];
    let diags = compile_with_diags(&twice, "app");
    assert!(
        diags.iter().any(|d| d.contains("duplicate name `x`")
            && d.contains("`use pkga::{ x }`")
            && d.contains("already binds it in this file")),
        "{diags:?}"
    );
    // twice within ONE list
    let self_dup = vec![
        a.clone(),
        modpkg(
            "app",
            "use pkga::{ x, x };\nentry fn main() -> i32 { return x(); }\n",
            vec![],
        ),
    ];
    let diags = compile_with_diags(&self_dup, "app");
    assert!(
        diags.iter().any(
            |d| d.contains("duplicate name `x`") && d.contains("already binds it in this file")
        ),
        "{diags:?}"
    );
    // the control: two leaves, one head, DIFFERENT names — fine
    let ok = vec![
        a,
        modpkg(
            "app",
            "use pkga::{ x };\nuse pkga::{ y };\nentry fn main() -> i32 { return x() + y(); }\n",
            vec![],
        ),
    ];
    assert_eq!(run_main_pkgs(&ok, "app"), 3);
}

#[test]
fn unimported_name_errors_with_hint() {
    // the E4 world, flipped: `dup` is written in NO use statement of
    // the unit — the root's sibling use of `other` binds only `other`,
    // and the child's bare dup() call is the loud not-bound error
    // naming the exact fix
    let pkgs = vec![
        modpkg(
            "pkga",
            "pub fn other() -> i32 { return 7; }\npub fn dup(x: i32) -> i32 { return x + 1; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "mod child;\nuse pkga::{ other };\nuse child::{ go };\nentry fn main() -> i32 {\n    return go();\n}\n",
            vec![(
                "child",
                Vis::Pub,
                "pub fn go() -> i32 {\n    return dup(41);\n}\n",
            )],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "app");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`dup` is not bound — no `use` statement names it")),
        "{diags:?}"
    );
}

#[test]
fn other_file_binding_names_the_module() {
    // the root's `use` bound `dup`; the child's bare call misses and
    // the hint names where the binding lives (the root module) and the
    // fix (write the use in this file)
    let pkgs = vec![
        modpkg(
            "pkga",
            "pub fn dup(x: i32) -> i32 { return x + 1; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "mod child;\nuse pkga::{ dup };\nuse child::{ go };\nentry fn main() -> i32 {\n    return go();\n}\n",
            vec![(
                "child",
                Vis::Pub,
                "pub fn go() -> i32 {\n    return dup(41);\n}\n",
            )],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "app");
    assert!(
        diags.iter().any(
            |d| d.contains("`dup` is bound by a `use` in the root module")
                && d.contains("write the `use` in this file")
        ),
        "{diags:?}"
    );
}

#[test]
fn core_fns_are_gated_per_file() {
    // the flipped law (the ambient-vocabulary flip): the fns resolve
    // only through each FILE's own `use core::{ .. }` — the ambient
    // bit is the vocabulary law, and a child module needs its own use
    // (dep names bind per file; core's gated names are no different)
    let pkgs = vec![
        modpkg(
            "app",
            "mod child;\nuse child::{ go };\nentry fn main() -> i32 {\n    return go();\n}\n",
            vec![(
                "child",
                Vis::Pub,
                "use core::{ panic, string_join };\npub fn go() -> i32 {\n    let s = string_join([\"a\", \"b\"]);\n    if (s != \"ab\") { panic(\"join diverged\"); }\n    return 9;\n}\n",
            )],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "app"), 9);
}

#[test]
fn own_use_and_dep_use_coexist_per_file() {
    // the root own-imports `helper` from its `imp` module; the child
    // dep-imports a same-named `helper` from pkga — two files, two
    // live bindings, neither feeds the other
    let pkgs = vec![
        modpkg(
            "pkga",
            "pub fn helper() -> i32 { return 7; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "mod child;\nmod imp;\nuse imp::{ helper };\nuse child::{ go };\nentry fn main() -> i32 {\n    return helper() + go();\n}\n",
            vec![
                ("child", Vis::Pub, "use pkga::{ helper };\npub fn go() -> i32 { return helper(); }\n"),
                ("imp", Vis::Self_, "pub fn helper() -> i32 { return 10; }\n"),
            ],
        ),
    ];
    // the root's helper is imp's (10), the child's is pkga's (7)
    assert_eq!(run_main_pkgs(&pkgs, "app"), 17);
}

// =====================================================================
// validated-must-bind (plan10 phase 2): every `use` leaf that binds
// nothing in its own file errors AT THE USE LINE — the hard error lands
// where the `use` was written (the use statement's span, the importing
// file), never at some later call site. A private dep row's message
// names the `pub` fix; a `pub async fn`'s names the async gap (the one
// helper the phase-3 flip retunes); type leaves bind exactly as before.
// =====================================================================

#[test]
fn private_use_errors_at_use_line() {
    // pkga's `helper` is plain `fn` — the flat use imports a row the
    // surface never carried; the error is the use line's, spelling the
    // fix (the dep row exists, it just does not cross)
    let pkgs = vec![
        modpkg(
            "pkga",
            "pub fn dup(x: i32) -> i32 { return x + 1; }\nfn helper() -> i32 { return 9; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "use pkga::{ dup, helper };\nentry fn main() -> i32 { return dup(41); }\n",
            vec![],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "app");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`helper` is not exported") && d.contains("mark it `pub`")),
        "{diags:?}"
    );
    // the control: marking it `pub` binds and runs
    let ok = vec![
        modpkg(
            "pkga",
            "pub fn dup(x: i32) -> i32 { return x + 1; }\npub fn helper() -> i32 { return 9; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "use pkga::{ dup, helper };\nentry fn main() -> i32 { return dup(41) + helper(); }\n",
            vec![],
        ),
    ];
    assert_eq!(run_main_pkgs(&ok, "app"), 51);
}

#[test]
fn async_use_errors_at_use_line() {
    // the phase-3 flip: a plain `pub async fn` CROSSES now (the surface
    // row carries the real `is_async`, the exporter's start wrapper
    // rides `local`), so `fetch` binds and the world compiles beside
    // the ordinary `pub fn`. The GENERIC async fn refuses at the
    // EXPORTER'S DECLARATION now (the declaration-level refusal fires
    // call or no call — the old law kept the exporter silent and
    // apologized at the use line), so the world fails there and the
    // use line is never reached
    let ok = vec![
        modpkg(
            "pkga",
            "pub async fn fetch() -> nil { }\npub fn dup(x: i32) -> i32 { return x + 1; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "use pkga::{ fetch, dup };\nentry fn main() -> i32 { return dup(41); }\n",
            vec![],
        ),
    ];
    assert_eq!(run_main_pkgs(&ok, "app"), 42);
    // the generic shape: `grab<T>` refuses in the exporter's own unit —
    // the declaration-level refusal, at the declaration
    let gap = vec![
        modpkg(
            "pkga",
            "pub async fn grab<T>(v: T) -> T { return v; }\npub fn dup(x: i32) -> i32 { return x + 1; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "use pkga::{ grab, dup };\nentry fn main() -> i32 { return dup(41); }\n",
            vec![],
        ),
    ];
    let diags = compile_with_diags(&gap, "app");
    assert!(
        diags.iter().any(|d| {
            d.contains("generic async fns are not woven in this build")
                && d.contains("(v1: monomorphic async fns)")
        }),
        "{diags:?}"
    );
    // and a `pub` fn the dep does carry imports and runs beside it
    let ok = vec![
        modpkg(
            "pkga",
            "pub async fn fetch() -> nil { }\npub fn dup(x: i32) -> i32 { return x + 1; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "use pkga::{ dup };\nentry fn main() -> i32 { return dup(41); }\n",
            vec![],
        ),
    ];
    assert_eq!(run_main_pkgs(&ok, "app"), 42);
}

// =====================================================================
// `pub async fn` crosses package surfaces (plan10 phase 3): the
// exporter materializes the crossing eagerly — the woven body roots
// like every `pub fn`, the surface row carries the REAL `is_async`
// with the ANSWER ret (the host-row convention) and `local` naming the
// `#start@` wrapper — and the importing call site lowers as the
// ordinary cross-package Call into that wrapper, typed as the closed
// `Future<T>`.
// =====================================================================

#[test]
fn pub_async_crosses_package_surface() {
    // criterion 1, compile half: the anchor-free world compiles — the
    // importer's own `use` binds the async row (no ambient/anchor
    // fallback), the pub async export weaves eagerly owner-side, and
    // the importing call site compiles inside the importer's own woven
    // body (`await fetch(..)` — the crossed call through the exported
    // start wrapper)
    let pkgs = vec![
        modpkg(
            "kit",
            "pub async fn fetch(x: i32) -> i32 { return x + 1; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "use kit::{ fetch };\npub async fn go() -> i32 { return await fetch(20); }\nentry fn main() -> nil { }\n",
            vec![],
        ),
    ];
    assert_eq!(compile_with_diags(&pkgs, "app"), Vec::<String>::new());
    // criterion 1, per-file half: the phase-1/2 laws stay intact — a
    // use binds only its own file, so a child spelling `fetch` without
    // its own `use` misses at the call, naming the root's binding
    let per_file = vec![
        modpkg(
            "kit",
            "pub async fn fetch(x: i32) -> i32 { return x + 1; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "use kit::{ fetch };\nmod child;\nuse child::{ go };\nentry fn main() -> nil { }\n",
            vec![(
                "child",
                Vis::Pub,
                "pub async fn go() -> i32 { return await fetch(20); }\n",
            )],
        ),
    ];
    let diags = compile_with_diags(&per_file, "app");
    assert!(
        diags.iter().any(|d| d.contains(
            "`fetch` is bound by a `use` in the root module — write the `use` in this file"
        )),
        "{diags:?}"
    );
}

#[test]
fn type_leaf_still_binds() {
    // the control: a type leaf (a struct) binds and crosses exactly as
    // before — the must-bind law refuses only leaves nothing carries
    let pkgs = vec![
        modpkg(
            "pkga",
            "pub struct Pair { x: i32, y: i32 }\npub fn pair(v: i32) -> Pair { return Pair { x: v, y: v + 1 }; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "use pkga::{ Pair, pair };\nentry fn main() -> i32 { let p: Pair = pair(40); return p.y; }\n",
            vec![],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "app"), 41);
}

#[test]
fn anchor_no_longer_feeds_the_child() {
    // the root's `use pkga::{ dup }` binds (the anchor row — the same
    // head, a live binding); the CHILD's own use of the same head names
    // a row the surface never carried. The anchor does not feed the
    // child: the child's use line errors, in the child's file, and the
    // root's binding is not the child's.
    let pkgs = vec![
        modpkg(
            "pkga",
            "pub fn dup(x: i32) -> i32 { return x + 1; }\nfn helper() -> i32 { return 9; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "use pkga::{ dup };\nmod child;\nuse child::{ go };\nentry fn main() -> i32 { return dup(41) + go(); }\n",
            vec![(
                "child",
                Vis::Pub,
                "use pkga::{ helper };\npub fn go() -> i32 { return helper(); }\n",
            )],
        ),
    ];
    let mut program = rut_driver::Bundle::builder();
    for p in &pkgs {
        let heads: Vec<&str> = pkgs
            .iter()
            .map(|q| q.name())
            .filter(|s| *s != p.name())
            .collect();
        program = program.pkg(
            p.clone()
                .with_manifest(rut_driver::Manifest::lib(p.name(), &heads)),
        );
    }
    let c = rut_driver::Session::builder()
        .bundle(program.build())
        .entrypoint("app")
        .build()
        .compile()
        .expect("compile carries the diags");
    let hit = c
        .graph
        .diags
        .iter()
        .find(|d| d.msg.contains("`helper` is not exported") && d.msg.contains("mark it `pub`"))
        .expect("the child's use line errors");
    // the use statement's span: the CHILD file's, not the root's
    assert_eq!(
        hit.file.as_deref(),
        Some("app/child"),
        "{:?}",
        c.graph.diags
    );
}

// =====================================================================
// phase 1 — a call site never assumes a receiver (F19)
//
// A method reached through a receiver must spell `self` as its first
// parameter: a self-less method is a STATIC, addressed by its owner.
// A receiver call on one is a source diagnostic at the CALL — never a
// subtraction underflow (`params.len() - 1` is safe only under this
// gate).
// =====================================================================

/// A class whose impl declares `make` with no `self` — legal, and
/// addressable as `B::make()`.
const SELF_LESS_MAKE: &str = "class B { n: i32 }\nimpl B { fn make() -> i32 { return 1; } }\n";

#[test]
fn receiver_call_on_a_self_less_method_is_a_diagnostic() {
    let src = format!(
        "{SELF_LESS_MAKE}entry fn main() -> nil {{ let b = B {{ n: 0 }}; let _ = b.make(); }}\n"
    );
    let diags = compile_with_diags_spanned(&[modpkg("app", &src, vec![])], "app");
    assert_eq!(diags.len(), 1, "{diags:?}");
    let d = &diags[0];
    assert!(
        d.msg.contains("`make` takes no `self`")
            && d.msg.contains("`B::make`")
            && d.msg.contains("spell `self` as its first parameter"),
        "{diags:?}"
    );
    // the law's "at the call" half: the span sits inside `b.make()`
    assert_diag_at(&src, d, "b.make()");
}

#[test]
fn receiver_call_with_an_argument_still_names_the_static_spelling() {
    // the one-parameter method: `params.len() - 1` is 0 at base, so the
    // receiver call reports a MISLEADING arity ("0 params") instead of
    // the no-self reason — this pin holds the law's message
    let src = "class B { n: i32 }\nimpl B { fn make(x: i32) -> i32 { return x; } }\n\
               entry fn main() -> nil { let b = B { n: 0 }; let _ = b.make(1); }\n";
    let diags = compile_with_diags(&[modpkg("app", src, vec![])], "app");
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert!(
        diags[0].contains("`make` takes no `self`") && diags[0].contains("`B::make`"),
        "{diags:?}"
    );
}

#[test]
fn static_call_on_a_self_less_method_stays_clean() {
    // the green guard: the owner-addressed spelling is the method's
    // address — unchanged by the call-site gate
    let src = format!("{SELF_LESS_MAKE}entry fn main() -> nil {{ let _ = B::make(); }}\n");
    let diags = compile_with_diags(&[modpkg("app", &src, vec![])], "app");
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn a_never_called_self_less_declaration_stays_clean() {
    // the green guard: the declaration is legal whether or not a call
    // reaches it
    let src = format!("{SELF_LESS_MAKE}entry fn main() -> nil {{ }}\n");
    let diags = compile_with_diags(&[modpkg("app", &src, vec![])], "app");
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn cross_package_receiver_call_on_a_self_less_method_is_a_diagnostic() {
    // the SAME law on the used-type lane: `find_extern_inherent` matches
    // by NAME only, so a self-less method of a used class reaches the
    // extern receiver arm — a diagnostic at the call, never the arm's
    // assume-the-receiver assert
    let lib = "pub struct B { n: i32 }\nimpl B { pub fn make() -> i32 { return 1; } }\n";
    let app = "use lib::{ B };\n\
               entry fn main() -> nil { let b = B { n: 0 }; let _ = b.make(); }\n";
    let diags = compile_with_diags_spanned(
        &[modpkg("lib", lib, vec![]), modpkg("app", app, vec![])],
        "app",
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    let d = &diags[0];
    assert!(
        d.msg.contains("`make` takes no `self`") && d.msg.contains("`B::make`"),
        "{diags:?}"
    );
    assert_diag_at(app, d, "b.make()");
}

// =====================================================================
// the arity proof ahead of the index (F65)
//
// A plain arity typo on a used class's GENERIC method panicked the
// compiler: the extern mirror lane's inference loop indexed the
// method's parameter list by the call's argument index, and the arity
// proof sat AFTER the loop. The proof has one home, ahead of the
// consumption — the free and inline call lanes already sit in this
// shape.
// =====================================================================

#[test]
fn cross_package_arity_typo_on_a_used_generic_method_diagnoses_at_the_call() {
    // `pick<T>` takes (self, x: T, y: i32) — the call spells 3 args for
    // 2 params. At the pre-fix tree this panicked (`ptys0[2]` out of
    // bounds, exit 101) instead of diagnosing at the call. The used
    // class is a `pub struct` with an impl-block method — the same
    // surface shape the F19 receiver pins ride (a class refuses
    // instance literals, so the consumer's `B { n: 0 }` would never
    // reach the extern lane).
    let lib = "pub struct B { n: i32 }\n\
               impl B { pub fn pick<T>(self, x: T, y: i32) -> T { return x; } }\n";
    let app = "use lib::{ B };\n\
               entry fn main() -> nil { let b = B { n: 0 }; let _ = b.pick(1, 2, 3); }\n";
    let diags = compile_with_diags_spanned(
        &[modpkg("lib", lib, vec![]), modpkg("app", app, vec![])],
        "app",
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].msg, "call arity: 3 args for 2 params", "{diags:?}");
    assert_diag_at(app, &diags[0], "b.pick(1, 2, 3)");
}
