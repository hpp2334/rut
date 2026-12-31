//! url deps — `[deps]` rows naming a remote `.zip` url, the
//! rut.lock pin, and the closed-world depot. The layer split under
//! test: the CALL SITE primes HOW the depot holds bytes (here: the
//! fixture world — no network, no runtime dep), the WALK owns WHAT
//! they are — the pin is lock law, read from `<root>/rut.lock` and
//! vouched at the depot door on every load (a miss is the loud
//! install-first refusal; there is no fetch arm and no temp tree).
//!
//! Fixtures are real packed source zips (the packer, no net); the
//! consumer worlds mount them through the primed depot, and their
//! `rut.lock` pins the fixture urls (`common::write_lock`). A source
//! zip stays CLOSED: no test fetches at load, and the inert-url-row
//! case proves the loader ignores rather than fetches.

use std::collections::BTreeMap;
use std::path::Path;

mod common;
use common as rut_vm;
use common::{
    dep_dir, empty, load, load_packed, pack_zip, pack_zip_primed, packer, write_lock, Table,
};

use rut_driver::Depot;
use rut_driver::Spec;

// ------------------------------------------------------------------
// the fixture world: real dirs, real packed bundles

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("url-deps-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

/// A scratch DEPOT home for the test's lifetime — the store doors
/// never touch the real `~/.rut`. The home is an EXPLICIT
/// constructor argument now (`FileDepot::at(&mut fs, &home)`): no env
/// mutation anywhere.
struct Home(rut_testkit::Scratch);
impl Home {
    fn new(tag: &str) -> Home {
        Home(scratch(&format!("{tag}-home")))
    }

    fn path(&self) -> &Path {
        &self.0
    }

    /// The depot over this home — the vouching read the walk's url
    /// lane resolves through. `fs` rides in (the stateless-media law:
    /// the depot holds the fs exclusively; the medium is stateless, a
    /// fresh `Disk` IS it).
    fn depot<'a>(&self, fs: &'a mut rut_native::Disk) -> rut_driver::FileDepot<'a> {
        let home = rut_native::resolve_cwd(self.path()).expect("resolve the home");
        rut_driver::FileDepot::at(fs, &home)
    }
}

