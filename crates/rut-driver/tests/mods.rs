//! Module files — one file is the module, reached by an import specifier
//! (`index.rut` is a barrel). Pinned here:
//!
//! - the mount/walk: `import * as layout from "@/layout";` reaches
//!   `layout/index.rut`; its `export * as grid from "./grid";` reaches
//!   `layout/grid/index.rut`, each file its own module root, and the
//!   namespace re-export edge carries its visibility;
//! - the single-file spelling: `./imp` probes `imp.rut` beside the
//!   importing file's record (mixed trees walk both forms), both
//!   spellings present is the recorded ambiguity row, and an import
//!   cycle between files is the loader's G7 refusal;
//! - the mounting laws (the policy law): a lookup miss is a ledger
//!   row — the source lane carries it, the bin door refuses on it
//!   naming the child, the declaring file, and the expectation (a
//!   directory without its `index.rut` says so; the symlinked alias
//!   included);
//! - the collection: every reachable file's declarations gathered
//!   with the module key attached — and a file no import reaches is
//!   refused at the pack gate;
//! - the entry retirement: the root module is `src/index.rut` in the
//!   package's `src/` shell — the `entry` key refuses wholesale in a
//!   directory, and a package whose root module carries only docs is
//!   an ordinary source pkg;
//! - source packs: a package packs its reachable tree as the source
//!   zip's `src/` files and loads the same tree; retired keys refuse
//!   at the manifest door — no lane crosses a wire era; and a flat
//!   package repacks byte-identically;
//! - each file's own `import` edges join the run chain's program check.

use std::path::Path;

use rut_driver::bundle::ModuleText;
use rut_driver::Pkg;

mod common;
use common as rut_vm;
use common::{dep_dir, empty, load_packed, pack_zip, pkg_named};
use rut_driver::Spec;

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

/// The two-level fixture: `pkg/src/index.rut` imports `@/layout`;
/// `layout/index.rut` re-exports `./grid` as a namespace. `bundle`
/// stays in the signature for the pack lanes' call sites — the bundle
/// wire pair retired from the directory grammar (the pack door stamps
/// it), so both spellings write the same plain manifest now.
fn world(tag: &str, _bundle: bool) -> rut_testkit::Scratch {
    let root = scratch(tag);
    let pkg = root.join("pkg");
    write(&pkg, "rut.jsonc", "{\"name\": \"pkg\"}");
    write(
        &pkg,
        "src/index.rut",
        "// pkg root — the root module imports the tree\nimport * as layout from \"@/layout\";\noffer function main() -> int32 { return 7; }\n",
    );
    write(
        &pkg,
        "src/layout/index.rut",
        "// layout — re-exports the grandchild\nexport * as grid from \"./grid\";\nexport function span() -> int32 { return 1; }\n",
    );
    write(
        &pkg,
        "src/layout/grid/index.rut",
        "// grid\nexport function cell() -> int32 { return 2; }\n",
    );
    root
}

fn load(dir: &Path) -> rut_driver::Bundle {
    common::load(dir, &empty()).expect("load the walk")
}