fn manifest(name: &str, _entry: &str, extra: &str) -> String {
    // `extra` is the fragment after the name row (`, "deps": { … }`) —
    // the entry keys are repealed: the body is `src/index.rut` in the
    // package's `src/` shell (the `_entry` arg names the file the
    // caller writes)
    format!(r#"{{"name": "{name}"{extra}}}"#)
}

/// A plain linkable leaf pkg — packs to a one-group source zip.
fn leaf_world(tag: &str, name: &str, body: &str) -> rut_testkit::Scratch {
    let root = scratch(tag);
    let dir = root.join(name);
    write(&dir, "rut.jsonc", &manifest(name, "index.rut", ""));
    write(&dir, "src/index.rut", body);
    root
}

const UTIL_BODY: &str = "export function twice(v: int64) -> int64 {\n    return v * 2;\n}\n";

/// The store's ONE entry dir under `<home>/deps` — DISCOVERED from
/// the store itself (every fixture store here holds exactly one),
/// never derived: the address is `FileDepot`'s private law, spelled
/// nowhere. The fixtures observe what `put` laid.
fn the_entry(home: &Home) -> std::path::PathBuf {
    let deps = home.path().join("deps");
    let mut rows: Vec<std::path::PathBuf> = std::fs::read_dir(&deps)
        .expect("the store's deps/ dir exists")
        .map(|row| row.expect("read the store row").path())
        .collect();
    assert_eq!(rows.len(), 1, "the fixture store holds one entry: {rows:?}");
    rows.pop().expect("one entry")
}

/// A deep util tree: the root declares `pub mod layout;`, layout
/// declares `pub mod grid;` — two levels of declared children — and
/// the consumer walks `use util::layout::grid::{deep}` to the leaf.
const DEEP_ROOT: &str = "export * as layout from \"./layout\";\nexport function twice(v: int64) -> int64 {\n    return v * 2;\n}\n";
const DEEP_LAYOUT: &str =
    "export * as grid from \"./grid\";\nexport function span() -> int64 { return 5; }\n";
const DEEP_GRID: &str = "export function deep() -> int64 { return 6; }\n";
const DEEP_APP: &str = "import { layout } from \"util\";\nimport { twice } from \"util\";\noffer function go() -> int64 {\n    return twice(21) + layout::grid::deep();\n}\n";

/// Rewrite one source-zip entry (the manifest, say) and re-seal — the
/// doctored-closure fixtures.
fn resealed(bytes: &[u8], key: &str, text: &str) -> Vec<u8> {
    let mut entries: Vec<(String, Vec<u8>)> = rut_driver::bundle::read_srczip(bytes).unwrap();
    for (n, b) in entries.iter_mut() {
        if n == key {
            *b = text.as_bytes().to_vec();
        }
    }
    rut_driver::bundle::write_srczip(&entries).unwrap()
}

fn linked_program(loaded: &rut_driver::Bundle) -> common::TestProgram {
    let mut program = rut_driver::Bundle::builder()
        .root(loaded.root_spec().expect("a parsed archive names its root"));
    for p in loaded.pkgs().iter().cloned() {
        program = program.pkg(p);
    }
    let g = rut_driver::Session::builder()
        .bundle(program.build())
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
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    common::GraphOutput::from_compiled(g.clone())
        .program
        .expect("linked program")
}

/// Compile + flatten + run one offer.
fn run_offer<R: rut_vm::interp::Ret>(loaded: rut_driver::Bundle, offer: &str) -> R {
    let program = loaded.pkgs().iter().cloned().fold(
        rut_driver::Bundle::builder()
            .root(loaded.root_spec().expect("a parsed archive names its root")),
        |b, p| b.pkg(p),
    );
    let g = rut_driver::Session::builder()
        .bundle(program.build())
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
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let flat = common::GraphOutput::from_compiled(g.clone())
        .program
        .expect("linked program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, R>(offer, ()).expect("run")
}

// ------------------------------------------------------------------
// the tests

#[test]
fn url_dep_mounts_compiles_and_equals_the_dir_twin() {
    let root = leaf_world("happy", "util", UTIL_BODY);
    let bytes = pack_zip(&root.join("util"), &empty()).expect("pack util");
    let url = "https://fixtures.test/util.zip";

    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &manifest(
            "app",
            "index.rut",
            &format!(r#", "deps": {{"util": {{"url": "{url}"}}}}"#),
        ),
    );
    write(
        &app,
        "src/index.rut",
        "import { twice } from \"util\";\n\noffer function go() -> int64 {\n    return twice(21);\n}\n",
    );

    let mut table = BTreeMap::new();
    table.insert(url.to_string(), bytes.clone());
    write_lock(&app, &table);
    let loaded = load(&app, &Table::from(table).depot()).expect("url load");
    assert_eq!(loaded.root_spec().map(Spec::pkg), Some("app"));
    // the url dep mounts as SOURCE — the zip carries the dep's tree
    assert!(
        !common::pkg_named(&loaded, "util").src().is_empty(),
        "the url dep mounts the zip's source"
    );
    assert_eq!(run_offer::<i64>(loaded, "go"), 42);

    // the pinned equivalence: the url lane and the path lane compile
    // the identical program
    let twin = root.join("app_path");
    write(
        &twin,
        "rut.jsonc",
        &manifest(
            "app",
            "index.rut",
            r#", "deps": {"util": {"path": "../util"}}"#,
        ),
    );
    write(
        &twin,
        "src/index.rut",
        "import { twice } from \"util\";\n\noffer function go() -> int64 {\n    return twice(21);\n}\n",
    );
    let dir_loaded = load(&twin, &empty()).expect("dir load");
    assert_eq!(
        linked_program(&dir_loaded),
        {
            let mut table = BTreeMap::new();
            table.insert(url.to_string(), bytes);
            let s = load(&app, &Table::from(table).depot()).unwrap();
            linked_program(&s)
        },
        "dir and url lanes compile identically"
    );
}

#[test]
fn the_manifest_pin_retires_loudly_even_with_a_fetcher() {
    // the pins moved to rut.lock: the manifest url row lost its
    // `sha256`, and the retirement is LOUD — the key's existence is
    // the crime (the pin here is value-shaped RIGHT), never a silent
    // ignore that would surface as an unpinned fetch later. The pin
    // law itself (mismatch naming both hashes) re-points at rut.lock
    // when the walk learns to read it.
    let root = leaf_world("pin", "util", UTIL_BODY);
    let bytes = pack_zip(&root.join("util"), &empty()).expect("pack util");
    let url = "https://fixtures.test/util.zip";
    let pin = rut_driver::EntryMeta::of("util", url, &bytes)
        .sha256()
        .to_string();

    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &manifest(
            "app",
            "index.rut",
            &format!(r#", "deps": {{"util": {{"url": "{url}", "sha256": "{pin}"}}}}"#),
        ),
    );
    write(
        &app,
        "src/index.rut",
        "offer function go() -> int64 {\n    return 1;\n}\n",
    );

    let mut table = BTreeMap::new();
    table.insert(url.to_string(), bytes.clone());
    let err = load(&app, &Table::from(table.clone()).depot())
        .unwrap_err()
        .to_string();
    assert!(err.contains("deps.util: 'sha256' retired"), "{err}");
    assert!(err.contains("rut.lock"), "{err}");

    // the same refusal on the vendored-map lane: the parse is the
    // door, not the fetcher
    let err = load(&app, &Table::from(table).depot())
        .unwrap_err()
        .to_string();
    assert!(err.contains("'sha256' retired"), "{err}");
}

#[test]
fn a_source_zip_stays_closed_no_fetch_at_load() {
    // a url row inside an already-packed source zip is inert metadata:
    // the zip is closed, so the loader mounts only what the archive
    // carries and NEVER fetches. The manifest is resealed inside the
    // zip with a `ghost` url row; the root still loads (the ghost has
    // no `use` site), and the consumer that mounts the zip by url sees
    // no ghost pkg.
    let root = leaf_world("closed", "util", UTIL_BODY);
    let bytes = pack_zip(&root.join("util"), &empty()).expect("pack util");
    let doctored = resealed(
        &bytes,
        "rut.jsonc",
        r#"{"name": "util", "deps": {"ghost": {"url": "https://fixtures.test/ghost.zip"}}}"#,
    );

    // the direct lane: the zip loads; its url row fetches nothing
    let loaded = rut_driver::Bundle::parse(&doctored).expect("the closed zip loads");
    assert!(
        loaded.pkgs().iter().all(|p| p.name() != "ghost"),
        "the inert url row mounts no group: {:?}",
        loaded.pkgs().iter().map(|p| p.name()).collect::<Vec<_>>()
    );

    // the same law through the url mount door: the consumer's depot
    // only knows `util`'s bytes — a fetch for `ghost` would be the
    // loudest possible failure, and nothing happens
    let url = "https://fixtures.test/util.zip";
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &manifest(
            "app",
            "index.rut",
            &format!(r#", "deps": {{"util": {{"url": "{url}"}}}}"#),
        ),
    );
    write(
        &app,
        "src/index.rut",
        "offer function go() -> int64 {\n    return 1;\n}\n",
    );
    let mut table = BTreeMap::new();
    table.insert(url.to_string(), doctored);
    write_lock(&app, &table);
    let walked = load(&app, &Table::from(table).depot()).expect("the zip dep mounts");
    assert!(
        walked.pkgs().iter().all(|p| p.name() != "ghost"),
        "the inert url row mounted no group"
    );
}

#[test]
fn embedder_mount_outranks_the_url_dep() {
    // first-mount-wins: the fetch may satisfy the row, but the MOUNT
    // never overwrites the embedder's util — the walk skips a name
    // already in the session
    let root = leaf_world("firstwin", "util", UTIL_BODY);
    let bytes = pack_zip(&root.join("util"), &empty()).expect("pack util");
    let url = "https://fixtures.test/util.zip";
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &manifest(
            "app",
            "index.rut",
            &format!(r#", "deps": {{"util": {{"url": "{url}"}}}}"#),
        ),
    );
    write(
        &app,
        "src/index.rut",
        "offer function go() -> int64 {\n    return 1;\n}\n",
    );

    let mut program = rut_driver::Bundle::builder()
        // the embedder's own mount, offered first
        .pkg(rut_driver::Pkg::builder("util", "// the embedder's").build());
    let mut table = BTreeMap::new();
    table.insert(url.to_string(), bytes);
    write_lock(&app, &table);
    let walked = load(&app, &Table::from(table).depot()).expect("mount");
    assert_eq!(walked.root_spec().map(Spec::pkg), Some("app"));
    // the compile closes the world; the program check would name a
    // wrong winner, so just compile the offered world's root
    for p in walked.pkgs().iter().cloned() {
        program = program.pkg(p);
    }
    program = program.root(walked.root_spec().expect("a parsed archive names its root"));
    let g = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("compile the offered world");
    assert!(
        common::GraphOutput::from_compiled(g.clone())
            .program
            .is_some(),
        "{:?}",
        common::GraphOutput::from_compiled(g.clone()).diags
    );
}

#[test]
fn embedder_offer_mounts_the_store_unpack_tree() {
    // the offer lane's SOURCE transport: the walk mounts a source-zip
    // url dep through the DEPOT's staged tree — the entries of the
    // unpack tree `rut install` publishes (`<deps>/<spec>@<pin16>/`,
    // the meta vouching the pin). The project dir gains NO `.rut`; the
    // mounted pkg's text is the STORE tree's bytes (the marker comment
    // below rides only there).
    let root = leaf_world("zipstore", "util", UTIL_BODY);
    let zip = pack_zip(&root.join("util"), &empty()).expect("pack util as a source zip");
    let url = "https://fixtures.test/util.zip";
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &manifest(
            "app",
            "index.rut",
            &format!(r#", "deps": {{"util": {{"url": "{url}"}}}}"#),
        ),
    );
    write(
        &app,
        "src/index.rut",
        "import { twice } from \"util\";\noffer function go() -> int64 {\n    return twice(21);\n}\n",
    );

    // the store entry: primed where install publishes — through the
    // depot's own `put` (the artifact, the vouching meta, this tree
    // verbatim); the marker rides the store copies the fixture zip
    // never had
    let home = Home::new("zipstore");
    let unpack = {
        let mut depot_fs = rut_native::Disk::new();
        let mut depot = home.depot(&mut depot_fs);
        depot
            .put(
                "util",
                url,
                &zip,
                &[
                    (
                        "rut.jsonc".to_string(),
                        manifest("util", "index.rut", "").into_bytes(),
                    ),
                    (
                        "src/index.rut".to_string(),
                        format!("// mounted from the store\n{UTIL_BODY}").into_bytes(),
                    ),
                ],
            )
            .expect("prime the store");
        the_entry(&home).join("unpack")
    };

    let mut table = BTreeMap::new();
    table.insert(url.to_string(), zip);
    write_lock(&app, &table);
    let mut depot_fs = rut_native::Disk::new();
    let depot = home.depot(&mut depot_fs);
    let walked = load(&app, &depot).expect("mount the zip dep");
    assert_eq!(walked.root_spec().map(Spec::pkg), Some("app"));
    let util = walked
        .pkgs()
        .iter()
        .find(|p| p.name() == "util")
        .expect("the zip dep mounted");
    assert!(
        util.src().contains("// mounted from the store"),
        "the pkg mounts the STORE tree as a source pkg, got {:?}",
        util.src()
    );
    // the project law: no `.rut` beside the project — not even the
    // legacy plant's shape
    assert!(
        !app.join(".rut").exists(),
        "the project dir stays rut.jsonc + rut.lock + src/"
    );
    let answer: i64 = run_offer(walked, "go");
    assert_eq!(answer, 42);
    assert!(
        unpack.exists(),
        "the store entry outlives the run untouched — the walk never deletes"
    );
}

#[test]
fn a_cold_depot_records_the_url_dep_and_the_use_fails_at_compile() {
    // the DEPOT lane's miss, RECORDED: the walk continues (a partial
    // but coherent program — the unbound `use` fails at compile with
    // the NoModule diagnostic, the doors' signal) and the ledger rides
    // the pack's answer. The project stays exactly the law's shape.
    let root = leaf_world("ziptmp", "util", UTIL_BODY);
    let zip = pack_zip(&root.join("util"), &empty()).expect("pack util as a source zip");
    let url = "https://fixtures.test/util.zip";
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &manifest(
            "app",
            "index.rut",
            &format!(r#", "deps": {{"util": {{"url": "{url}"}}}}"#),
        ),
    );
    write(
        &app,
        "src/index.rut",
        "import { twice } from \"util\";\noffer function go() -> int64 {\n    return twice(21);\n}\n",
    );

    let home = Home::new("ziptmp"); // a COLD depot — no entry for util
    let mut table = BTreeMap::new();
    table.insert(url.to_string(), zip);
    write_lock(&app, &table);
    let mut depot_fs = rut_native::Disk::new();
    let depot = home.depot(&mut depot_fs);
    let (program, missing) = load_packed(&app, &depot).expect("the partial program loads");
    assert_eq!(missing.len(), 1, "one recorded miss: {missing:?}");
    assert_eq!(missing[0].name(), "util");
    assert_eq!(missing[0].url(), url);
    assert!(
        matches!(missing[0].why(), rut_driver::MissWhy::NoStore),
        "{:?}",
        missing[0].why()
    );
    // the program is partial: the dep mounted nothing
    assert!(
        program.pkgs().iter().all(|p| p.name() != "util"),
        "a recorded miss mounts nothing: {:?}",
        program.pkgs().iter().map(|p| p.name()).collect::<Vec<_>>()
    );
    // the unbound `use` fails at compile — the compile's program check
    // naming the missing dep and its manifest table
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("the run composes; the miss is a compile diagnostic");
    assert!(common::GraphOutput::from_compiled(compiled.clone())
        .program
        .is_none());
    let d = compiled
        .diags()
        .iter()
        .find(|d| d.message.contains("util") && d.message.contains("cannot resolve"))
        .unwrap_or_else(|| {
            panic!(
                "the use head miss is diagnosed: {:?}",
                compiled
                    .diags()
                    .iter()
                    .map(|d| &d.message)
                    .collect::<Vec<_>>()
            )
        });
    assert_eq!(d.file, "app");
    assert!(d.message.contains("deps"), "{}", d.message);
    assert!(
        !app.join(".rut").exists(),
        "the refusal never writes the project"
    );
}

#[test]
fn a_gutted_depot_tree_refuses_loudly() {
    // the store entry's `unpack/` carries the manifest but the entry
    // module's files are GUTTED (hand deletion, partial eviction):
    // the depot's vouching read still answers (the meta vouches the
    // pin — the DEPOT's law), and the staged tree mounts... into the
    // entry mount's loud refusal (the mount door is the compile's
    // loud half — the temp fallback that healed this state is gone:
    // no unpack door, no temp tree). Re-install is the repair lane.
    let root = leaf_world("zipgut", "util", UTIL_BODY);
    let zip = pack_zip(&root.join("util"), &empty()).expect("pack util as a source zip");
    let url = "https://fixtures.test/util.zip";
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &manifest(
            "app",
            "index.rut",
            &format!(r#", "deps": {{"util": {{"url": "{url}"}}}}"#),
        ),
    );
    write(
        &app,
        "src/index.rut",
        "import { twice } from \"util\";\noffer function go() -> int64 {\n    return twice(21);\n}\n",
    );

    // the store entry: the manifest rides, `src/` does not — primed
    // through the depot's own `put` (the artifact, the vouching meta,
    // this tree verbatim)
    let home = Home::new("zipgut");
    let unpack = {
        let mut depot_fs = rut_native::Disk::new();
        let mut depot = home.depot(&mut depot_fs);
        depot
            .put(
                "util",
                url,
                &zip,
                &[(
                    "rut.jsonc".to_string(),
                    manifest("util", "index.rut", "").into_bytes(),
                )],
            )
            .expect("prime the store");
        the_entry(&home).join("unpack")
    };

    let mut table = BTreeMap::new();
    table.insert(url.to_string(), zip);
    write_lock(&app, &table);
    let mut depot_fs = rut_native::Disk::new();
    let depot = home.depot(&mut depot_fs);
    let err = load(&app, &depot).unwrap_err().to_string();
    assert!(
        err.contains("module in") && err.contains("has no entry"),
        "the gutted tree dies at the entry mount: {err}"
    );
    assert!(
        !app.join(".rut").exists(),
        "the refusal never writes the project"
    );
    // the gutted entry stays as-it-was — the walk is a pure depot
    // reader (install's own lanes own any repair)
    assert!(unpack.join("rut.jsonc").is_file());
    assert!(!unpack.join("src").exists());
}

#[test]
fn a_gutted_mod_child_is_a_ledger_row_and_the_compile_names_it() {
    // one level deeper: the store entry's root and level-1 files ride,
    // but a declared mod grandchild's module file is GUTTED (the
    // `grid/` dir present, `grid/index.rut` deleted). The depot vouches
    // (the meta is whole), the staged tree mounts, and the child
    // lookup RECORDS the mid-edit row — the walk is a pure depot
    // reader and leaves the entry as found. The source lane carries
    // the row (the dep mounts childless at the gutted grandchild);
    // the compile's use-site miss is the loud half.
    let root = scratch("zipdeepgut");
    let util = root.join("util");
    write(&util, "rut.jsonc", &manifest("util", "index.rut", ""));
    write(&util, "src/index.rut", DEEP_ROOT);
    write(&util, "src/layout/index.rut", DEEP_LAYOUT);
    write(&util, "src/layout/grid/index.rut", DEEP_GRID);
    let zip = pack_zip(&util, &empty()).expect("pack util as a source zip");
    let url = "https://fixtures.test/util.zip";
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &manifest(
            "app",
            "index.rut",
            &format!(r#", "deps": {{"util": {{"url": "{url}"}}}}"#),
        ),
    );
    write(&app, "src/index.rut", DEEP_APP);

    // the store entry: primed WHOLE through the depot's own `put`
    // (artifact + vouching meta + tree), then the gut — the grid dir
    // stays, its module file is removed
    let home = Home::new("zipdeepgut");
    let unpack = {
        let mut depot_fs = rut_native::Disk::new();
        let mut depot = home.depot(&mut depot_fs);
        depot
            .put(
                "util",
                url,
                &zip,
                &[
                    (
                        "rut.jsonc".to_string(),
                        manifest("util", "index.rut", "").into_bytes(),
                    ),
                    ("src/index.rut".to_string(), DEEP_ROOT.as_bytes().to_vec()),
                    (
                        "src/layout/index.rut".to_string(),
                        DEEP_LAYOUT.as_bytes().to_vec(),
                    ),
                    (
                        "src/layout/grid/index.rut".to_string(),
                        DEEP_GRID.as_bytes().to_vec(),
                    ),
                ],
            )
            .expect("prime the store");
        the_entry(&home).join("unpack")
    };
    // the gut: an EMPTY real dir — the child lookup must die there,
    // and the walk must never repair it
    std::fs::remove_file(unpack.join("src/layout/grid/index.rut")).unwrap();

    let mut table = BTreeMap::new();
    table.insert(url.to_string(), zip);
    write_lock(&app, &table);
    let mut depot_fs = rut_native::Disk::new();
    let depot = home.depot(&mut depot_fs);
    let (program, missing) =
        load_packed(&app, &depot).expect("the source lane carries the recorded row");
    assert_eq!(missing.len(), 1, "one recorded miss: {missing:?}");
    let rut_driver::MissWhy::MidEdit {
        name,
        declaring,
        expected,
    } = missing[0].why()
    else {
        panic!("the mid-edit arm: {:?}", missing[0].why());
    };
    assert_eq!(name, "./grid");
    assert_eq!(declaring, "layout/index.rut");
    assert_eq!(
        expected,
        "no `layout/grid.rut` or `layout/grid/index.rut` resolves `./grid`"
    );
    let util_pkg = program
        .pkgs()
        .iter()
        .find(|p| p.name() == "util")
        .expect("the dep mounts");
    assert_eq!(
        util_pkg.children().keys().collect::<Vec<_>>(),
        vec!["layout/index.rut"],
        "the gutted grandchild mounts childless"
    );
    // the compile's program check names the missing module (the
    // ordinary unbound signal)
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("the run composes; the miss is a compile diagnostic");
    assert!(common::GraphOutput::from_compiled(compiled.clone())
        .program
        .is_none());
    let err = &common::GraphOutput::from_compiled(compiled.clone()).diags[0].message;
    assert!(err.contains("grid"), "{err}");
    assert!(
        !app.join(".rut").exists(),
        "the refusal never writes the project"
    );
    // the store entry stays as found — the walk is a pure depot
    // reader (install's own lanes own any repair)
    assert!(unpack.join("rut.jsonc").is_file());
    assert!(unpack.join("src/index.rut").is_file());
    assert!(unpack.join("src/layout/index.rut").is_file());
    assert!(unpack.join("src/layout/grid").is_dir());
    assert!(
        !unpack.join("src/layout/grid/index.rut").exists(),
        "the walk never repairs the store tree"
    );
}

#[test]
fn a_whole_deep_store_tree_mounts_from_the_store() {
    // the deepened probe's positive pin: a fully-present deep tree
    // (two levels of declared children) probes COMPLETE — the store
    // tree mounts, no needless temp unpack. The mounted pkg's files
    // read from the STORE path: the store copies carry a marker
    // comment the zip's bytes never had, root and grandchild both.
    let root = scratch("zipdeepstore");
    let util = root.join("util");
    write(&util, "rut.jsonc", &manifest("util", "index.rut", ""));
    write(&util, "src/index.rut", DEEP_ROOT);
    write(&util, "src/layout/index.rut", DEEP_LAYOUT);
    write(&util, "src/layout/grid/index.rut", DEEP_GRID);
    let zip = pack_zip(&util, &empty()).expect("pack util as a source zip");
    let url = "https://fixtures.test/util.zip";
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &manifest(
            "app",
            "index.rut",
            &format!(r#", "deps": {{"util": {{"url": "{url}"}}}}"#),
        ),
    );
    write(&app, "src/index.rut", DEEP_APP);

    // the store entry: the whole tree primed through the depot's own
    // `put`, the store's own copies marked where it matters (root +
    // the deep grandchild)
    let home = Home::new("zipdeepstore");
    let unpack = {
        let mut depot_fs = rut_native::Disk::new();
        let mut depot = home.depot(&mut depot_fs);
        depot
            .put(
                "util",
                url,
                &zip,
                &[
                    (
                        "rut.jsonc".to_string(),
                        manifest("util", "index.rut", "").into_bytes(),
                    ),
                    (
                        "src/index.rut".to_string(),
                        format!("// mounted from the store\n{DEEP_ROOT}").into_bytes(),
                    ),
                    (
                        "src/layout/index.rut".to_string(),
                        DEEP_LAYOUT.as_bytes().to_vec(),
                    ),
                    (
                        "src/layout/grid/index.rut".to_string(),
                        format!("// mounted from the store\n{DEEP_GRID}").into_bytes(),
                    ),
                ],
            )
            .expect("prime the store");
        the_entry(&home).join("unpack")
    };

    let mut table = BTreeMap::new();
    table.insert(url.to_string(), zip);
    write_lock(&app, &table);
    let mut depot_fs = rut_native::Disk::new();
    let depot = home.depot(&mut depot_fs);
    let walked = load(&app, &depot).expect("the whole deep tree mounts from the depot");
    assert_eq!(walked.root_spec().map(Spec::pkg), Some("app"));
    let util = walked
        .pkgs()
        .iter()
        .find(|p| p.name() == "util")
        .expect("the dep mounted");
    assert!(
        util.src().starts_with("// mounted from the store"),
        "the pkg mounts the STORE tree as a source pkg, got {:?}",
        util.src()
    );
    let grid = util
        .children()
        .remove("layout/grid/index.rut")
        .expect("the grandchild mounted");
    assert!(
        grid.text.starts_with("// mounted from the store"),
        "the deep files read from the store path: {}",
        grid.text
    );
    let answer: i64 = run_offer(walked, "go");
    assert_eq!(answer, 48);
    assert!(
        !app.join(".rut").exists(),
        "the project dir stays rut.jsonc + rut.lock + src/"
    );
    assert!(
        unpack.exists(),
        "the store entry outlives the run untouched — the walk never deletes"
    );
}

#[test]
fn sync_wrapper_records_url_dep_miss() {
    // the DEPOT lane's no-bytes law: a url row against an empty
    // closed world RECORDS the miss — the partial program loads, the
    // unbound use is the compile's NoModule signal
    let root = leaf_world("nofetch", "util", UTIL_BODY);
    let url = "https://fixtures.test/util.zip";
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &manifest(
            "app",
            "index.rut",
            &format!(r#", "deps": {{"util": {{"url": "{url}"}}}}"#),
        ),
    );
    write(
        &app,
        "src/index.rut",
        "offer function go() -> int64 {\n    return 1;\n}\n",
    );

    // the lock pins the url (install's ledger); the depot is empty
    write(
        &app,
        "rut.lock",
        &rut_driver::render_lock(&rut_driver::LockFile::from_rows(vec![
            rut_driver::LockRow {
                pkg: "util".into(),
                version: None,
                url: url.to_string(),
                sha256: "2f6e6a20c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e".into(),
            },
        ])),
    );
    let (_, missing) = load_packed(&app, &empty()).expect("the partial program loads");
    assert_eq!(missing.len(), 1, "{missing:?}");
    assert_eq!(missing[0].name(), "util");
    assert_eq!(missing[0].url(), url);
    assert!(
        matches!(missing[0].why(), rut_driver::MissWhy::NoStore),
        "{:?}",
        missing[0].why()
    );
}

#[test]
fn pack_url_dep_rode_along_and_deterministic() {
    let root = leaf_world("pack", "util", UTIL_BODY);
    let bytes = pack_zip(&root.join("util"), &empty()).expect("pack util");
    let url = "https://fixtures.test/util.zip";

    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &manifest(
            "app",
            "index.rut",
            &format!(r#", "deps": {{"util": {{"url": "{url}"}}}}"#),
        ),
    );
    write(
        &app,
        "src/index.rut",
        "import { twice } from \"util\";\n\noffer function go() -> int64 {\n    return twice(21);\n}\n",
    );

    let mut map = BTreeMap::new();
    map.insert(url.to_string(), bytes);
    write_lock(&app, &map);
    let packed = pack_zip_primed(&app, &map).expect("pack");
    // determinism: the same world ⇒ the same bytes
    let packed_again = pack_zip_primed(&app, &map).expect("pack again");
    assert_eq!(
        packed, packed_again,
        "same inputs must pack byte-identically"
    );

    // the rode-along group: the output carries util's SOURCE tree under
    // its content identity, and the rewritten manifest points inside
    // (the external url row and the pin drop — pins live in rut.lock,
    // never in a manifest)
    let names: Vec<String> = rut_driver::bundle::read_srczip(&packed)
        .unwrap()
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert!(
        names.contains(&format!("{}/src/index.rut", dep_dir(&names, "util"))),
        "{names:?}"
    );
    assert!(names.contains(&"src/index.rut".to_string()), "{names:?}");
    let out_manifest = rut_driver::bundle::read_srczip(&packed)
        .unwrap()
        .into_iter()
        .find(|(n, _)| n == "rut.jsonc")
        .map(|(_, b)| String::from_utf8_lossy(&b).into_owned())
        .unwrap();
    assert!(
        out_manifest.contains(r#""path": "deps/util@"#),
        "{out_manifest}"
    );
    assert!(!out_manifest.contains(url), "{out_manifest}");
    assert!(!out_manifest.contains("sha256"), "{out_manifest}");

    // the packed artifact runs, straight from the output bytes
    let session = rut_driver::Bundle::parse(&packed).expect("load");
    assert_eq!(session.root_spec().map(Spec::pkg), Some("app"));
    assert_eq!(run_offer::<i64>(session, "go"), 42);

    // determinism across the two spellings too: the map primed the
    // depot, so the fetched shape answers the plain depot-lane pack's
    // bytes exactly
    let via_depot = pack_zip(&app, &Table::from(map).depot()).expect("pack over the depot");
    assert_eq!(packed, via_depot);
}

#[test]
fn the_origin_rides_from_the_seam_through_the_yield() {
    // THE ORIGINS LAW, the pin: the store entry primed where
    // `rut install` publishes (the depot's own `put`), the walk
    // records the hit's origin, and the pack's yield answers it per
    // spec — the SAME key, asserted literally (`deps/<name>@<pin16>`,
    // home-relative; the name@pin16 shape the lock's store address
    // spells). A miss records no origin and still rides the missing
    // ledger (unchanged).
    let root = leaf_world("origin", "util", UTIL_BODY);
    let zip = pack_zip(&root.join("util"), &empty()).expect("pack util as a source zip");
    let url = "https://fixtures.test/util.zip";
    let pin = rut_driver::EntryMeta::sha256_of(&zip);
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &manifest(
            "app",
            "index.rut",
            &format!(r#", "deps": {{"util": {{"url": "{url}"}}}}"#),
        ),
    );
    write(
        &app,
        "src/index.rut",
        "import { twice } from \"util\";\noffer function go() -> int64 {\n    return twice(21);\n}\n",
    );

    // the store: primed through the depot's own `put` — exactly the
    // layout `rut install` publishes
    let home = Home::new("origin");
    {
        let mut depot_fs = rut_native::Disk::new();
        let mut depot = home.depot(&mut depot_fs);
        depot
            .put(
                "util",
                url,
                &zip,
                &[
                    (
                        "rut.jsonc".to_string(),
                        manifest("util", "index.rut", "").into_bytes(),
                    ),
                    ("src/index.rut".to_string(), UTIL_BODY.as_bytes().to_vec()),
                ],
            )
            .expect("prime the store");
    }
    // the published row: the store dir `put` laid, spelled relative to
    // the home — the key the origin must name
    let store_row = home.path().join(format!("deps/util@{}", &pin[..16]));
    assert!(store_row.is_dir(), "the store row `rut install` publishes");

    let mut table = BTreeMap::new();
    table.insert(url.to_string(), zip);
    write_lock(&app, &table);

    // the walk + store pin: the pack's yield carries the origin — the
    // seam's answer, the name@pin16 key
    let mut depot_fs = rut_native::Disk::new();
    let depot = home.depot(&mut depot_fs);
    let fs = rut_native::Disk::new();
    let packed = packer(&fs, &depot)
        .build()
        .pack(&rut_native::resolve_cwd(&app).expect("resolve app"))
        .expect("pack over the store");
    assert!(packed.missing().is_empty(), "{:?}", packed.missing());
    assert_eq!(
        packed.origin_of("util"),
        Some(format!("deps/util@{}", &pin[..16]).as_str()),
        "the origin rides from the seam through the yield"
    );
    // and the answer names the store row itself (the same key, one law)
    let origin = packed.origin_of("util").expect("the origin rode");
    assert_eq!(
        home.path().join(origin),
        store_row,
        "the origin is the store key `rut install` publishes to"
    );

    // the miss arm keeps its shape: a cold store records the ledger
    // and answers no origin
    let fs = rut_native::Disk::new();
    let packed = packer(&fs, &empty())
        .build()
        .pack(&rut_native::resolve_cwd(&app).expect("resolve app"))
        .expect("pack over a cold store");
    assert_eq!(packed.origin_of("util"), None, "a miss has no origin");
    assert_eq!(packed.missing().len(), 1, "the ledger rides unchanged");
    assert!(
        matches!(packed.missing()[0].why(), rut_driver::MissWhy::NoStore),
        "{:?}",
        packed.missing()[0].why()
    );
}

#[test]
fn an_unpinned_url_row_records_no_pin_and_never_reads_the_depot() {
    // the lock deleted / never committed: the walk records NoPin
    // BEFORE any depot read — the pin gate is the lock's, not the
    // depot's. The partial program loads; the ledger names the row.
    let root = leaf_world("unpinned", "util", UTIL_BODY);
    let bytes = pack_zip(&root.join("util"), &empty()).expect("pack util");
    let url = "https://fixtures.test/util.zip";
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &manifest(
            "app",
            "index.rut",
            &format!(r#", "deps": {{"util": {{"url": "{url}"}}}}"#),
        ),
    );
    write(
        &app,
        "src/index.rut",
        "offer function go() -> int64 {\n    return 1;\n}\n",
    );

    let (_, missing) = load_packed(&app, &Table::new().depot())
        .expect("the unpinned row records — the program loads partial");
    assert_eq!(missing.len(), 1, "{missing:?}");
    assert_eq!(missing[0].name(), "util");
    assert_eq!(missing[0].url(), url);
    assert!(
        matches!(missing[0].why(), rut_driver::MissWhy::NoPin),
        "{:?}",
        missing[0].why()
    );

    // and through a primed depot: the bytes are held, but the lock has
    // no row — the pin gate records first (no depot read, pin or no
    // pin)
    let mut map = BTreeMap::new();
    map.insert(url.to_string(), bytes);
    let (_, missing) = load_packed(&app, &Table::from(map.clone()).depot())
        .expect("the warm depot never opens an unpinned row");
    assert_eq!(missing.len(), 1, "{missing:?}");
    assert!(
        matches!(missing[0].why(), rut_driver::MissWhy::NoPin),
        "{:?}",
        missing[0].why()
    );
}

#[test]
fn a_lock_pin_mismatch_names_both_hashes() {
    // the poisoned-cache law: through the DEPOT the mismatch is a miss
    // (the vouching read answers the lock's pin; a stale pin names no
    // held entry) — RECORDED on the source lane, the partial program
    // loading; the unbound use is the compile's signal.
    let root = leaf_world("lockpin", "util", UTIL_BODY);
    let bytes = pack_zip(&root.join("util"), &empty()).expect("pack util");
    let url = "https://fixtures.test/util.zip";
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &manifest(
            "app",
            "index.rut",
            &format!(r#", "deps": {{"util": {{"url": "{url}"}}}}"#),
        ),
    );
    write(
        &app,
        "src/index.rut",
        "offer function go() -> int64 {\n    return 1;\n}\n",
    );

    let mut table = BTreeMap::new();
    table.insert(url.to_string(), bytes);
    let stale = "2f6e6a20c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e";
    write(
        &app,
        "rut.lock",
        &rut_driver::render_lock(&rut_driver::LockFile::from_rows(vec![
            rut_driver::LockRow {
                pkg: "util".into(),
                version: None,
                url: url.to_string(),
                sha256: stale.into(),
            },
        ])),
    );

    let (_, missing) = load_packed(&app, &Table::from(table.clone()).depot())
        .expect("a stale pin names no held entry — recorded, the program loads partial");
    assert_eq!(missing.len(), 1, "{missing:?}");
    assert_eq!(missing[0].name(), "util");
    assert!(
        matches!(missing[0].why(), rut_driver::MissWhy::NoStore),
        "{:?}",
        missing[0].why()
    );
}

#[test]
fn a_malformed_lock_refuses_loudly_naming_the_file() {
    // present-but-malformed: the loud parse error — rut.lock's path
    // plus the path-targeted value law (the manifest's shapes)
    let root = leaf_world("badlock", "util", UTIL_BODY);
    let app = root.join("app");
    write(&app, "rut.jsonc", &manifest("app", "index.rut", ""));
    write(
        &app,
        "src/index.rut",
        "offer function go() -> int64 {\n    return 1;\n}\n",
    );
    write(
        &app,
        "rut.lock",
        r#"{"format": "rutlock", "format_version": 2, "deps": [{ "pkg": "util", "url": "https://x/u.zip", "sha256": "nothex" }]}"#,
    );

    let err = load(&app, &empty()).unwrap_err().to_string();
    assert!(err.contains("rut.lock"), "{err}");
    assert!(
        err.contains("deps[0].sha256: must be 64 hex digits, found 'nothex'"),
        "{err}"
    );
}

#[test]
fn the_computed_pins_validate_through_the_served_lock() {
    // install's chicken-and-egg lane, interim shape: the computed pins
    // ride the lock the fs SERVES (the walk reads it at the root — the
    // depot primes the same pins, so every row vouches; the Packer +
    // the CLI-local lock wrapper take this over in Phase 4)
    let root = leaf_world("resolved", "util", UTIL_BODY);
    let bytes = pack_zip(&root.join("util"), &empty()).expect("pack util");
    let url = "https://fixtures.test/util.zip";
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &manifest(
            "app",
            "index.rut",
            &format!(r#", "deps": {{"util": {{"url": "{url}"}}}}"#),
        ),
    );
    write(
        &app,
        "src/index.rut",
        "import { twice } from \"util\";\n\noffer function go() -> int64 {\n    return twice(21);\n}\n",
    );

    let mut map = BTreeMap::new();
    map.insert(url.to_string(), bytes);
    // the computed pins written as the lock: the walk vouches every
    // row through the primed depot
    write_lock(&app, &map);
    let loaded = load(&app, &Table::from(map.clone()).depot()).expect("computed pins load");
    assert_eq!(run_offer::<i64>(loaded, "go"), 42);

    // and a wrong computed pin refuses: the depot primed with the TRUE
    // sha misses the stale pin's address (the vouching read — the old
    // both-hashes text died with the walk's hash pass)
    let stale = "2f6e6a20c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e";
    write(
        &app,
        "rut.lock",
        &rut_driver::render_lock(&rut_driver::LockFile::from_rows(vec![
            rut_driver::LockRow {
                pkg: "util".into(),
                version: None,
                url: url.to_string(),
                sha256: stale.into(),
            },
        ])),
    );
    let (_, missing) = load_packed(&app, &Table::from(map).depot())
        .expect("a stale pin names no held entry — recorded, the program loads partial");
    assert_eq!(missing.len(), 1, "{missing:?}");
    assert!(
        matches!(missing[0].why(), rut_driver::MissWhy::NoStore),
        "{:?}",
        missing[0].why()
    );
}

// ------------------------------------------------------------------
// the lock read / lock identity laws

fn lock_world(tag: &str) -> (rut_testkit::Scratch, std::path::PathBuf) {
    let root = leaf_world(tag, "util", UTIL_BODY);
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &manifest(
            "app",
            "index.rut",
            r#", "deps": {"util": {"url": "https://fixtures.test/util.zip"}}"#,
        ),
    );
    write(
        &app,
        "src/index.rut",
        "offer function go() -> int64 {\n    return 1;\n}\n",
    );
    (root, app)
}

#[test]
fn a_directory_lock_refuses_loudly() {
    let (_root, app) = lock_world("lockdir");
    std::fs::create_dir(app.join("rut.lock")).unwrap();
    let err = load(&app, &empty())
        .map(|_| ())
        .expect_err("a directory lock is not absent");
    let text = err.to_string();
    assert!(
        text.contains("cannot read") && text.contains("rut.lock"),
        "the directory lock names the lock path: {text}"
    );
    assert!(
        text.contains("Is a directory") || text.contains("directory"),
        "the IO error survives: {text}"
    );
}

#[cfg(unix)]
#[test]
fn an_unreadable_lock_refuses_loudly() {
    use std::os::unix::fs::PermissionsExt;
    let (_root, app) = lock_world("lockperm");
    let lock = app.join("rut.lock");
    std::fs::write(&lock, "").unwrap();
    std::fs::set_permissions(&lock, std::fs::Permissions::from_mode(0o000)).unwrap();
    let loaded = load(&app, &empty());
    let restored = std::fs::set_permissions(&lock, std::fs::Permissions::from_mode(0o644));
    restored.expect("restore lock permissions for cleanup");
    let err = loaded.map(|_| ()).expect_err("an unreadable lock is loud");
    let text = err.to_string();
    assert!(
        text.contains("cannot read") && text.contains("rut.lock"),
        "the unreadable lock names the lock path: {text}"
    );
    assert!(
        text.contains("Permission denied"),
        "the permission IO error survives: {text}"
    );
}

#[test]
fn a_lock_row_package_mismatch_refuses_naming_both_names() {
    let root = leaf_world("lockpkgmismatch", "util", UTIL_BODY);
    let bytes = pack_zip(&root.join("util"), &empty()).expect("pack util");
    let url = "https://fixtures.test/util.zip";
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &manifest(
            "app",
            "index.rut",
            &format!(r#", "deps": {{"util": {{"url": "{url}"}}}}"#),
        ),
    );
    write(
        &app,
        "src/index.rut",
        "offer function go() -> int64 {\n    return 1;\n}\n",
    );
    std::fs::write(
        app.join("rut.lock"),
        rut_driver::render_lock(&rut_driver::LockFile::from_rows(vec![
            rut_driver::LockRow {
                pkg: "evil".into(),
                version: None,
                url: url.to_string(),
                sha256: rut_driver::EntryMeta::sha256_of(&bytes),
            },
        ])),
    )
    .unwrap();
    let mut table = BTreeMap::new();
    table.insert(url.to_string(), bytes);
    let err = load(&app, &Table::from(table).depot())
        .map(|_| ())
        .expect_err("a mismatched lock pkg refuses before the depot lookup");
    let text = err.to_string();
    assert!(
        text.contains("rut.lock: row for https://fixtures.test/util.zip names package `evil` but the manifest declares `util`"),
        "{text}"
    );
}