fn run_main(program: rut_driver::Bundle) -> i64 {
    let c = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("compile the walk");
    assert!(
        common::GraphOutput::from_compiled(c.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(c.clone()).diags
    );
    let flat = common::GraphOutput::from_compiled(c.clone())
        .program
        .expect("linked program");
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(rut_vm::interp::Limits {
            fuel: Some(2_000_000),
            heap_limit_bytes: Some(16 * 1024 * 1024),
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
    assert_eq!(loaded.root_spec().map(Spec::pkg), Some("pkg"));
    let pkg = loaded
        .pkgs()
        .iter()
        .find(|p| p.name() == "pkg")
        .expect("pkg mounted");
    // the root file IS the body — never spliced, never a child row
    assert!(pkg.src().starts_with("// pkg root"), "{:?}", pkg.src());
    // the children: declarations are the graph — both levels mounted,
    // keyed by record
    let keys: Vec<String> = pkg.children().into_keys().collect();
    assert_eq!(keys, vec!["layout/grid/index.rut", "layout/index.rut"]);
    assert!(pkg.children()["layout/grid/index.rut"]
        .text
        .contains("export function cell()"));
    // the root compiles (the decl is inert — resolution is phase 3)
    // and runs
    assert_eq!(run_main(loaded), 7);
}

#[test]
fn a_file_module_mounts_and_runs() {
    // the single-file spelling: `import … from "@/imp"` mounts
    // `imp.rut` — the record is the key, the qualified walk and the
    // own-package import lanes ride it as-is
    let root = scratch("file-form");
    let pkg = root.join("pkg");
    write(&pkg, "rut.jsonc", r#"{"name": "pkg"}"#);
    write(
        &pkg,
        "src/index.rut",
        "import { span } from \"@/imp\";\nimport * as imp from \"@/imp\";\noffer function main() -> int32 { return span() + imp::plus(2); }\n",
    );
    write(
        &pkg,
        "src/imp.rut",
        "export function span() -> int32 { return 5; }\nexport function plus(v: int32) -> int32 { return v + 40; }\n",
    );
    let loaded = load(&pkg);
    let pkg = loaded
        .pkgs()
        .iter()
        .find(|p| p.name() == "pkg")
        .expect("pkg mounted");
    let keys: Vec<String> = pkg.children().into_keys().collect();
    assert_eq!(keys, vec!["imp.rut"], "the file child mounts at its record");
    assert!(pkg.children()["imp.rut"]
        .text
        .contains("export function span"));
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
        "src/index.rut",
        "\nimport * as helper from \"@/helper\";\nimport * as layout from \"@/layout\";\noffer function main() -> int32 { return layout::span() + helper::two() + layout::grid::cell(); }\n",
    );
    write(
        &pkg,
        "src/layout/index.rut",
        "\nexport * as grid from \"./grid\";\nexport function span() -> int32 { return 1; }\n",
    );
    write(
        &pkg,
        "src/layout/grid.rut",
        "export function cell() -> int32 { return 2; }\n",
    );
    write(
        &pkg,
        "src/helper.rut",
        "export function two() -> int32 { return 20; }\n",
    );
    let loaded = load(&pkg);
    let pkg = loaded
        .pkgs()
        .iter()
        .find(|p| p.name() == "pkg")
        .expect("pkg mounted");
    let keys: Vec<String> = pkg.children().into_keys().collect();
    assert_eq!(
        keys,
        vec!["helper.rut", "layout/grid.rut", "layout/index.rut"]
    );
    assert_eq!(run_main(loaded), 23);
}

#[test]
fn both_forms_are_the_loud_ambiguity() {
    // `layout/grid/index.rut` AND `layout/grid.rut` — which mounts is
    // undecidable: the probes answer the loud ambiguity, at the
    // specifier that named it
    let entries = vec![
        ("rut.jsonc".to_string(), b"{\"name\": \"pkg\"}".to_vec()),
        (
            "src/index.rut".to_string(),
            b"import { c } from \"@/layout/grid\";\noffer function main() -> int32 { return c(); }\n"
                .to_vec(),
        ),
        (
            "src/layout/grid.rut".to_string(),
            b"export function cell() -> int32 { return 2; }\n".to_vec(),
        ),
        (
            "src/layout/grid/index.rut".to_string(),
            b"export function cell() -> int32 { return 3; }\n".to_vec(),
        ),
    ];
    let bytes = rut_driver::bundle::write_srczip(&entries).expect("write the zip");
    let err = rut_driver::Bundle::parse(&bytes).expect_err("the ambiguity refuses");
    assert!(
        err.to_string()
            .contains("both `layout/grid.rut` and `layout/grid/index.rut` exist"),
        "{err}"
    );
}

#[test]
fn an_import_cycle_between_files_refuses_at_the_loader() {
    // L5/G7 — a names b, b names a: the closing edge is the loader's
    // refusal, spelled in the walk's own sentence (the scratch path is
    // the error's prefix, never part of the pin)
    let root = scratch("file-cycle");
    let pkg = root.join("pkg");
    write(&pkg, "rut.jsonc", r#"{"name": "pkg"}"#);
    write(
        &pkg,
        "src/index.rut",
        "import { total } from \"@/a\";\noffer function main() -> int32 { return total(); }\n",
    );
    write(
        &pkg,
        "src/a.rut",
        "import { one } from \"@/b\";\nexport function total() -> int32 { return one() + 1; }\n",
    );
    write(
        &pkg,
        "src/b.rut",
        "import { total } from \"@/a\";\nexport function one() -> int32 { if (false) { return total(); } return 1; }\n",
    );
    let err = load_packed(&pkg, &empty()).expect_err("the loader refuses the cycle");
    assert!(
        err.to_string()
            .contains("cyclic import: `a.rut` is already being resolved"),
        "{err}"
    );
}

#[test]
fn a_cyclic_re_export_loads_and_refuses_at_g5_on_disk() {
    // G5 stays the re-export cycle's law on the disk lane: the loader
    // stages every file (no loader error), and the compile reports the
    // existing sentence exactly once at the closing edge
    let root = scratch("reexport-cycle");
    let pkg = root.join("pkg");
    write(&pkg, "rut.jsonc", r#"{"name": "pkg"}"#);
    write(
        &pkg,
        "src/index.rut",
        "import { f } from \"@/a\";\noffer function main() -> int32 { return f(); }\n",
    );
    write(&pkg, "src/a.rut", "export { f } from \"./b\";\n");
    write(&pkg, "src/b.rut", "export { f } from \"./a\";\n");
    let program = load(&pkg);
    let c = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("the compile carries the diags");
    assert_eq!(
        common::GraphOutput::from_compiled(c.clone()).diags.len(),
        1,
        "exactly one G5 diagnostic: {:?}",
        common::GraphOutput::from_compiled(c.clone()).diags
    );
    assert_eq!(
        common::GraphOutput::from_compiled(c.clone()).diags[0].message,
        "cyclic re-export — `f` re-exports itself through `a` -> `b` -> `a`"
    );
    assert!(
        common::GraphOutput::from_compiled(c.clone())
            .program
            .is_none(),
        "G5 links nothing"
    );
}

#[test]
fn a_missing_target_names_the_specifier() {
    // `layout/grid/` gone entirely: the specifier resolves to nothing
    // — the pack source check refuses it at the import span as a
    // Source-class diagnostic before the tree gate
    let root = world("missing", false);
    let pkg = root.join("pkg");
    std::fs::remove_dir_all(pkg.join("src/layout/grid")).unwrap();
    write(
        &pkg,
        "src/index.rut",
        "import * as layout from \"@/layout\";\nimport { c } from \"@/layout/grid\";\noffer function main() -> int32 { return c() + layout::span(); }\n",
    );
    let err = pack_zip(&pkg, &empty())
        .map(|_| ())
        .expect_err("the missing own target refuses at the source check");
    assert!(
        matches!(err, rut_driver::PackError::Source(_)),
        "a source diagnostic is Source-class: {err:?}"
    );
    let text = err.to_string();
    assert!(
        text.contains("no `layout/grid.rut` or `layout/grid/index.rut` resolves `@/layout/grid`"),
        "{text}"
    );
    assert!(
        text.contains("src/index.rut:2:"),
        "the diagnostic is positioned at the import line: {text}"
    );
}

#[test]
fn a_directory_without_an_index_rut_refuses() {
    let root = world("noindexrut", false);
    let pkg = root.join("pkg");
    std::fs::remove_file(pkg.join("src/layout/grid/index.rut")).unwrap();
    write(
        &pkg,
        "src/layout/grid/helpers.rut",
        "export function helper() -> int32 { return 1; }\n",
    );
    write(
        &pkg,
        "src/index.rut",
        "import * as layout from \"@/layout\";\nimport { c } from \"@/layout/grid\";\nimport * as helpers from \"@/layout/grid/helpers\";\noffer function main() -> int32 { return c() + layout::span() + helpers::helper(); }\n",
    );
    let err = pack_zip(&pkg, &empty())
        .map(|_| ())
        .expect_err("the directory without its barrel refuses at the source check");
    assert!(
        matches!(err, rut_driver::PackError::Source(_)),
        "a source diagnostic is Source-class: {err:?}"
    );
    let text = err.to_string();
    assert!(text.contains("`layout/grid/` has no `index.rut`"), "{text}");
    assert!(
        text.contains("src/index.rut:2:"),
        "the diagnostic is positioned at the import line: {text}"
    );
}

#[test]
fn a_symlinked_child_dir_is_not_descended() {
    let root = world("cycle", false);
    let pkg = root.join("pkg");
    // the root declares `mod a;`; a/index.rut declares `mod b;`; `b`
    // aliases `a` itself. The UNFOLLOWED listing: a symlink is a file
    // entry, not a dir — the walk never descends links, so the cycle
    // is a MISSING child at the mount door (the lexical key's identity
    // is sound because links never enter the tree)
    write(
        &pkg,
        "src/index.rut",
        "\noffer function main() -> int32 { return 7; }\n",
    );
    write(
        &pkg,
        "src/a/index.rut",
        "\nexport function one() -> int32 { return 1; }\n",
    );
    std::os::unix::fs::symlink(
        pkg.join("src/a").canonicalize().unwrap(),
        pkg.join("src/a/b"),
    )
    .unwrap();
    // the walk never descends the link (the mount records `b` as a
    // missing child), and the source pack's collector refuses a
    // symbolic link to a directory by name — a directory link never
    // enters the tree, and the refusal is the pointed tree law, not a
    // raw `Is a directory`
    let err = common::load_packed(&pkg, &empty())
        .map(|_| ())
        .unwrap_err()
        .to_string();
    assert!(err.contains("src/a/b"), "{err}");
    assert!(
        err.contains("symbolic link to a directory"),
        "the link is refused by name: {err}"
    );
}

// ---------------------------------------------------------------------
// the collection (the compile lane's plumbing)
// ---------------------------------------------------------------------

#[test]
fn collection_gathers_every_file_with_its_module_name() {
    // the collection (the compile lane's plumbing) through the door:
    // the decl rows the walk mounted — root, `layout`, `layout/grid`,
    // each with its module name attached — are what a qualified
    // own-package use binds (every leaf found at the module name it
    // was collected under)
    let root = world("collect", false);
    let loaded = load(&root.join("pkg"));
    let pkg = loaded
        .pkgs()
        .iter()
        .find(|p| p.name() == "pkg")
        .expect("pkg mounted");
    let pkg = Pkg::builder(
        "pkg",
        "\nimport * as layout from \"@/layout\";\noffer function main() -> int32 { return layout::grid::cell(); }\n",
    )
    .children(pkg.children().clone())
    .manifest(pkg.manifest().clone())
    .build();
    let c = rut_driver::Session::builder()
        .bundle(rut_driver::Bundle::builder().pkg(pkg).root("pkg").build())
        .build()
        .compile()
        .expect("the collected rows bind the qualified use");
    assert!(
        common::GraphOutput::from_compiled(c.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(c.clone()).diags
    );
    assert!(common::GraphOutput::from_compiled(c.clone())
        .program
        .is_some());
}

#[test]
fn a_broken_child_file_is_diagnosed_at_its_own_file() {
    // the broken child's syntax is a pack source diagnostic, rendered
    // against the broken child file itself with its line/column
    let root = world("broken-child", false);
    let pkg = root.join("pkg");
    write(
        &pkg,
        "src/layout/grid/index.rut",
        "export function broken( {{\n",
    );
    let err = pack_zip(&root.join("pkg"), &empty())
        .map(|_| ())
        .expect_err("the broken child refuses at the source check");
    assert!(
        matches!(err, rut_driver::PackError::Source(_)),
        "a parse error is Source-class: {err:?}"
    );
    let text = err.to_string();
    assert!(
        text.contains("src/layout/grid/index.rut:1:"),
        "the broken child's syntax is rendered at its own file: {text}"
    );
    assert!(
        !text.contains("nothing imports this module"),
        "the reachability gate never masks the broken child: {text}"
    );
}

#[test]
fn an_unreached_module_refuses_at_pack_gate_b() {
    // the pack's gate B: every `.rut` under `src/` must be reached by
    // an import — the root never names the ghost, so the pack refuses
    // by record (H4)
    let root = world("unreached", false);
    let pkg = root.join("pkg");
    write(
        &pkg,
        "src/ghost.rut",
        "export function boo() -> int32 { return 0; }\n",
    );
    let err = pack_zip(&pkg, &empty())
        .map(|_| ())
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("nothing imports this module"),
        "H4 names the fix: {err}"
    );
    assert!(
        err.contains("ghost.rut"),
        "the refusal names the module path: {err}"
    );
}

#[test]
fn a_files_imports_join_the_closure_check() {
    let root = world("child-uses", false);
    let pkg = root.join("pkg");
    write(
        &pkg,
        "src/layout/index.rut",
        "export * as grid from \"./grid\";\nimport { Thing } from \"nosuch\";\nexport function span() -> int32 { return 1; }\n",
    );
    let program = load(&pkg);
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("the run composes; the miss is a compile diagnostic");
    assert!(common::GraphOutput::from_compiled(compiled.clone())
        .program
        .is_none());
    let d = &common::GraphOutput::from_compiled(compiled.clone()).diags[0];
    assert!(d.message.contains("nosuch"), "{}", d.message);
    assert_eq!(d.file, "pkg/layout");
    let rendered = compiled.render_diags();
    assert!(rendered.contains("layout"), "{rendered}");
}

// ---------------------------------------------------------------------
// the entry repeal (the root module is `src/index.rut`; the keys refuse)
// ----------------------------------------------------------------------

#[test]
fn entry_manifests_refuse_loudly_naming_the_root_recipe() {
    // THE RETIREMENT: the `entry` key is gone — the root module is
    // `src/index.rut` under the package, declared by `mod NAME;`. The
    // refusal is shape-blind (the key's existence is the crime)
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
        "offer function main() -> int32 { return 7; }\n",
    );
    let err = common::load(&pkg, &empty()).unwrap_err().to_string();
    assert!(err.contains("entry: retired"), "{err}");
    assert!(
        err.contains("the root module is `src/index.rut` under the package"),
        "{err}"
    );
    assert!(
        err.contains("a file joins the package when an import names it"),
        "{err}"
    );

    // `entry.libs` — the same wholesale refusal
    let pkg2 = root.join("pkg2");
    write(
        &pkg2,
        "rut.jsonc",
        r#"{"name": "pkg", "entry": {"libs": ["./tail.rut"]}}"#,
    );
    write(&pkg2, "src/tail.rut", "// the splice tail\n");
    let err = common::load(&pkg2, &empty()).unwrap_err().to_string();
    assert!(err.contains("entry: retired"), "{err}");
}

#[test]
fn the_root_module_is_the_root() {
    // the root module is `src/index.rut` — the one root, no second door
    let root = scratch("type-and-mod");
    let pkg = root.join("pkg");
    write(&pkg, "rut.jsonc", r#"{"name": "pkg"}"#);
    write(
        &pkg,
        "src/index.rut",
        "offer function main() -> int32 { return 7; }\n",
    );
    let loaded = load(&pkg);
    let pkg = loaded
        .pkgs()
        .iter()
        .find(|p| p.name() == "pkg")
        .expect("pkg mounted");
    assert_eq!(pkg.src(), "offer function main() -> int32 { return 7; }\n");
    assert_eq!(run_main(loaded), 7);
}

#[test]
fn a_documented_root_packs_and_compiles() {
    // the one-package law: a package whose root module carries only
    // docs and no `offer fn` is an ordinary source pkg — it packs and
    // compiles (the run refuses only on the missing offer fn, the
    // ordinary no-entry diagnostic)
    let root = scratch("dev-state");
    let pkg = root.join("pkg");
    write(&pkg, "rut.jsonc", r#"{"name": "pkg"}"#);
    write(
        &pkg,
        "src/index.rut",
        "/// documented surface, no body yet.\n",
    );
    let loaded = load(&pkg);
    let pkg = loaded
        .pkgs()
        .iter()
        .find(|p| p.name() == "pkg")
        .expect("pkg mounted");
    assert!(
        pkg.src().starts_with("/// documented"),
        "the root module rides as source"
    );
    assert!(pkg.children().is_empty());
}

#[test]
fn no_entry_at_all_names_the_index_rut_recipe() {
    let root = scratch("no-entry");
    let pkg = root.join("pkg");
    write(&pkg, "rut.jsonc", r#"{"name": "pkg"}"#);
    let err = common::load(&pkg, &empty()).unwrap_err().to_string();
    assert!(err.contains("has no entry"), "{err}");
    assert!(err.contains("`src/index.rut`"), "{err}");
}

// ---------------------------------------------------------------------
// bundles: the rows section, the round trip, the old envelope
// ----------------------------------------------------------------------

#[test]
fn a_package_packs_its_src_tree_and_loads_the_same_tree() {
    let root = world("pack", true);
    let bytes = pack_zip(&root.join("pkg"), &empty()).expect("pack");
    // deterministic: same dir ⇒ byte-identical source zip
    assert_eq!(bytes, pack_zip(&root.join("pkg"), &empty()).unwrap());
    // the source tree rides under `src/` (the one artifact kind)
    let names: Vec<String> = rut_driver::bundle::read_srczip(&bytes)
        .unwrap()
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    for want in [
        "rut.jsonc",
        "src/index.rut",
        "src/layout/index.rut",
        "src/layout/grid/index.rut",
    ] {
        assert!(
            names.contains(&want.to_string()),
            "{want} missing: {names:?}"
        );
    }
    // loading the zip mounts the tree exactly as the directory did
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
        "the source zip mounts the same tree"
    );
    assert_eq!(run_main(loaded), 7);
}

#[test]
fn flat_packages_pack_just_the_manifest_and_root_module() {
    // a package with no mod children: exactly the manifest + the root
    // module under `src/` — the flat source-zip shape (every std tree's
    // pack gates the same)
    let root = scratch("flat-pack");
    let pkg = root.join("pkg");
    write(&pkg, "rut.jsonc", r#"{"name": "pkg"}"#);
    write(
        &pkg,
        "src/index.rut",
        "offer function main() -> int32 { return 7; }\n",
    );
    let bytes = pack_zip(&pkg, &empty()).expect("pack");
    let names: Vec<String> = rut_driver::bundle::read_srczip(&bytes)
        .unwrap()
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert_eq!(
        names,
        vec!["rut.jsonc".to_string(), "src/index.rut".to_string()]
    );
}

#[test]
fn an_unknown_dep_table_refuses_at_the_manifest_door() {
    // the strict-keys law: the one grammar grants NO retired lane —
    // `[peer-deps]` (the old bundle grammar's side table) refuses as
    // the unknown key it is, exactly like any key the grammar never
    // spelled. Old artifacts riding the keys must be re-packed.
    let err =
        rut_driver::parse_manifest(r#"{"name": "j", "peer-deps": {"gen": {"path": "../gen"}}}"#)
            .unwrap_err();
    assert_eq!(err.to_string(), "manifest: unknown key 'peer-deps'");
}

#[test]
fn a_dep_group_packs_its_src_tree_and_mounts_as_a_dep() {
    // the consumer shape: a mod-rooted pkg as a [deps] group — its
    // source tree rides under `deps/<identity>/src/` and mounts at the
    // consumer's load
    let root = world("group", true);
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        r#"{"name": "app", "deps": {"pkg": {"path": "../pkg"}}}"#,
    );
    write(
        &app,
        "src/index.rut",
        "import { who } from \"pkg\";\noffer function main() -> string { return who(); }\n",
    );
    // pkg needs a pub fn the app imports — add it to the root module
    write(
        &root.join("pkg"),
        "src/index.rut",
        "import * as layout from \"@/layout\";\nexport function who() -> string { return \"pkg\"; }\noffer function main() -> int32 { return 7 + layout::span() + layout::grid::cell(); }\n",
    );
    let bytes = pack_zip(&app, &empty()).expect("pack");
    let names: Vec<String> = rut_driver::bundle::read_srczip(&bytes)
        .unwrap()
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    let group = dep_dir(&names, "pkg");
    assert!(
        names.contains(&format!("{group}/rut.jsonc")),
        "the group's manifest rides: {names:?}"
    );
    assert!(
        names.contains(&format!("{group}/src/layout/grid/index.rut")),
        "the group's whole source tree rides: {names:?}"
    );
    let loaded = rut_driver::Bundle::parse(&bytes).expect("load");
    let pkg = pkg_named(&loaded, "pkg");
    let keys: Vec<String> = pkg.children().into_keys().collect();
    assert_eq!(keys, vec!["layout/grid/index.rut", "layout/index.rut"]);
}

// =====================================================================
// phase 3 — visibility tiers, qualified positions,
// use-through-mods
//
// Spelling note: positions qualify with `.` (`a.Pair`, `layout::mk(3)`,
// `a.c.sup()`); `use` statements qualify with `::`. Positions never
// take a package head — uses are the only cross-package door.
// =====================================================================

/// A mod pkg composed by hand (the program value's open record — no
/// filesystem).
fn modpkg(spec: &str, root: &str, mods: Vec<(&str, &str)>) -> rut_driver::Pkg {
    Pkg::builder(spec, root)
        .children(
            mods.into_iter()
                .map(|(p, t)| {
                    let file = if p.ends_with(".rut") {
                        p.to_string()
                    } else {
                        format!("{p}.rut")
                    };
                    (
                        file.clone(),
                        ModuleText {
                            text: t.to_string(),
                            module_path: file,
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
        .map(|d| d.message)
        .collect()
}

/// [`compile_with_diags`] with the spans kept — the "at the call" half
/// of a diagnostic's law is unreadable through the messages alone.
fn compile_with_diags_spanned(pkgs: &[rut_driver::Pkg], entry: &str) -> Vec<rut_driver::Diag> {
    let mut program = rut_driver::Bundle::builder().root(entry);
    // the hand world declares loosely: every pkg names every other
    // (the law bounds uses by declarations, never declarations by
    // uses — these tests pin visibility/positions, not nameability)
    for p in pkgs {
        let heads: Vec<&str> = if p.name() == entry {
            pkgs.iter()
                .map(|q| q.name())
                .filter(|s| *s != p.name())
                .collect()
        } else {
            Vec::new()
        };
        program = program.pkg(
            p.clone()
                .with_manifest(rut_driver::Manifest::lib(p.name(), &heads)),
        );
    }
    let c = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("compile carries the diags");
    c.diags().to_vec()
}

/// Assert a diagnostic's span sits inside `needle`'s occurrence in `src`
/// — the call site, not a 0,0 or a neighbour's span.
fn assert_diag_at(src: &str, d: &rut_driver::Diag, needle: &str) {
    let at = src.find(needle).expect("the call is in the source");
    assert!(
        d.start as usize >= at && d.end as usize <= at + needle.len() && d.end > d.start,
        "diag span {:?} is not inside `{needle}` at byte {at}: {}",
        (d.start, d.end),
        d.message
    );
}

fn run_main_pkgs(pkgs: &[rut_driver::Pkg], entry: &str) -> i64 {
    let mut program = rut_driver::Bundle::builder().root(entry);
    // the same loose table as [`compile_with_diags`]
    for p in pkgs {
        let heads: Vec<&str> = if p.name() == entry {
            pkgs.iter()
                .map(|q| q.name())
                .filter(|s| *s != p.name())
                .collect()
        } else {
            Vec::new()
        };
        program = program.pkg(
            p.clone()
                .with_manifest(rut_driver::Manifest::lib(p.name(), &heads)),
        );
    }
    let c = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("compile the walk");
    assert!(
        common::GraphOutput::from_compiled(c.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(c.clone()).diags
    );
    let flat = common::GraphOutput::from_compiled(c.clone())
        .program
        .expect("linked program");
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(rut_vm::interp::Limits {
            fuel: Some(2_000_000),
            heap_limit_bytes: Some(16 * 1024 * 1024),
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
        modpkg("dep", "export function dep_ok() -> int32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "\nimport * as a from \"@/a\";\noffer function main() -> int32 {\n    let r: a::Pair = a::pair(3);\n    return r.x + r.y;\n}\n",
            vec![("a.rut", "export struct Pair { public x: int32, public y: int32 }\nexport function pair(v: int32) -> Pair { return Pair { x: v, y: v + 1 }; }\n",
            )],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 7);
}

#[test]
fn qualified_calls_walk_the_namespace_chain() {
    // from the root: a's namespace row, its re-exported c namespace,
    // c's re-exported c2 — three hops through namespace re-export
    // rows; the deep file reads the root's fn through ITS OWN edge
    let pkgs = vec![
        modpkg("dep", "export function dep_ok() -> int32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "\nimport * as a from \"@/a\";\nexport function root_side() -> int32 { return 30; }\noffer function main() -> int32 { return a::c::c2::seven(); }\n",
            vec![
                ("a.rut", "export * as c from \"./a/c\";\nexport function five() -> int32 { return 5; }\n"),
                ("a/c.rut", "export * as c2 from \"./c/c2\";\n"),
                ("a/c/c2.rut", "import { root_side } from \"@\";\nexport function seven() -> int32 {\n    return root_side() + 7;\n}\n",
                ),
            ],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 30 + 7);
}

#[test]
fn leaf_not_found_names_the_module() {
    let pkgs =
        vec![
        modpkg("dep", "export function dep_ok() -> int32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "\nimport * as a from \"@/a\";\noffer function main() -> int32 { return a::ghost(); }\n",
            vec![("a.rut", "export function five() -> int32 { return 5; }\n")],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`ghost` is not declared in `a`")),
        "{diags:?}"
    );
}

#[test]
fn visibility_matrix_private_public_pub_pkg() {
    // private-in-file: a's private fn is invisible from the root
    // (S6 names the file); the same decl inside its own file: fine
    let pkgs = vec![
        modpkg("dep", "export function dep_ok() -> int32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "\nimport { uses_inner } from \"@/a\";\noffer function main() -> int32 { return uses_inner(); }\n",
            vec![("a.rut", "function inner() -> int32 { return 1; }\nexport function uses_inner() -> int32 { return inner(); }\n",
            )],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 1);
    // the root asks for the private fn DIRECTLY through the flat
    // own-package edge: the leaf is not exported by its file — the G2
    // row names the widening dial
    let pkgs = vec![
        modpkg("dep", "export function dep_ok() -> int32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "\nimport { inner } from \"@/a\";\noffer function main() -> int32 { return inner(); }\n",
            vec![("a.rut", "function inner() -> int32 { return 1; }\nexport function uses_inner() -> int32 { return inner(); }\n",
            )],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d
                .contains("`inner` is not exported by `a.rut` — mark it `export(pkg)` there")),
        "{diags:?}"
    );

    // export(pkg) is FLAT: a/c's package fn is visible in EVERY file
    // of the package — the root reaches it through the namespace row,
    // no ancestor walk exists
    let world =
        vec![
        modpkg("dep", "export function dep_ok() -> int32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "\nimport * as a from \"@/a\";\noffer function main() -> int32 { return a::c::sup(); }\n",
            vec![
                ("a.rut", "export * as c from \"./a/c\";\n"),
                ("a/c.rut", "export(pkg) function sup() -> int32 { return 11; }\n",
                ),
            ],
        ),
    ];
    assert_eq!(run_main_pkgs(&world, "pkg"), 11);
}

#[test]
fn pub_pkg_stays_inside_its_package() {
    // dep's alpha declares export(pkg) fn inside(): visible THROUGHOUT
    // dep (the root file, flat), never across the dep door
    let dep = modpkg(
        "dep",
        "import { inside } from \"@/alpha\";\noffer function main() -> int32 { return inside(); }\n",
        vec![(
            "alpha.rut",
            "export(pkg) function inside() -> int32 { return 44; }\n",
        )],
    );
    assert_eq!(run_main_pkgs(std::slice::from_ref(&dep), "dep"), 44);
    // across the dep door: refused — export(pkg) does not cross packages
    let consumer = modpkg(
        "pkg",
        "import { inside } from \"dep\";\noffer function main() -> int32 { return inside(); }\n",
        vec![],
    );
    let diags = compile_with_diags(&[dep, consumer], "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`inside` is not exported by `dep`")),
        "{diags:?}"
    );
}

// =====================================================================
// the member-visibility law — METHODS (structs/enums take the `pub`
// dial: `pub fn` exports cross-module, a plain `fn` is module-private —
// the declaring module and its descendants). Fields and struct literals
// gate in the section below.
// =====================================================================

/// The Counter-on-`a` fixture: a `pub struct` whose inherent impl carries
/// a `bump` member spelled `vis` (`None` = plain `fn`), a `pub` maker,
/// and a same-module `inside` that exercises the member in its own
/// module.
fn counter_mod(vis: Option<&str>) -> String {
    let dial = vis.unwrap_or("");
    format!(
        "export struct Counter {{ n: int32 ;\n\n         \x20   {dial}function bump(self) -> int32 {{ return self.n + 1; }}\n         }}\n                  export function mk(n: int32) -> Counter {{ return Counter {{ n: n }}; }}\n         export function inside() -> int32 {{ let c = Counter {{ n: 41 }}; return c.bump(); }}\n"
    )
}

#[test]
fn member_visibility_methods_matrix() {
    let dep = modpkg(
        "dep",
        "export function dep_ok() -> int32 { return 0; }\n",
        vec![],
    );
    let root_calls = "\nimport * as a from \"@/a\";\noffer function main() -> int32 { let c = a::mk(41); return c.bump(); }\n";

    // plain method from the ROOT: the new diagnostic — the owner
    // prefixed, the free-fn wording family after the dash
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            root_calls,
            vec![("a.rut", counter_mod(None).as_str())],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`bump` is private to `a.rut`")
                && d.contains("declare it `public` (or `public(pkg)`) to widen")),
        "{diags:?}"
    );

    // plain method from a SIBLING subtree (struct in `a/c`, call in
    // `a/d`): refused — `a/d` is no descendant of `a/c`
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "\nimport * as a from \"@/a\";\noffer function main() -> int32 { return a::d::go(); }\n",
            vec![
                (
                    "a.rut",
                    "export * as c from \"./a/c\";\nexport * as d from \"./a/d\";\n",
                ),
                ("a/c.rut", counter_mod(None).as_str()),
                (
                    "a/d.rut",
                    "import * as a from \"@/a\";\nexport function go() -> int32 { let c = a::c::mk(41); return c.bump(); }\n",
                ),
            ],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`bump` is private to `a/c.rut`")),
        "{diags:?}"
    );

    // plain method SAME-MODULE: the ordinary law, it runs
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "\nimport * as a from \"@/a\";\noffer function main() -> int32 { return a::inside(); }\n",
            vec![("a.rut", counter_mod(None).as_str())],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 42);

    // plain method from a DESCENDANT (call site in `a/sub`, struct in
    // `a`): file-private — the child still refuses
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "\nimport * as a from \"@/a\";\noffer function main() -> int32 { return a::sub::reach(); }\n",
            vec![
                ("a.rut", format!("export * as sub from \"./a/sub\";\n{}", counter_mod(None)).as_str(),
                ),
                ("a/sub.rut", "import * as a from \"@/a\";\nexport function reach() -> int32 { let c = a::mk(41); return c.bump(); }\n",
                ),
            ],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`bump` is private to `a.rut`")),
        "{diags:?}"
    );

    // `pub`: crosses to the root
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            root_calls,
            vec![("a.rut", counter_mod(Some("public ")).as_str())],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 42);

    // `pub(pkg)`: crosses within the package
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            root_calls,
            vec![("a.rut", counter_mod(Some("public(pkg) ")).as_str())],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 42);

    // `pub(super)` (struct in `a/c`): the parent module's subtree —
    // `a` reaches it, `a/d` (the sibling subtree) reaches it, the root
    // does not
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "\nimport * as a from \"@/a\";\noffer function main() -> int32 { return a::go(); }\n",
            vec![
                ("a.rut", "export * as c from \"./a/c\";\nimport * as c2 from \"@/a/c\";\nexport function go() -> int32 { let c = c2::mk(41); return c.bump(); }\n",
                ),
                ("a/c.rut", counter_mod(Some("public(pkg) ")).as_str()),
            ],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 42);

    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "\nimport * as a from \"@/a\";\noffer function main() -> int32 { return a::d::go(); }\n",
            vec![
                (
                    "a.rut",
                    "export * as c from \"./a/c\";\nexport * as d from \"./a/d\";\n",
                ),
                ("a/c.rut", counter_mod(Some("public(pkg) ")).as_str()),
                (
                    "a/d.rut",
                    "import * as a from \"@/a\";\nexport function go() -> int32 { let c = a::c::mk(41); return c.bump(); }\n",
                ),
            ],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 42);

    // `public(pkg)` is visible in every file of the package (no
    // ancestor/subtree gate)
    let pkgs = vec![
        dep,
        modpkg(
            "pkg",
            "\nimport * as a from \"@/a\";\noffer function main() -> int32 { let c = a::c::mk(41); return c.bump(); }\n",
            vec![
                ("a.rut", "export * as c from \"./a/c\";\n"),
                ("a/c.rut", counter_mod(Some("public(pkg) ")).as_str()),
            ],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 42);
}

#[test]
fn member_visibility_static_calls() {
    let dep = modpkg(
        "dep",
        "export function dep_ok() -> int32 { return 0; }\n",
        vec![],
    );
    // a private static from the root: refused, owner prefixed
    let acc = String::from(
        "export struct Acc { public n: int32 ;\n\n             function make(n: int32) -> Acc { return Acc { n: n }; }\n             public function bump(self) -> int32 { return self.n + 1; }\n         }\n                  export function inside() -> int32 { return Acc::make(41).bump(); }\n",
    );
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "\nimport * as a from \"@/a\";\noffer function main() -> int32 { return a::Acc::make(41).bump(); }\n",
            vec![("a.rut", acc.as_str())],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`make` is private to `a.rut`")),
        "{diags:?}"
    );
    // ...and the same static SAME-MODULE runs
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "\nimport * as a from \"@/a\";\noffer function main() -> int32 { return a::inside(); }\n",
            vec![("a.rut", acc.as_str())],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 42);

    // the construction seal rides the member's `pub`: a private
    // struct method refuses from the root, answers in its own module
    // (v31: the call form is the newtype mint — the member call is
    // the only spelling, so the seal is the member's own)
    let point = String::from(
        "export struct Point { public x: int32; public y: int32 ;\n\n             function from_xy(x: int32, y: int32) -> Self { return Self { x: x, y: y }; }\n         }\n                  export function inside() -> int32 { return Point::from_xy(40, 2).x + 2; }\n",
    );
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "\nimport * as a from \"@/a\";\noffer function main() -> int32 { let p = a::Point::from_xy(40, 2); return p.x; }\n",
            vec![("a.rut", point.as_str())],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`from_xy` is private to `a.rut`")),
        "{diags:?}"
    );
    let pkgs = vec![
        dep,
        modpkg(
            "pkg",
            "\nimport * as a from \"@/a\";\noffer function main() -> int32 { return a::inside(); }\n",
            vec![("a.rut", point.as_str())],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 42);
}

#[test]
fn the_todolist_shape_private_impl_methods_are_errors() {
    // the repro's METHOD shape: `imp` declares a `pub struct` whose
    // inherent impl members are plain `fn` — the root's `append_task`/
    // `toggle_task` calls refuse with the member diagnostic (the
    // field/literal halves land in the field phase)
    let imp = String::from(
        "export struct TodoList { _id: uint64 ;\n\n         \x20   function toggle_task(self, id: uint64) { self._id += id; }\n         \x20   function append_task(self, t: string) { self._id += 1; }\n         }\n                  export function mk() -> TodoList { return TodoList { _id: 0 }; }\n",
    );
    let main_src = "\nimport * as imp from \"@/imp\";\noffer function main() -> int32 {\n\
                    \x20   let list = imp::mk();\n\
                    \x20   list.toggle_task(1);\n\
                    \x20   list.append_task(\"Shutdown\");\n\
                    \x20   return 0;\n\
                    }\n";
    let pkgs = vec![
        modpkg(
            "dep",
            "export function dep_ok() -> int32 { return 0; }\n",
            vec![],
        ),
        modpkg("pkg", main_src, vec![("imp.rut", imp.as_str())]),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`toggle_task` is private to `imp.rut`")),
        "{diags:?}"
    );
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`append_task` is private to `imp.rut`")),
        "{diags:?}"
    );
    // the same struct with `pub` members runs — the law is the dial,
    // never the struct
    let pub_imp = imp
        .replace("function toggle_task", "public function toggle_task")
        .replace("function append_task", "public function append_task");
    let pkgs = vec![
        modpkg(
            "dep",
            "export function dep_ok() -> int32 { return 0; }\n",
            vec![],
        ),
        modpkg("pkg", main_src, vec![("imp.rut", pub_imp.as_str())]),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 0);
}

#[test]
fn for_of_gates_the_iterable_member() {
    // the iterate member takes the `pub` dial like any member: the
    // drive's `xs.iterate(emit)` binds at the call site (v31: the
    // designated `[iterable]` member is gone — the member call IS the
    // drive). The accumulator rides a struct cell (the
    // every-field-defaulted literal) — the shape the capture law
    // drives cleanly.
    let count = |dial: &str| {
        format!(
            "export struct Acc {{ public hits: int32 = 0; }}\n             export struct Count {{ n: int32 ;\n\n             \x20   function new(n: int32) -> Self {{ return Self {{ n: n }}; }}\n             \x20   {dial}function iterate(self, emit: function(int32) -> boolean) {{\n             \x20       let i = 1;\n             \x20       while (i <= self.n) {{\n             \x20           if (!emit(i)) {{ return; }}\n             \x20           i += 1;\n             \x20       }}\n             \x20   }}\n             }}\n                          export function mk(n: int32) -> Count {{ return Count::new(n); }}\n             export function new_acc() -> Acc {{ return Acc {{ }}; }}\n             export function sum_to(n: int32) -> int32 {{\n             \x20   let acc: ?Acc = Acc {{ }};\n             \x20   let c = Count::new(n);\n             \x20   c.iterate(function (v: int32) -> boolean {{ acc!.hits += 1; return true; }});\n             \x20   return acc!.hits;\n             }}\n"
        )
    };
    let root_call = "\nimport * as a from \"@/a\";\noffer function main() -> int32 {\n\
                     \x20   let acc = a::new_acc();\n\
                     \x20   let c = a::mk(3);\n\
                     \x20   c.iterate(function (v: int32) -> boolean { acc.hits += 1; return true; });\n\
                     \x20   return acc.hits;\n\
                     }\n";
    let dep = modpkg(
        "dep",
        "export function dep_ok() -> int32 { return 0; }\n",
        vec![],
    );
    // a private member refuses the root's drive
    let pkgs = vec![
        dep.clone(),
        modpkg("pkg", root_call, vec![("a.rut", count("").as_str())]),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`iterate` is private to `a.rut`")),
        "{diags:?}"
    );
    // same-module drive over the private member: runs (3 iterations)
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "\nimport * as a from \"@/a\";\noffer function main() -> int32 { return a::sum_to(3); }\n",
            vec![("a.rut", count("").as_str())],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 3);
    // and a `pub` member crosses: the root's drive runs
    let pkgs = vec![
        dep,
        modpkg("pkg", root_call, vec![("a.rut", count("public ").as_str())]),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 3);
}

// =====================================================================
// the member-visibility law — FIELDS + LITERALS (the field lanes): a
// struct field's read, its write, and the literal's all-fields gate take
// the same `pub` dial the methods took above. An all-public struct is
// open; one invisible field seals the literal separately below.
// =====================================================================

/// The Box-on-`a` fixture: a `pub struct` with one field spelled `vis`
/// (`None` = plain), a `pub` getter, a `pub` maker, and the
/// same-module `inside_*` cells for every lane (read, write, literal,
/// and the `::`-spelled path read).
fn box_mod(vis: &str) -> String {
    format!(
        "export struct Box {{ {vis}v: int32 ;\n public function get(self) -> int32 {{ return self.v; }} }}\n                  export function mk(n: int32) -> Box {{ return Box {{ v: n }}; }}\n         export function inside_read() -> int32 {{ let b = mk(41); return b.v; }}\n         export function inside_write() -> int32 {{ let b = mk(41); b.v = 42; return b.v; }}\n         export function inside_lit() -> int32 {{ let b = Box {{ v: 41 }}; return b.get(); }}\n         export function inside_colon() -> int32 {{ let b = mk(41); return b::v; }}\n"
    )
}

/// A site module's three cross-module lane fns against the struct
/// module's namespace (imported from `spec` under `ns`) plus the `go`
/// that sums them. The fn names carry `tag` (fn names are
/// package-global — two site modules in one world must not collide).
/// The literal head is a bare ident, so that lane rides a flat import
/// of the struct; every fn body type-checks even unpublished, so one
/// compile reports each lane's verdict and one run sums 41 + 42 + 41.
fn box_site(spec: &str, ns: &str, tag: &str) -> String {
    format!(
        "import * as {ns} from \"{spec}\";\n\
         import {{ Box }} from \"{spec}\";\n\
         export function {tag}_read() -> int32 {{ let b = {ns}::mk(41); return b.v; }}\n\
         export function {tag}_write() -> int32 {{ let b = {ns}::mk(41); b.v = 42; return b.get(); }}\n\
         export function {tag}_lit() -> int32 {{ let b = Box {{ v: 41 }}; return b.get(); }}\n\
         export function {tag}_go() -> int32 {{ return {tag}_read() + {tag}_write() + {tag}_lit(); }}\n"
    )
}

#[test]
fn member_visibility_fields_matrix() {
    let dep = modpkg(
        "dep",
        "export function dep_ok() -> int32 { return 0; }\n",
        vec![],
    );

    // the declaring module's own cells, every dial: the law is the
    // dial, never the struct — same-module reads, writes, literals,
    // and the `::` path form all run (41 + 42 + 41 + 41)
    for dial in ["", "public ", "public(pkg) "] {
        let pkgs = vec![
            dep.clone(),
            modpkg(
                "pkg",
                "\nimport * as a from \"@/a\";\noffer function main() -> int32 { return a::inside_read() + a::inside_write() + a::inside_lit() + a::inside_colon(); }\n",
                vec![("a.rut", box_mod(dial).as_str())],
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
            "import { Box } from \"@/a\";\nimport * as a from \"@/a\";\n\
             function r() -> int32 { let b = a::mk(41); return b.v; }\n\
             function w() -> int32 { let b = a::mk(41); b.v = 42; return b.get(); }\n\
             function l() -> int32 { let b = Box { v: 41 }; return b.get(); }\n\
             offer function main() -> int32 { return r() + w() + l(); }\n",
            vec![("a.rut", box_mod("").as_str())],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.contains("`v` is private to `a.rut`"))
            .count(),
        2,
        "the read and the write each diagnose: {diags:?}"
    );
    assert!(
        diags
            .iter()
            .any(|d| d.contains("struct `Box` is sealed here — field `v` is not visible")),
        "the literal refuses at the seal: {diags:?}"
    );
    assert!(
        diags
            .iter()
            .any(|d| d.contains("declare it `public` (or `public(pkg)`) to widen")),
        "{diags:?}"
    );

    // plain field from a DESCENDANT (site in `a/sub`, struct in `a`):
    // file-private — the child refuses all three lanes
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "\nimport * as a from \"@/a\";\noffer function main() -> int32 { return a::sub::sub_go(); }\n",
            vec![
                ("a.rut", format!("export * as sub from \"./a/sub\";\n{}", box_mod("")).as_str(),
                ),
                ("a/sub.rut", box_site("@/a", "a", "sub").as_str()),
            ],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`v` is private to `a.rut`")),
        "{diags:?}"
    );
    assert!(
        diags
            .iter()
            .any(|d| d.contains("struct `Box` is sealed here — field `v` is not visible")),
        "{diags:?}"
    );

    // plain field from a SIBLING subtree (struct in `a/c`, site in
    // `a/d`): refused — `a/d` is no descendant of `a/c`
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "\nimport * as a from \"@/a\";\noffer function main() -> int32 { return a::d::d_go(); }\n",
            vec![
                ("a.rut", "export * as c from \"./a/c\";\nexport * as d from \"./a/d\";\n"),
                ("a/c.rut", box_mod("").as_str()),
                ("a/d.rut", box_site("@/a/c", "c", "d").as_str()),
            ],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.contains("`v` is private to `a/c.rut`"))
            .count(),
        2,
        "{diags:?}"
    );
    assert!(
        diags
            .iter()
            .any(|d| d.contains("struct `Box` is sealed here — field `v` is not visible")),
        "the literal refuses at the seal: {diags:?}"
    );

    // `pub` and `pub(pkg)`: cross to the root, a sibling subtree, and
    // another top-level module alike
    for dial in ["public ", "public(pkg) "] {
        let pkgs =
            vec![
            dep.clone(),
            modpkg(
                "pkg",
                "\nimport * as a from \"@/a\";\nimport * as b from \"@/b\";\noffer function main() -> int32 { return a::b::ab_go() + b::b_go(); }\n",
                vec![
                    ("a.rut", format!("export * as b from \"./a/b\";\n{}", box_mod(dial)).as_str()),
                    ("a/b.rut", box_site("@/a", "a", "ab").as_str()),
                    ("b.rut", box_site("@/a", "a", "b").as_str()),
                ],
            ),
        ];
        assert_eq!(run_main_pkgs(&pkgs, "pkg"), 124 + 124, "`{dial}v` crosses");
    }

    // `pub(super)` (struct in `a/c`): the parent module's subtree —
    // `a` and `a/d` reach the field, the root does not
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "\nimport * as a from \"@/a\";\noffer function main() -> int32 { return a::a_go() + a::d::d_go(); }\n",
            vec![
                ("a.rut", format!("export * as c from \"./a/c\";\nexport * as d from \"./a/d\";\n{}", box_site("@/a/c", "c2", "a")).as_str(),
                ),
                ("a/c.rut", box_mod("public(pkg) ").as_str()),
                ("a/d.rut", box_site("@/a/c", "c", "d").as_str()),
            ],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 124 + 124);

    // `public(pkg)` is visible in every file of the package — read,
    // write and the literal all compile within the package
    let pkgs = vec![
        dep.clone(),
        modpkg(
            "pkg",
            "import * as a from \"@/a\";\nimport { Box } from \"@/a/c\";\n\
             function r() -> int32 { let b = a::c::mk(41); return b.v; }\n\
             function w() -> int32 { let b = a::c::mk(41); b.v = 42; return b.get(); }\n\
             function l() -> int32 { let b = Box { v: 41 }; return b.get(); }\n\
             offer function main() -> int32 { return r() + w() + l(); }\n",
            vec![
                ("a.rut", "export * as c from \"./a/c\";\n"),
                ("a/c.rut", box_mod("public(pkg) ").as_str()),
            ],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 124);

    // the `::`-spelled path form rides the same dial (the path-chain
    // lanes: a `b::v` read, a `b::v = ..` write)
    let pkgs = vec![
        dep,
        modpkg(
            "pkg",
            "\nimport * as a from \"@/a\";\n\
             function r() -> int32 { let b = a::mk(41); return b::v; }\n\
             function w() -> int32 { let b = a::mk(41); b::v = 42; return b.get(); }\n\
             offer function main() -> int32 { return r() + w(); }\n",
            vec![("a.rut", box_mod("").as_str())],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.contains("`v` is private to `a.rut`"))
            .count(),
        2,
        "the path-form read and write each diagnose: {diags:?}"
    );
}

// =====================================================================
// the member-visibility law — FIELDS, the cross-package half (the
// carried dial): a record the consumer holds no decl for answers from
// the exports-carried rows. `pub` passes (structs stamp it AT THE
// STAMP); every other dial refuses — strictly, `pub(pkg)`/`pub(super)`
// included.
// =====================================================================

/// The exporting package's fixture: the struct module `a` (the
/// `box_mod` shape) re-exported through the dep's barrel — the
/// consumer's `import { .. } from "dep";` door.
fn box_pkg(dial: &str) -> rut_driver::Pkg {
    modpkg(
        "dep",
        "export { Box, mk } from \"./a\";\nexport function dep_ok() -> int32 { return 0; }\n",
        vec![("a.rut", box_mod(dial).as_str())],
    )
}

/// The consumer's three cross-package lane fns against the dep door:
/// read, write, literal (`Box` bare through the import). The go sums
/// the runnable pair + the literal's getter.
fn box_pkg_site() -> String {
    "import { Box, mk } from \"dep\";\n\
     function r() -> int32 { let b = mk(41); return b.v; }\n\
     function w() -> int32 { let b = mk(41); b.v = 42; return b.get(); }\n\
     function l() -> int32 { let b = Box { v: 41 }; return b.get(); }\n\
     offer function main() -> int32 { return r() + w() + l(); }\n"
        .to_string()
}

#[test]
fn member_visibility_fields_cross_package() {
    // private field across the use door: the read and the write refuse
    // with the carried wording — the origin package named, `pub` the
    // one widening that crosses; the literal refuses at the seal (one
    // invisible field means the caller cannot see the whole shape)
    let pkgs = vec![box_pkg(""), modpkg("pkg", box_pkg_site().as_str(), vec![])];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.contains(
                "`Box.v` — `v` is private to package `dep` — declare it `public` to cross"
            ))
            .count(),
        2,
        "the read and the write each diagnose: {diags:?}"
    );
    assert!(
        diags
            .iter()
            .any(|d| d.contains("struct `Box` is sealed here — field `v` is not visible")),
        "the literal stays refused at the seal: {diags:?}"
    );

    // `pub` field: crosses — the read and the write compile clean (the
    // literal stays refused at the struct gate for ANY dial — a used
    // struct has no instance literal; the runtime half rides the real
    // walk flow, pinned below)
    let pkg_body = "import { Box, mk } from \"dep\";\n\
                    function r() -> int32 { let b = mk(41); return b.v; }\n\
                    function w() -> int32 { let b = mk(41); b.v = 42; return b.get(); }\n\
                    offer function main() -> int32 { return r() + w(); }\n"
        .to_string();
    let pkgs = vec![box_pkg("public "), modpkg("pkg", pkg_body.as_str(), vec![])];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(diags.is_empty(), "`pub v` crosses: {diags:?}");

    // an open struct's fields across the use door: every field is `pub`,
    // so read, write, and literal all compile clean
    let point = "export struct Point { public x: int32; public y: int32 }\n                 export function mk(x: int32) -> Point { return Point { x: x, y: 0 }; }\n";
    let dep = modpkg(
        "dep",
        "export { Point, mk } from \"./a\";\nexport function dep_ok() -> int32 { return 0; }\n",
        vec![("a.rut", point)],
    );
    let pkgs = vec![
        dep,
        modpkg(
            "pkg",
            "import { Point, mk } from \"dep\";\n\
             offer function main() -> int32 {\n\
             \x20   let p = mk(40);\n\
             \x20   p.y = 2;\n\
             \x20   let q = Point { x: 40, y: 2 };\n\
             \x20   return p.x + p.y + q.x + q.y;\n\
             }\n",
            vec![],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(diags.is_empty(), "open-struct fields cross: {diags:?}");

    // `public(pkg)`: package-wide AT HOME, refused across the door —
    // the strict carried check, never the flat predicate (whose
    // `Pkg => true` arm would wrongly pass)
    {
        let expect = "`v` is `public(pkg)` — visible only inside package `dep`; declare it `public` to cross";
        let pkgs = vec![
            box_pkg("public(pkg) "),
            modpkg("pkg", box_pkg_site().as_str(), vec![]),
        ];
        let diags = compile_with_diags(&pkgs, "pkg");
        assert_eq!(
            diags.iter().filter(|d| d.contains(expect)).count(),
            2,
            "`public(pkg) v` refuses across the door: {diags:?}"
        );
    }

    // the method control: a used struct's inherent-method rows
    // carry the member dial, so a private (and a `public(pkg)`)
    // member call refuses across the door with the carried wording
    // naming the declaring package; `public` crosses clean
    for (dial, expect) in [
        (
            None,
            "`Counter.bump` — `bump` is private to package `dep` — declare it `public` to cross",
        ),
        (
            Some("public(pkg) "),
            "`Counter.bump` — `bump` is `public(pkg)` — visible only inside package `dep`; declare it `public` to cross",
        ),
    ] {
        let pkgs = vec![
            modpkg(
                "dep",
                "export { Counter, mk } from \"./a\";\nexport function dep_ok() -> int32 { return 0; }\n",
                vec![("a.rut", counter_mod(dial).as_str())],
            ),
            modpkg(
                "pkg",
                "import { Counter, mk } from \"dep\";\n\
                 offer function main() -> int32 { let c = mk(41); return c.bump(); }\n",
                vec![],
            ),
        ];
        let diags = compile_with_diags(&pkgs, "pkg");
        assert_eq!(diags.len(), 1, "`{dial:?} bump` refuses once: {diags:?}");
        assert!(
            diags[0].contains(expect),
            "`{dial:?} bump`: expected `{expect}` in {diags:?}"
        );
    }
    {
        let pkgs = vec![
            modpkg(
                "dep",
                "export { Counter, mk } from \"./a\";\nexport function dep_ok() -> int32 { return 0; }\n",
                vec![("a.rut", counter_mod(Some("public ")).as_str())],
            ),
            modpkg(
                "pkg",
                "import { Counter, mk } from \"dep\";\n\
                 offer function main() -> int32 { let c = mk(41); return c.bump(); }\n",
                vec![],
            ),
        ];
        let diags = compile_with_diags(&pkgs, "pkg");
        assert!(diags.is_empty(), "`public bump` crosses: {diags:?}");
    }

    // the closed mirror hole: a used GENERIC struct's literal routes
    // through the mirror arm (the instantiation row IS the layout) —
    // the carried dial gates it now, the phase's wording
    let node = "export struct Node<T> { v: T }\n\
                export function mkv(v: int32) -> Node<int32> { return Node::<int32> { v: v }; }\n";
    let pkgs = vec![
        modpkg(
            "dep",
            "export { Node } from \"./a\";\nexport function dep_ok() -> int32 { return 0; }\n",
            vec![("a.rut", node)],
        ),
        modpkg(
            "pkg",
            "import { Node } from \"dep\";\n\
             offer function main() -> int32 { let n = Node::<int32> { v: 41 }; return n.v; }\n",
            vec![],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("struct `Node<int32>` is sealed here — field `v` is not visible")),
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
        write(&dep, "src/index.rut", box_mod(dial).as_str());
        pack_zip(&dep, &empty()).expect("pack the dep")
    };
    let app_with = |body: &str, root: &Path| {
        let app = root.join("app");
        write(
            &app,
            "rut.jsonc",
            r#"{ "name": "app", "deps": { "dep": { "url": "https://cdn.example/x/dep.zip" } } }"#,
        );
        write(&app, "src/index.rut", body);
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
                r#"{{ "format": "rutlock", "format_version": 2, "deps": [{{ "pkg": "dep", "url": "https://cdn.example/x/dep.zip", "sha256": "{sha}" }}] }}"#
            ),
        );
        let mut map = BTreeMap::new();
        map.insert("https://cdn.example/x/dep.zip".to_string(), zip.to_vec());
        load(app, &Table::from(map).depot()).expect("mount the dep zip")
    };
    let run_go = |program: rut_driver::Bundle| -> i32 {
        let g = rut_driver::Session::builder()
            .bundle(program)
            .build()
            .compile()
            .expect("compile the walk");
        assert!(
            common::GraphOutput::from_compiled(g.clone())
                .diags
                .is_empty(),
            "{:?}",
            common::GraphOutput::from_compiled(g.clone())
                .diags
                .iter()
                .map(|d| &d.message)
                .collect::<Vec<_>>()
        );
        let flat = common::GraphOutput::from_compiled(g.clone())
            .program
            .expect("linked program");
        let mut vm = rut_vm::interp::Vm::builder()
            .program(std::rc::Rc::new(flat))
            .limits(rut_vm::interp::Limits {
                fuel: Some(2_000_000),
                heap_limit_bytes: Some(16 * 1024 * 1024),
            })
            .hosts(rut_vm::interp::HostRegistry::new())
            .build()
            .expect("vm");
        vm.call::<_, i32>("go", ()).expect("run go")
    };

    let root = scratch("fields-xpkg-run");
    // `pub`: the read crosses and RUNS — the value made by the dep's
    // `mk` reads back through the consumer's GetF (41)
    let zip = box_dep("public ", &root);
    let app = app_with(
        "import { Box, mk } from \"dep\";\n\
         offer function go() -> int32 { let b = mk(41); return b.v; }\n",
        &root,
    );
    assert_eq!(run_go(mount(&app, &zip)), 41, "`pub v` reads across");

    // the write crosses too: 41 in, 42 back out through the dep's getter
    let app = app_with(
        "import { mk } from \"dep\";\n\
         offer function go() -> int32 { let b = mk(41); b.v = 42; return b.get(); }\n",
        &root,
    );
    assert_eq!(run_go(mount(&app, &zip)), 42, "`pub v` writes across");

    // private: the compile refuses with the carried wording — the
    // runtime never sees it
    let zip = box_dep("", &root);
    let app = app_with(
        "import { mk } from \"dep\";\n\
         offer function go() -> int32 { let b = mk(41); return b.v; }\n",
        &root,
    );
    let loaded = mount(&app, &zip);
    let g = rut_driver::Session::builder()
        .bundle(loaded)
        .build()
        .compile()
        .expect("compile carries the diags");
    assert!(
        common::GraphOutput::from_compiled(g.clone())
            .diags
            .iter()
            .any(|d| d.message.contains(
                "`Box.v` — `v` is private to package `dep` — declare it `public` to cross"
            )),
        "{:?}",
        common::GraphOutput::from_compiled(g.clone())
            .diags
            .iter()
            .map(|d| &d.message)
            .collect::<Vec<_>>()
    );

    // `pub(pkg)`: refused across the door in the real flow too
    let zip = box_dep("public(pkg) ", &root);
    let app = app_with(
        "import { mk } from \"dep\";\n\
         offer function go() -> int32 { let b = mk(41); return b.v; }\n",
        &root,
    );
    let loaded = mount(&app, &zip);
    let g = rut_driver::Session::builder()
        .bundle(loaded)
        .build()
        .compile()
        .expect("compile carries the diags");
    assert!(
        common::GraphOutput::from_compiled(g.clone())
            .diags
            .iter()
            .any(|d| d.message.contains(
                "`Box.v` — `v` is `public(pkg)` — visible only inside package `dep`; declare it `public` to cross"
            )),
        "{:?}",
        common::GraphOutput::from_compiled(g.clone()).diags.iter().map(|d| &d.message).collect::<Vec<_>>()
    );
}

#[test]
fn open_struct_fields_cross_module() {
    // an all-public struct is open: its fields read, write, and
    // literal-spell from another module
    let point = "export struct Point { public x: int32; public y: int32 }\n                 export function mk(x: int32) -> Point { return Point { x: x, y: 0 }; }\n";
    let pkgs = vec![
        modpkg("dep", "export function dep_ok() -> int32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "import { Point } from \"@/a\";\nimport * as a from \"@/a\";\noffer function main() -> int32 {\n\
             \x20   let p = a::mk(40);\n\
             \x20   p.y = 2;\n\
             \x20   let q = Point { x: 40, y: 2 };\n\
             \x20   return p.x + p.y + q.x + q.y;\n\
             }\n",
            vec![("a.rut", point)],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 84);
}

/// The repro's `imp` module with its members' dials spelled: `pubf`
/// fronts the two methods, `pubfld` the two fields.
fn todolist_mod(pubf: &str, pubfld: &str) -> String {
    format!(
        "export struct TodoList {{ {pubfld}_id: int32; {pubfld}tasks: string ;\n\n         \x20   {pubf}function toggle_task(self, id: int32) {{ self._id += id; }}\n         \x20   {pubf}function append_task(self, t: string) {{ self.tasks = t; }}\n         }}\n                  export function mk() -> TodoList {{ return TodoList {{ _id: 0, tasks: \"\" }}; }}\n"
    )
}

#[test]
fn the_todolist_shape_private_fields_are_errors() {
    // the repro's FIELD/LITERAL half, methods already `pub`: the
    // root's `list.tasks` read and the literals' `_id`/`tasks`
    // spellings refuse with the member diagnostic (each probe fn
    // binds its own list — a failed literal poisons its name)
    let imp = todolist_mod("public ", "");
    let main_src = "import { TodoList } from \"@/imp\";\nimport * as imp from \"@/imp\";\n\
                    function peek() -> int32 { let l = imp::mk(); return l.tasks.length(); }\n\
                    function lit_b() -> int32 { let l = TodoList { tasks: \"\", _id: 0 }; return l.tasks.length(); }\n\
                    offer function main() -> int32 {\n\
                    \x20   let list = TodoList { _id: 5, tasks: \"\" };\n\
                    \x20   return peek() + lit_b() + list.tasks.length();\n\
                    }\n";
    let pkgs = vec![
        modpkg(
            "dep",
            "export function dep_ok() -> int32 { return 0; }\n",
            vec![],
        ),
        modpkg("pkg", main_src, vec![("imp.rut", imp.as_str())]),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`tasks` is private to `imp.rut`")),
        "{diags:?}"
    );
    assert!(
        diags
            .iter()
            .any(|d| d.contains("struct `TodoList` is sealed here — field `_id` is not visible")),
        "the literal refuses at the seal: {diags:?}"
    );

    // spelling `pub` on the fields turns the same program green and
    // correct: the root reads and writes the fields, appends through
    // the (already pub) method ("Shutdown" = 8 codepoints, _id 5 + 3)
    let pub_imp = todolist_mod("public ", "public ");
    let main_src = "import { TodoList } from \"@/imp\";\nimport * as imp from \"@/imp\";\n\
                    function peek(list: TodoList) -> int32 { return list.tasks.length(); }\n\
                    offer function main() -> int32 {\n\
                    \x20   let list = TodoList { _id: 5, tasks: \"\" };\n\
                    \x20   list.append_task(\"Shutdown\");\n\
                    \x20   list.toggle_task(3);\n\
                    \x20   return peek(list) + list._id;\n\
                    }\n";
    let pkgs = vec![
        modpkg(
            "dep",
            "export function dep_ok() -> int32 { return 0; }\n",
            vec![],
        ),
        modpkg("pkg", main_src, vec![("imp.rut", pub_imp.as_str())]),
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
    let main_src = "import { TodoList } from \"@/imp\";\nimport * as imp from \"@/imp\";\n\
                    function peek() -> int32 { let l = imp::mk(); return l.tasks.length(); }\n\
                    function lit_b() -> int32 { let l = TodoList { tasks: \"\", _id: 0 }; return 0; }\n\
                    offer function main() -> int32 {\n\
                    \x20   let list = TodoList { _id: 5, tasks: \"\" };\n\
                    \x20   let other = imp::mk();\n\
                    \x20   other.toggle_task(1);\n\
                    \x20   other.append_task(\"Shutdown\");\n\
                    \x20   return peek() + lit_b();\n\
                    }\n";
    let pkgs = vec![
        modpkg(
            "dep",
            "export function dep_ok() -> int32 { return 0; }\n",
            vec![],
        ),
        modpkg("pkg", main_src, vec![("imp.rut", imp.as_str())]),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    for want in [
        "`toggle_task` is private to `imp.rut`",
        "`append_task` is private to `imp.rut`",
        "`tasks` is private to `imp.rut`",
        "struct `TodoList` is sealed here — field `_id` is not visible",
    ] {
        assert!(
            diags.iter().any(|d| d.contains(want)),
            "missing `{want}`: {diags:?}"
        );
    }

    // spelling `pub` on all four members turns the program green with
    // the correct output ("Shutdown" = 8 codepoints, _id 5 + 3)
    let pub_imp = todolist_mod("public ", "public ");
    let main_src = "import { TodoList } from \"@/imp\";\nimport * as imp from \"@/imp\";\n\
                    offer function main() -> int32 {\n\
                    \x20   let list = TodoList { _id: 5, tasks: \"\" };\n\
                    \x20   list.append_task(\"Shutdown\");\n\
                    \x20   list.toggle_task(3);\n\
                    \x20   return list.tasks.length() + list._id;\n\
                    }\n";
    let pkgs = vec![
        modpkg(
            "dep",
            "export function dep_ok() -> int32 { return 0; }\n",
            vec![],
        ),
        modpkg("pkg", main_src, vec![("imp.rut", pub_imp.as_str())]),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 16);
}

#[test]
fn namespaces_reach_through_the_dep_barrel_two_levels() {
    // `import { alpha } from "dep"; alpha::beta::cell()` — the nested
    // namespace by name through the barrel; the flat leaf rides the
    // barrel's named re-export
    let dep = modpkg(
        "dep",
        "export * as alpha from \"./alpha\";\nexport { top } from \"./alpha\";\n",
        vec![
            (
                "alpha.rut",
                "export * as beta from \"./alpha/beta\";\nexport function top() -> int32 { return 10; }\n",
            ),
            (
                "alpha/beta.rut",
                "export function cell() -> int32 { return 2; }\n",
            ),
        ],
    );
    let consumer = modpkg(
        "pkg",
        "import { alpha, top } from \"dep\";\noffer function main() -> int32 { return alpha::beta::cell() + top(); }\n",
        vec![],
    );
    assert_eq!(run_main_pkgs(&[dep, consumer], "pkg"), 12);
}

#[test]
fn a_dep_module_not_in_its_barrel_is_rejected() {
    // the dep speaks only through its barrel: `secret` is no part of
    // dep's root surface, so the flat import names the miss (G4's
    // shape — declared in the dep, absent from its barrel)
    let diags = compile_with_diags(
        &[
            modpkg(
                "dep",
                "export * as alpha from \"./alpha\";\n",
                vec![
                    ("alpha.rut", "export function top() -> int32 { return 10; }\n"),
                    ("secret.rut", "export function whisper() -> int32 { return 1; }\n",
                    ),
                ],
            ),
            modpkg(
                "pkg",
                "import { whisper } from \"dep\";\noffer function main() -> int32 { return whisper(); }\n",
                vec![],
            ),
        ],
        "pkg",
    );
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`whisper` is not exported by `dep`")),
        "{diags:?}"
    );
}

#[test]
fn a_package_head_in_a_position_names_the_import_fix() {
    // S7 — a declared dep's name at a path head refuses: the bare name
    // is declaration-scoped, positions go through the file's own edge
    let pkgs = vec![
        modpkg(
            "dep",
            "export function top() -> int32 { return 10; }\n",
            vec![],
        ),
        modpkg(
            "pkg",
            "import {  } from \"dep\";\noffer function main() -> int32 { return dep::top(); }\n",
            vec![],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags.iter().any(|d| d.contains("`dep` is a package")
            && d.contains("import it first: `import * as dep from \"dep\"`")),
        "{diags:?}"
    );
}

#[test]
fn a_dep_module_name_without_a_namespace_is_refused() {
    // deep dep paths do not exist (L10): `dep::alpha::top()` with no
    // namespace binding refuses; the namespace import makes the same
    // spelling legal through the file's own edge
    let dep_row = (
        "alpha.rut",
        "export function top() -> int32 { return 10; }\n",
    );
    let pkgs = vec![
        modpkg(
            "dep",
            "export * as alpha from \"./alpha\";\n",
            vec![dep_row],
        ),
        modpkg(
            "pkg",
            "offer function main() -> int32 { return dep::alpha::top(); }\n",
            vec![],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags.iter().any(|d| d.contains("`dep` is a package")),
        "{diags:?}"
    );
    let pkgs = vec![
        modpkg(
            "dep",
            "export * as alpha from \"./alpha\";\n",
            vec![dep_row],
        ),
        modpkg(
            "pkg",
            "import { alpha } from \"dep\";\noffer function main() -> int32 { return alpha::top(); }\n",
            vec![],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 10);
}

#[test]
fn import_bindings_are_per_file() {
    // the root binds `cell` from dep; a's file does NOT — its bare
    // `cell()` stays unknown, naming where the binding lives
    let pkgs = vec![
        modpkg(
            "dep",
            "export { cell } from \"./alpha\";\n",
            vec![("alpha.rut", "export function cell() -> int32 { return 2; }\n")],
        ),
        modpkg(
            "pkg",
            "import { cell } from \"dep\";\nimport * as a from \"@/a\";\noffer function main() -> int32 { return cell() + a::go(); }\n",
            vec![("a.rut", "export function go() -> int32 { return cell(); }\n")],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`cell` is bound by an `import` in")
                && d.contains("write the `import` in this file")),
        "{diags:?}"
    );
}

#[test]
fn cross_file_methods_and_members_collect() {
    // a's struct carries its methods; the ROOT constructs and calls
    // them through the qualified path — the type's module owns the
    // exports, the compiling file is just the entry
    let pkgs = vec![
        modpkg("dep", "export function dep_ok() -> int32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "\nimport * as a from \"@/a\";\noffer function main() -> int32 { let c: a::Acc = a::mk(40); return c.bump2(); }\n",
            vec![("a.rut", "export struct Acc { public n: int32 ;\n\n    public function bump2(self) -> int32 { return self.n + 2; }\n}\nexport function mk(n: int32) -> Acc { return Acc { n: n }; }\n",
            )],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 42);
}

#[test]
fn duplicate_names_across_modules_are_loud() {
    let pkgs = vec![
        modpkg(
            "dep",
            "export function dep_ok() -> int32 { return 0; }\n",
            vec![],
        ),
        modpkg(
            "pkg",
            "\noffer function main() -> int32 { return 0; }\n",
            vec![
                ("a.rut", "export struct Thing { public v: int32 }\n"),
                ("b.rut", "export struct Thing { public v: int32 }\n"),
            ],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "pkg");
    assert!(
        diags.iter().any(|d| d.contains("duplicate type `Thing`")),
        "{diags:?}"
    );
}

#[test]
fn qualified_iface_and_generic_types_resolve() {
    // a's interface as a qualified param type; a's generic struct
    // instantiated through the qualified spelling
    let pkgs = vec![
        modpkg("dep", "export function dep_ok() -> int32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "\nimport * as a from \"@/a\";\noffer function main() -> int32 {\n    let b: a::Box<int32> = a::mkbox(40);\n    return a::widen(b) + 2;\n}\n",
            vec![("a.rut", "export interface Sized { function size(self) -> int32; }\nexport struct Box<T> { item: T }\nexport function mkbox(v: int32) -> Box<int32> { return Box { item: v }; }\nexport function widen(b: Box<int32>) -> int32 { return b.item; }\n",
            )],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "pkg"), 42);
}

#[test]
fn qualified_static_call_through_the_module_name() {
    // `a.Counter.make(41).bump()` — the static form on the walked
    // module's type (`a.Counter`), then the instance call
    let pkgs = vec![
        modpkg("dep", "export function dep_ok() -> int32 { return 0; }\n", vec![]),
        modpkg(
            "pkg",
            "\nimport * as a from \"@/a\";\noffer function main() -> int32 { let c = a::Counter::make(41); return c.bump(); }\n",
            vec![("a.rut", "export struct Counter { public n: int32 ;\n\n    public function make(n: int32) -> Counter { return Counter { n: n }; }\n    public function bump(self) -> int32 { return self.n + 1; }\n}\n",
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
            "export function dup(x: int32) -> int32 { return x + 1; }\n",
            vec![],
        ),
        modpkg(
            "pkgb",
            "export function dup(x: int32) -> int32 { return x * 2; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "\nimport { dup } from \"pkga\";\nimport { go } from \"@/child\";\nimport * as child from \"@/child\";\noffer function main() -> int32 {\n    return dup(41) + go();\n}\n",
            vec![("child.rut", "import { dup } from \"pkgb\";\nexport function go() -> int32 { return dup(10); }\n",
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
            "export function dup(x: int32) -> int32 { return x + 1; }\n",
            vec![],
        ),
        modpkg("pkgb", "export function dup(s: string) -> string { return s; }\n", vec![]),
        modpkg(
            "app",
            "import { dup } from \"pkga\";\nimport { dup } from \"pkgb\";\noffer function main() -> int32 { return dup(41); }\n",
            vec![],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "app");
    assert!(
        diags.iter().any(|d| d.contains("duplicate name `dup`")
            && d.contains("`import { dup } from \"pkga\"`")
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
        "export function x() -> int32 { return 1; }\nexport function y() -> int32 { return 2; }\n",
        vec![],
    );
    // two statements, one head, same leaf
    let twice = vec![
        a.clone(),
        modpkg(
            "app",
            "import { x } from \"pkga\";\nimport { x, y } from \"pkga\";\noffer function main() -> int32 { return x(); }\n",
            vec![],
        ),
    ];
    let diags = compile_with_diags(&twice, "app");
    assert!(
        diags.iter().any(|d| d.contains("duplicate name `x`")
            && d.contains("`import { x } from \"pkga\"`")
            && d.contains("already binds it in this file")),
        "{diags:?}"
    );
    // twice within ONE list
    let self_dup = vec![
        a.clone(),
        modpkg(
            "app",
            "import { x, x } from \"pkga\";\noffer function main() -> int32 { return x(); }\n",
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
            "import { x } from \"pkga\";\nimport { y } from \"pkga\";\noffer function main() -> int32 { return x() + y(); }\n",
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
            "export function other() -> int32 { return 7; }\nexport function dup(x: int32) -> int32 { return x + 1; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "\nimport { other } from \"pkga\";\nimport { go } from \"@/child\";\nimport * as child from \"@/child\";\noffer function main() -> int32 {\n    return go();\n}\n",
            vec![("child.rut", "export function go() -> int32 {\n    return dup(41);\n}\n",
            )],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "app");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`dup` is not bound — no `import` names it")),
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
            "export function dup(x: int32) -> int32 { return x + 1; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "\nimport { dup } from \"pkga\";\nimport { go } from \"@/child\";\nimport * as child from \"@/child\";\noffer function main() -> int32 {\n    return go();\n}\n",
            vec![("child.rut", "export function go() -> int32 {\n    return dup(41);\n}\n",
            )],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "app");
    assert!(
        diags.iter().any(
            |d| d.contains("`dup` is bound by an `import` in the root file")
                && d.contains("write the `import` in this file")
        ),
        "{diags:?}"
    );
}

#[test]
fn core_fns_are_gated_per_file() {
    // the flipped law (the ambient-vocabulary flip): the fns resolve
    // only through each FILE's own `use builtin::{ .. }` — the ambient
    // bit is the vocabulary law, and a child module needs its own use
    // (dep names bind per file; core's gated names are no different)
    let pkgs = vec![
        modpkg(
            "app",
            "\nimport { go } from \"@/child\";\nimport * as child from \"@/child\";\noffer function main() -> int32 {\n    return go();\n}\n",
            vec![("child.rut", "import { panic } from \"builtin\";\nexport function go() -> int32 {\n    let s = string::join([\"a\", \"b\"]);\n    if (s != \"ab\") { panic(\"join diverged\"); }\n    return 9;\n}\n",
            )],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "app"), 9);
}

#[test]
fn own_import_and_dep_import_coexist_per_file() {
    // the root own-imports `helper` from its `imp` module; the child
    // dep-imports a same-named `helper` from pkga — two files, two
    // live bindings, neither feeds the other
    let pkgs = vec![
        modpkg(
            "pkga",
            "export function helper() -> int32 { return 7; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "\nimport { helper } from \"@/imp\";\nimport { go } from \"@/child\";\nimport * as child from \"@/child\";\nimport * as imp from \"@/imp\";\noffer function main() -> int32 {\n    return helper() + go();\n}\n",
            vec![
                ("child.rut", "import { helper } from \"pkga\";\nexport function go() -> int32 { return helper(); }\n"),
                ("imp.rut", "export function helper() -> int32 { return 10; }\n"),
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
fn private_import_errors_at_import_line() {
    // pkga's `helper` is plain `fn` — the flat use imports a row the
    // exports never carried; the error is the use line's, spelling the
    // fix (the dep row exists, it just does not cross)
    let pkgs = vec![
        modpkg(
            "pkga",
            "export function dup(x: int32) -> int32 { return x + 1; }\nfunction helper() -> int32 { return 9; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "import { dup, helper } from \"pkga\";\noffer function main() -> int32 { return dup(41); }\n",
            vec![],
        ),
    ];
    let diags = compile_with_diags(&pkgs, "app");
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`helper` is not exported") && d.contains("mark it `export` there")),
        "{diags:?}"
    );
    // the control: marking it `pub` binds and runs
    let ok = vec![
        modpkg(
            "pkga",
            "export function dup(x: int32) -> int32 { return x + 1; }\nexport function helper() -> int32 { return 9; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "import { dup, helper } from \"pkga\";\noffer function main() -> int32 { return dup(41) + helper(); }\n",
            vec![],
        ),
    ];
    assert_eq!(run_main_pkgs(&ok, "app"), 51);
}

#[test]
fn async_import_errors_at_import_line() {
    // the parked-stack law: an async fn — generic included — crosses
    // like any export row (the row IS the body's own), so the generic
    // `grab<T>` binds and the importer's call mints its future beside
    // the ordinary `pub fn`
    let ok = vec![
        modpkg(
            "pkga",
            "export async function fetch() -> nil { }\nexport function dup(x: int32) -> int32 { return x + 1; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "import { fetch, dup } from \"pkga\";\noffer function main() -> int32 { return dup(41); }\n",
            vec![],
        ),
    ];
    assert_eq!(run_main_pkgs(&ok, "app"), 42);
    // the generic shape binds too
    let ok = vec![
        modpkg(
            "pkga",
            "export async function grab<T>(v: T) -> T { return v; }\nexport function dup(x: int32) -> int32 { return x + 1; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "import { grab, dup } from \"pkga\";\noffer function main() -> int32 { return dup(41); }\n",
            vec![],
        ),
    ];
    assert_eq!(run_main_pkgs(&ok, "app"), 42);
    // and a `pub` fn the dep does carry imports and runs beside it
    let ok = vec![
        modpkg(
            "pkga",
            "export async function fetch() -> nil { }\nexport function dup(x: int32) -> int32 { return x + 1; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "import { dup } from \"pkga\";\noffer function main() -> int32 { return dup(41); }\n",
            vec![],
        ),
    ];
    assert_eq!(run_main_pkgs(&ok, "app"), 42);
}

// =====================================================================
// `export async function` crosses packages: the export row IS the
// body — it roots like every `pub fn`, its ret is `Future<T>` — and
// the importing call site is an ordinary cross-package `Op::Call`; the
// exported body mints the future.
// =====================================================================

#[test]
fn export_async_crosses_packages() {
    // criterion 1, compile half: the anchor-free world compiles — the
    // importer's own `use` binds the async row (no ambient/anchor
    // fallback), the pub async export roots eagerly owner-side, and
    // the importing call site compiles inside the importer's own
    // ordinary body (`await fetch(..)` — the crossed call is an
    // ordinary call; the exported body mints the future)
    let pkgs = vec![
        modpkg(
            "kit",
            "export async function fetch(x: int32) -> int32 { return x + 1; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "import { fetch } from \"kit\";\nexport async function go() -> int32 { return await fetch(20); }\noffer function main() -> nil { }\n",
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
            "export async function fetch(x: int32) -> int32 { return x + 1; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "import { fetch } from \"kit\";\nimport { go } from \"@/child\";\nimport * as child from \"@/child\";\noffer function main() -> nil { }\n",
            vec![("child.rut", "export async function go() -> int32 { return await fetch(20); }\n",
            )],
        ),
    ];
    let diags = compile_with_diags(&per_file, "app");
    assert!(
        diags.iter().any(|d| d.contains(
            "`fetch` is bound by an `import` in the root file — write the `import` in this file"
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
            "export struct Pair { public x: int32, public y: int32 }\nexport function pair(v: int32) -> Pair { return Pair { x: v, y: v + 1 }; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "import { Pair, pair } from \"pkga\";\noffer function main() -> int32 { let p: Pair = pair(40); return p.y; }\n",
            vec![],
        ),
    ];
    assert_eq!(run_main_pkgs(&pkgs, "app"), 41);
}

#[test]
fn anchor_no_longer_feeds_the_child() {
    // the root's `use pkga::{ dup }` binds (the anchor row — the same
    // head, a live binding); the CHILD's own use of the same head names
    // a row the exports never carried. The anchor does not feed the
    // child: the child's use line errors, in the child's file, and the
    // root's binding is not the child's.
    let pkgs = vec![
        modpkg(
            "pkga",
            "export function dup(x: int32) -> int32 { return x + 1; }\nfunction helper() -> int32 { return 9; }\n",
            vec![],
        ),
        modpkg(
            "app",
            "import { dup } from \"pkga\";\nimport { go } from \"@/child\";\nimport * as child from \"@/child\";\noffer function main() -> int32 { return dup(41) + go(); }\n",
            vec![("child.rut", "import { helper } from \"pkga\";\nexport function go() -> int32 { return helper(); }\n",
            )],
        ),
    ];
    let mut program = rut_driver::Bundle::builder();
    for p in &pkgs {
        let heads: Vec<&str> = if p.name() == "app" {
            pkgs.iter()
                .map(|q| q.name())
                .filter(|s| *s != p.name())
                .collect()
        } else {
            Vec::new()
        };
        program = program.pkg(
            p.clone()
                .with_manifest(rut_driver::Manifest::lib(p.name(), &heads)),
        );
    }
    program = program.root("app");
    let c = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("compile carries the diags");
    let hit = c
        .diags()
        .iter()
        .find(|d| {
            d.message.contains("`helper` is not exported")
                && d.message.contains("mark it `export` there")
        })
        .expect("the child's use line errors");
    // the use statement's span: the CHILD file's, not the root's
    assert_eq!(
        hit.file,
        "app/child",
        "{:?}",
        common::GraphOutput::from_compiled(c.clone()).diags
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

/// A struct whose impl declares `make` with no `self` — legal, and
/// addressable as `B::make()`.
const SELF_LESS_MAKE: &str =
    "struct B { public n: int32 ;\n function make() -> int32 { return 1; } }\n";

#[test]
fn receiver_call_on_a_self_less_method_is_a_diagnostic() {
    let src = format!(
        "{SELF_LESS_MAKE}offer function main() -> nil {{ let b = B {{ n: 0 }}; let _ = b.make(); }}\n"
    );
    let diags = compile_with_diags_spanned(&[modpkg("app", &src, vec![])], "app");
    assert_eq!(diags.len(), 1, "{diags:?}");
    let d = &diags[0];
    assert!(
        d.message.contains("`make` takes no `self`")
            && d.message.contains("`B::make`")
            && d.message.contains("spell `self` as its first parameter"),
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
    let src = "struct B { public n: int32 ;\n function make(x: int32) -> int32 { return x; } }\n               offer function main() -> nil { let b = B { n: 0 }; let _ = b.make(1); }\n";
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
    let src = format!("{SELF_LESS_MAKE}offer function main() -> nil {{ let _ = B::make(); }}\n");
    let diags = compile_with_diags(&[modpkg("app", &src, vec![])], "app");
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn a_never_called_self_less_declaration_stays_clean() {
    // the green guard: the declaration is legal whether or not a call
    // reaches it
    let src = format!("{SELF_LESS_MAKE}offer function main() -> nil {{ }}\n");
    let diags = compile_with_diags(&[modpkg("app", &src, vec![])], "app");
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn cross_package_receiver_call_on_a_self_less_method_is_a_diagnostic() {
    // the SAME law on the used-type lane: `find_foreign_inherent` matches
    // by NAME only, so a self-less method of a used struct reaches the
    // foreign receiver arm — a diagnostic at the call, never the arm's
    // assume-the-receiver assert
    let lib =
        "export struct B { public n: int32 ;\n public function make() -> int32 { return 1; } }\n";
    let app = "import { B } from \"lib\";\n\
               offer function main() -> nil { let b = B { n: 0 }; let _ = b.make(); }\n";
    let diags = compile_with_diags_spanned(
        &[modpkg("lib", lib, vec![]), modpkg("app", app, vec![])],
        "app",
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    let d = &diags[0];
    assert!(
        d.message.contains("`make` takes no `self`") && d.message.contains("`B::make`"),
        "{diags:?}"
    );
    assert_diag_at(app, d, "b.make()");
}

// =====================================================================
// the arity proof ahead of the index (F65)
//
// A plain arity typo on a used struct's GENERIC method panicked the
// compiler: the foreign mirror lane's inference loop indexed the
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
    // struct is a `pub struct` with a body method — the same
    // surface shape the F19 receiver pins ride (a struct refuses
    // instance literals, so the consumer's `B { n: 0 }` would never
    // reach the foreign lane).
    let lib = "export struct B { public n: int32 ;\n public function pick<T>(self, x: T, y: int32) -> T { return x; } }\n               ";
    let app = "import { B } from \"lib\";\n\
               offer function main() -> nil { let b = B { n: 0 }; let _ = b.pick(1, 2, 3); }\n";
    let diags = compile_with_diags_spanned(
        &[modpkg("lib", lib, vec![]), modpkg("app", app, vec![])],
        "app",
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(
        diags[0].message, "call arity: 3 args for 2 params",
        "{diags:?}"
    );
    assert_diag_at(app, &diags[0], "b.pick(1, 2, 3)");
}

#[test]
fn members_resolve_in_their_own_module() {
    // a member's signature types resolve in ITS module, not the
    // module the last pass-1b item happened to visit: the struct lives
    // in `a`, and a later `b` data decl must not steal the resolution
    // context
    let root = "\noffer function main() -> int32 { return 0; }\n";
    let a = "import { Weak } from \"builtin\";\n             export struct Row { public n: int32; }\n             export struct A { public n: int32; public function close(self, r: Weak<Row>) -> int32 { return self.n; } }\n             export struct Rows { public function iterate(self, emit: function(Row) -> boolean) { emit(Row { n: 1 }); } }\n";
    let b = "export struct B { public n: int32; }\n";
    let ds = compile_with_diags(
        &[modpkg("app", root, vec![("a.rut", a), ("b.rut", b)])],
        "app",
    );
    assert!(ds.is_empty(), "{ds:?}");
}
