//! Path loading — module directories (`rut.jsonc`) and `.rutbundle`
//! archives: a bundle is the COMPILED contract (wire 13 — `mod.rutc`
//! binaries plus scope ledger plus `deps/` identity groups), and the
//! refusals gate it (version, corruption, missing groups).

use std::path::Path;

mod common;
use common::{dep_dir, empty, load_path, pack_bin, pack_zip, pkg_named};

use rut_driver::Mode;

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
#[allow(dead_code)] // not every suite in this file needs both lanes
fn compiled(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src, Mode::Impl).build())
            .build()
            .compile(),
    )
}

/// [`compiled`] with calc offered: core auto-rides, `calc` is an
/// ordinary pkg).
#[allow(dead_code)]
fn compiled_std(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            // the root DECLARES its calc use (the structural form; the
            // offer stays the walked tree pkg)
            .bundle(
                rut_driver::Bundle::builder()
                    .pkg(
                        rut_driver::Pkg::builder(spec, src, Mode::Impl)
                            .manifest(rut_driver::Manifest::lib(spec, &["calc_host"]))
                            .build(),
                    )
                    .pkg(
                        rut_native::tree_pkg("calc_host")
                            .expect("the toolchain tree's rut/calc_host"),
                    )
                    .build(),
            )
            .entrypoint(spec)
            .build()
            .compile(),
    )
}

#[allow(dead_code)]
fn graph_of(c: Result<rut_driver::Compiled, rut_driver::RunError>) -> rut_driver::GraphOutput {
    match c {
        Ok(c) => c.graph,
        Err(e) => rut_driver::GraphOutput {
            diags: vec![rut_lexer::diag::Diag::new(
                rut_lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

fn make_dir_manifest() -> String {
    // bundle-shaped: the keys a `rut pack` needs are already there,
    // and directory loading ignores them (layout 13 — the packer
    // stamps 13 and the loader reads 13 ONLY; every other version —
    // 11, 12, anything — refuses with the re-pack recipe)
    r#"{"name": "mod"}"#.to_string()
}

/// A one-file module in a temp dir (one directory, one entry file).
fn make_dir(base: &Path) -> std::path::PathBuf {
    let dir = base.join("mod");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rut.jsonc"), make_dir_manifest()).unwrap();

    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("src/mod.rut"),
        "pub fn seven() -> i32 { return 7; }\nfn main() -> i32 { return seven(); }\n",
    )
    .unwrap();
    dir
}

fn linked_binary(loaded: &rut_driver::Bundle) -> Vec<u8> {
    let mut program = rut_driver::Bundle::builder();
    for p in loaded.pkgs().iter().cloned() {
        program = program.pkg(p);
    }
    let root = loaded.root().to_string();
    let g = rut_driver::Session::builder()
        .bundle(program.build())
        .entrypoint(&root)
        .build()
        .compile()
        .expect("compile the walk");
    assert!(g.graph.diags.is_empty(), "{:?}", g.graph.diags);
    rut_core::binary::encode(&g.graph.program.expect("linked program"))
}

#[test]
fn bundle_round_trip_matches_the_directory() {
    let base = rut_testkit::Scratch::new("bundle-test");
    let dir = make_dir(&base);

    // the directory form
    let loaded = load_path(&dir, &empty()).unwrap();
    let from_dir = linked_binary(&loaded);

    // the packed form: same sources, same linked bytes
    let bytes = pack_bin(&dir, &empty()).unwrap();
    let bundle_path = base.join("mod.rutbundle");
    std::fs::write(&bundle_path, &bytes).unwrap();
    let loaded = load_path(&bundle_path, &empty()).unwrap();
    let from_bundle = linked_binary(&loaded);
    assert_eq!(from_dir, from_bundle, "dir and bundle compile identically");

    // dispatch agrees on both forms
    let s1 = load_path(&dir, &empty()).unwrap();
    let s2 = load_path(&bundle_path, &empty()).unwrap();
    assert_eq!(linked_binary(&s1), from_dir);
    assert_eq!(linked_binary(&s2), from_dir);
}

#[test]
fn in_memory_bytes_load_without_a_file() {
    let base = rut_testkit::Scratch::new("bundle-mem");
    let dir = make_dir(&base);
    let bytes = pack_bin(&dir, &empty()).unwrap();
    let loaded = rut_driver::Bundle::parse(&bytes).unwrap();
    assert_eq!(loaded.root(), "mod");
    // the root mounts as a compiled body — the decoded `.rutc` (no
    // source text rides it)
    assert!(
        pkg_named(&loaded, "mod").src().is_empty(),
        "the root mounts as the decoded `.rutc` binary"
    );
    let mut program = rut_driver::Bundle::builder();
    for p in loaded.pkgs().iter().cloned() {
        program = program.pkg(p);
    }
    let root = loaded.root().to_string();
    let compiled = rut_driver::Session::builder()
        .bundle(program.build())
        .entrypoint(&root)
        .build()
        .compile()
        .unwrap();
    assert!(compiled.graph.program.is_some());
}

#[test]
fn a_single_file_child_mounts_beside_the_declaring_file_in_the_zip_lane() {
    // F51's law over the wire: a carried tree's child mounts at the
    // SINGLE-FILE spelling `tool.rut` beside the declaring root (the
    // `mods.rs` `child_probes` law), never in a directory named after
    // the parent's mod path — so `mod tool;` mounts `tool.rut` and
    // records it by the display law's form. The shape rides the
    // source-zip dep lane: the staged tree mounts over the entries
    // view of the same dir lane (a compiled group's tree rides the
    // rows envelope instead, whose records are dir-form by the rows
    // law).
    let base = rut_testkit::Scratch::new("bundle-loose");
    let dep = base.join("dep");
    std::fs::create_dir_all(&dep).unwrap();
    std::fs::write(dep.join("rut.jsonc"), r#"{"name": "dep"}"#).unwrap();
    std::fs::create_dir_all(dep.join("src")).unwrap();
    std::fs::write(
        dep.join("src/mod.rut"),
        "mod tool;\nuse tool::{ three };\npub fn go() -> i32 { return three(); }\n",
    )
    .unwrap();
    std::fs::write(
        dep.join("src/tool.rut"),
        "pub fn three() -> i32 { return 3; }\n",
    )
    .unwrap();
    let zip = pack_zip(&dep, &empty()).expect("pack the dep as a source zip");
    let url = "https://fixtures.test/dep.zip";

    let app = base.join("app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        app.join("rut.jsonc"),
        format!(r#"{{"name": "app", "deps": {{"dep": {{"url": "{url}"}}}}}}"#),
    )
    .unwrap();
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(
        app.join("src/mod.rut"),
        "use dep::{go};\nentry fn main() -> i32 { return go(); }\n",
    )
    .unwrap();
    let mut table = std::collections::BTreeMap::new();
    table.insert(url.to_string(), zip);
    common::write_lock(&app, &table);

    let loaded =
        common::load(&app, &common::Table::from(table).depot()).expect("the zip dep mounts");
    let dep_pkg = common::pkg_named(&loaded, "dep");
    assert_eq!(dep_pkg.children().keys().collect::<Vec<_>>(), vec!["tool"]);
    assert_eq!(
        dep_pkg.children()["tool"].file,
        "tool.rut",
        "the single-file twin's record is its own name beside the declaring file"
    );
}

#[test]
fn refusals() {
    let base = rut_testkit::Scratch::new("bundle-ref");
    let src = "entry fn main() -> i32 { return 7; }\n".as_bytes();

    // no rut.jsonc entry at all
    let not_a_bundle = rut_driver::bundle::write_bundle(&[("x.rut".into(), src.to_vec())]).unwrap();
    let err = rut_driver::Bundle::parse(&not_a_bundle)
        .unwrap_err()
        .to_string();
    assert!(err.contains("rut.jsonc"), "{err}");

    // anything outside wire 13 refuses at the one-line version gate —
    // the same refusal an OLDER loader applies to a version it
    // does not know, before reading anything else (refuse, never
    // guess). ONE uniform re-pack recipe: the old wires (11 included —
    // the old lane is gone), the reserved band, anything.
    for v in [1u64, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 99, 100] {
        let manifest = format!(
            r#"{{"format": "rutbundle", "format_version": {v}, "name": "x", "entry": {{"lib": "./x.rut"}}}}"#
        );
        let old = rut_driver::bundle::write_bundle(&[
            ("rut.jsonc".into(), manifest.as_bytes().to_vec()),
            ("x.rut".into(), src.to_vec()),
        ])
        .unwrap();
        let err = rut_driver::Bundle::parse(&old).unwrap_err().to_string();
        assert!(err.contains("entry.lib: repealed"), "{err}");
    }

    // the same matrix with a CURRENT manifest body: the version gate
    // is the one refusal left
    for v in [1u64, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 99, 100] {
        let manifest = format!(
            r#"{{"format": "rutbundle", "format_version": {v}, "name": "x", "entry": {{"type": "./x.d.rut"}}}}"#
        );
        let old = rut_driver::bundle::write_bundle(&[
            ("rut.jsonc".into(), manifest.as_bytes().to_vec()),
            ("x.rut".into(), src.to_vec()),
        ])
        .unwrap();
        let err = rut_driver::Bundle::parse(&old).unwrap_err().to_string();
        assert!(err.contains("format_version"), "{err}");
        assert!(err.contains("reads bundle format_version 13 only"), "{err}");
        assert!(err.contains("re-pack the directory"), "{err}");
    }

    // a manifest riding under the retired ENTRY NAME falls to the
    // generic refusal: the reader routes on `rut.jsonc` only — no
    // `rut.jsonc` entry, not a rut bundle
    let old_name = rut_driver::bundle::write_bundle(&[
        (
            "rut.json".into(),
            br#"{"format": "rutbundle", "format_version": 11, "name": "x", "entry": {"lib": "./x.rut"}}"#
                .to_vec(),
        ),
        ("x.rut".into(), src.to_vec()),
    ])
    .unwrap();
    let err = rut_driver::Bundle::parse(&old_name)
        .unwrap_err()
        .to_string();
    assert!(err.contains("no `rut.jsonc` entry"), "{err}");
    assert!(err.contains("not a rut bundle"), "{err}");

    // missing `format = "rutbundle"`
    let manifest = r#"{"format_version": 13, "name": "x"}"#;
    let no_format = rut_driver::bundle::write_bundle(&[
        ("rut.jsonc".into(), manifest.as_bytes().to_vec()),
        ("x.rut".into(), src.to_vec()),
    ])
    .unwrap();
    let err = rut_driver::Bundle::parse(&no_format)
        .unwrap_err()
        .to_string();
    assert!(err.contains("rutbundle"), "{err}");

    // corruption: flip a payload byte, the CRC check fires (gate 1 —
    // before any manifest is read)
    let dir = make_dir(&base);
    let mut bytes = pack_bin(&dir, &empty()).unwrap();
    let at = 30 + make_dir_manifest().len();
    bytes[at] ^= 0x01;
    let err = rut_driver::Bundle::parse(&bytes).unwrap_err().to_string();
    assert!(err.contains("CRC"), "{err}");

    // a pack whose declared surface file is missing refuses loudly
    // (the surface is a lib pkg's declared `entry.type` — a doc surface;
    // no host rows: those live only in `type = "host"` pkgs)
    let dir = make_dir(&base);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("src/surface.d.rut"),
        "/// the pkg's surface doc.\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("rut.jsonc"),
        r#"{"name": "mod", "entry": {"type": "./surface.d.rut"}}"#,
    )
    .unwrap();
    std::fs::remove_file(dir.join("src/surface.d.rut")).unwrap();
    let err = pack_bin(&dir, &empty()).unwrap_err().to_string();
    assert!(err.contains("surface.d.rut"), "{err}");

    // a loose .rut file is not a path-form module
    let loose = base.join("loose.rut");
    std::fs::write(&loose, src).unwrap();
    assert!(load_path(&loose, &empty()).is_err());
}

#[test]
fn the_declared_kind_dispatches_in_bundle_groups_too() {
    // the bundle-group twins of the directory loader's kind dispatch:
    // a lib group whose surface declares host fns refuses at load
    // (the lib-surface law), and a surface-only lib group mounts as a
    // decl unit
    let base = rut_testkit::Scratch::new("bundle-kind");

    // the dep `s`: a HOST pkg (declared), packable as a source group
    let s = base.join("s");
    std::fs::create_dir_all(&s).unwrap();
    std::fs::write(
        s.join("rut.jsonc"),
        r#"{"name": "s", "type": "host", "entry": {"type": "./s.d.rut"}}"#,
    )
    .unwrap();
    std::fs::create_dir_all(s.join("src")).unwrap();
    std::fs::write(s.join("src/s.d.rut"), "pub host fn ping(x: i32) -> i32;\n").unwrap();
    // the consumer: m (+ transitively s)
    let m = base.join("m");
    std::fs::create_dir_all(&m).unwrap();
    std::fs::write(
        m.join("rut.jsonc"),
        r#"{"name": "main", "deps": {"s": {"path": "../s"}}}"#,
    )
    .unwrap();
    std::fs::create_dir_all(m.join("src")).unwrap();
    std::fs::write(
        m.join("src/mod.rut"),
        "entry fn main() -> i32 { return 7; }\n",
    )
    .unwrap();

    let bytes = pack_bin(&m, &empty()).unwrap();

    // TWIN 1 — the same group re-spelled `type = "lib"` (and nothing
    // else changed): the surface rides the LIB arm at load, and its
    // host rows refuse, naming the fix. The twin packs FRESH — a
    // doctored in-archive manifest would refuse earlier, at the
    // fingerprint-over-content law (the dirname would no longer hash
    // to its group).
    let s_lib = base.join("s_lib");
    std::fs::create_dir_all(&s_lib).unwrap();
    std::fs::write(
        s_lib.join("rut.jsonc"),
        r#"{"name": "s", "type": "lib", "entry": {"type": "./s.d.rut"}}"#,
    )
    .unwrap();
    std::fs::create_dir_all(s_lib.join("src")).unwrap();
    std::fs::write(
        s_lib.join("src/s.d.rut"),
        "pub host fn ping(x: i32) -> i32;\n",
    )
    .unwrap();
    let m_lib = base.join("m_lib");
    std::fs::create_dir_all(&m_lib).unwrap();
    std::fs::write(
        m_lib.join("rut.jsonc"),
        r#"{"name": "main", "deps": {"s": {"path": "../s_lib"}}}"#,
    )
    .unwrap();

    std::fs::create_dir_all(m_lib.join("src")).unwrap();
    std::fs::write(
        m_lib.join("src/mod.rut"),
        "entry fn main() -> i32 { return 7; }\n",
    )
    .unwrap();
    let lib_bytes = pack_bin(&m_lib, &empty());
    let err = lib_bytes.unwrap_err().to_string();
    assert!(err.contains("s.d.rut"), "{err}");
    assert!(err.contains("`host fn ping`"), "{err}");
    assert!(err.contains("`type = \"host\"`"), "{err}");

    // TWIN 2 — the surface-only dev state packs and loads as a decl
    // unit: a lib dep with a clean surface and no body
    let s2 = base.join("s2");
    std::fs::create_dir_all(&s2).unwrap();
    std::fs::write(
        s2.join("rut.jsonc"),
        r#"{"name": "s", "type": "lib", "entry": {"type": "./s.d.rut"}}"#,
    )
    .unwrap();
    std::fs::create_dir_all(s2.join("src")).unwrap();
    std::fs::write(
        s2.join("src/s.d.rut"),
        "/// documented surface, no body yet.\n",
    )
    .unwrap();
    let m2 = base.join("m2");
    std::fs::create_dir_all(&m2).unwrap();
    std::fs::write(
        m2.join("rut.jsonc"),
        r#"{"name": "main", "deps": {"s": {"path": "../s2"}}}"#,
    )
    .unwrap();
    std::fs::create_dir_all(m2.join("src")).unwrap();
    std::fs::write(
        m2.join("src/mod.rut"),
        "entry fn main() -> i32 { return 7; }\n",
    )
    .unwrap();
    let dev_bytes = pack_bin(&m2, &empty()).unwrap();
    let session = rut_driver::Bundle::parse(&dev_bytes).unwrap();
    let sf = pkg_named(&session, "s");
    assert_eq!(
        sf.mode(),
        rut_driver::Mode::Decl,
        "the surface-only group is a decl unit: {:?}",
        sf.mode()
    );
    let g = rut_driver::Session::builder()
        .bundle(session.clone())
        .build()
        .compile()
        .unwrap();
    assert!(g.graph.diags.is_empty(), "{:?}", g.graph.diags);
    assert!(g.graph.program.is_some());

    // and the declared host spelling still mounts as a host body (the
    // kind is honored from the field, pack to load — the ctx
    // partitions the rows under the pkg's bare-name scope)
    let session = rut_driver::Bundle::parse(&bytes).unwrap();
    assert!(rut_driver::Bundle::builder()
        .pkg(pkg_named(&session, "s").clone())
        .build()
        .host_pkg_ctx()
        .is_mounted("s"));
}

#[test]
fn packs_the_dep_graph_and_loads_it_by_name() {
    // a bundle embeds the whole `[deps]` closure — linkable pkgs as
    // compiled groups, host pkgs as source groups — and the loader
    // resolves groups by NAME (the deps' `path` keys are directory-time
    // only)
    let base = rut_testkit::Scratch::new("bundle-deps");

    // the dep: a linkable source pkg → a compiled group
    let m = base.join("m");
    std::fs::create_dir_all(&m).unwrap();
    std::fs::write(m.join("rut.jsonc"), r#"{"name": "m"}"#).unwrap();
    std::fs::create_dir_all(m.join("src")).unwrap();
    std::fs::write(
        m.join("src/mod.rut"),
        "pub fn four() -> i32 { return 4; }\n",
    )
    .unwrap();
    // the dep's dep: a host pkg (declaration-only surface) → source
    let s = base.join("s");
    std::fs::create_dir_all(&s).unwrap();
    std::fs::write(
        s.join("rut.jsonc"),
        r#"{"name": "s", "type": "host", "entry": {"type": "./s.d.rut"}}"#,
    )
    .unwrap();
    std::fs::create_dir_all(s.join("src")).unwrap();
    std::fs::write(s.join("src/s.d.rut"), "pub host fn ping(x: i32) -> i32;\n").unwrap();
    // m uses s
    std::fs::write(
        m.join("rut.jsonc"),
        r#"{"name": "m", "deps": {"s": {"path": "../s"}}}"#,
    )
    .unwrap();

    // the consumer: m (+ transitively s)
    let main = base.join("consumer");
    std::fs::create_dir_all(&main).unwrap();
    std::fs::write(
        main.join("rut.jsonc"),
        r#"{"name": "main", "deps": {"m": {"path": "../m"}}}"#,
    )
    .unwrap();

    std::fs::create_dir_all(main.join("src")).unwrap();
    std::fs::write(
        main.join("src/mod.rut"),
        "use m::{ four };\nentry fn main() -> i32 { return four(); }\n",
    )
    .unwrap();

    let bytes = pack_bin(&main, &empty()).unwrap();
    let entries = rut_driver::bundle::parse_bundle(&bytes).unwrap();
    // v12: the root's own files at the archive root (canonical names —
    // the GENERATED declaration entry beside the binary), each dep
    // group under its content identity (a compiled group rides its own
    // generated entry; the host group its consolidated one)
    let names: Vec<String> = entries.iter().map(|(n, _)| n.clone()).collect();
    let m_dir = dep_dir(&names, "m");
    let s_dir = dep_dir(&names, "s");
    let mut sorted = names.clone();
    sorted.sort();
    let mut want = vec![
        "mod.d.rut".to_string(),
        "mod.rutc".to_string(),
        "rut.jsonc".to_string(),
        "rut.scopes".to_string(),
        format!("{m_dir}/mod.d.rut"),
        format!("{m_dir}/mod.rutc"),
        format!("{m_dir}/rut.jsonc"),
        format!("{s_dir}/mod.d.rut"),
        format!("{s_dir}/rut.jsonc"),
    ];
    want.sort();
    assert_eq!(
        sorted, want,
        "the closure rides compiled, the host pkg as source, all under deps/<identity>/"
    );

    // determinism with deps too
    assert_eq!(
        bytes,
        pack_bin(&main, &empty()).unwrap(),
        "same dir => byte-identical bundle"
    );

    // the packed form compiles like the directory form
    let bundle = base.join("main.rutbundle");
    std::fs::write(&bundle, &bytes).unwrap();
    let session = load_path(&bundle, &empty()).unwrap();
    assert_eq!(session.root(), "main");
    assert!(
        pkg_named(&session, "main").src().is_empty(),
        "m mounted as a compiled body"
    );
    let sf = pkg_named(&session, "s");
    // the host pkg rode along as a host body — its rows mount under
    // the pkg's bare-name scope
    assert!(
        rut_driver::Bundle::builder()
            .pkg(sf.clone())
            .build()
            .host_pkg_ctx()
            .is_mounted("s"),
        "the host pkg rode along as a host body"
    );
    // the first-mount edge + the structural manifest: the ARCHIVE ROOT
    // pulls its groups (they mount under the root's closure — the edge
    // record itself is the walk's internal bookkeeping; the reads pin
    // the root and each group's own manifest), and every archive pkg
    // rides its own in-archive manifest
    let mf = pkg_named(&session, "m");
    assert_eq!(
        session.root(),
        "main",
        "the archive root pulled its groups and leads the program"
    );
    assert_eq!(mf.manifest().name.as_deref(), Some("m"));
    assert!(
        mf.manifest().deps.contains_key("s"),
        "the group's own dep rows ride"
    );
    let g = rut_driver::Session::builder()
        .bundle(session.clone())
        .build()
        .compile()
        .unwrap();
    assert!(g.graph.diags.is_empty(), "{:?}", g.graph.diags);
    assert!(g.graph.program.is_some());

    // a bundle missing a declared dep group is a load error naming it —
    // the decode gate passes (the handle builds); the missing group is
    // the run chain's first fallible step (the deferred-offer law)
    let stripped: Vec<(String, Vec<u8>)> = entries
        .iter()
        .filter(|(n, _)| !n.starts_with(&format!("{m_dir}/")))
        .cloned()
        .collect();
    let bytes = rut_driver::bundle::write_bundle(&stripped).unwrap();
    let err = rut_driver::Session::builder()
        .bundle(rut_driver::Bundle::parse(&bytes).expect("the decode gate passes"))
        .build()
        .compile()
        .unwrap_err()
        .to_string();
    assert!(err.contains("missing its `m` dependency group"), "{err}");
}

#[test]
fn entry_keys_admit_identities_under_deps() {
    // THE @-ADMISSION LAW: a group's entries ride at
    // `deps/<name>@<fp16>/…` — `@` is not in the spec alphabet, so an
    // identity can never collide with a real package name, and the
    // entry-key law admits it inside the `deps/` component: the key
    // normalizer answers it, and the container writes + reads the
    // entry back byte-for-byte.
    let key = "deps/util@0123456789abcdef/mod.rutc";
    assert_eq!(
        rut_driver::bundle::bundle_key(key).unwrap().as_str(),
        key,
        "an identity dirname passes the entry-key law",
    );
    // the traversal laws keep biting around it
    assert!(rut_driver::bundle::bundle_key("deps/../util@0123456789abcdef/mod.rutc").is_err());
    assert!(rut_driver::bundle::bundle_key("/deps/util@0123456789abcdef/mod.rutc").is_err());
    let bytes = rut_driver::bundle::write_bundle(&[(key.to_string(), b"RUTC-payload".to_vec())])
        .expect("the container writes identity entries");
    let parsed = rut_driver::bundle::parse_bundle(&bytes).unwrap();
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].0, key);
    assert_eq!(parsed[0].1, b"RUTC-payload");
}

#[test]
fn the_directory_manifest_speaks_jsonc() {
    // the JSONC leniency through the LOADER lane: `//` and `/* */`
    // comments and trailing commas in a directory's `rut.jsonc` — the
    // same value laws underneath
    let base = rut_testkit::Scratch::new("jsonc-dir");
    let dir = base.join("jsonc");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("rut.jsonc"),
        r#"// mod — the JSONC manifest
{
  // the header prose
  "name": "mod", /* beside the value */
  "style": { "indent": "2", }, // a trailing comma, the JSONC way
}
"#,
    )
    .unwrap();

    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("src/mod.rut"),
        "pub fn seven() -> i32 { return 7; }\nfn main() -> i32 { return seven(); }\n",
    )
    .unwrap();
    let loaded = load_path(&dir, &empty()).unwrap();
    let root = loaded.root();
    assert_eq!(root, "mod");
}

#[test]
fn a_directory_still_holding_rut_json_gets_the_pointed_refusal() {
    // the retired name: no fallback lane reads it — the refusal names
    // the file and the cutover recipe
    let base = rut_testkit::Scratch::new("old-name");
    let dir = base.join("old");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rut.json"), make_dir_manifest()).unwrap();

    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("src/mod.rut"),
        "pub fn seven() -> i32 { return 7; }\nfn main() -> i32 { return seven(); }\n",
    )
    .unwrap();
    let err = load_path(&dir, &empty()).unwrap_err().to_string();
    assert!(err.contains("rut.json"), "{err}");
    assert!(err.contains("rut.jsonc"), "{err}");
    assert!(
        err.contains("re-name the file or re-pack the directory"),
        "{err}"
    );
}

#[test]
fn a_packed_re_export_loads_when_the_re_exporter_owns_no_fn() {
    // HIGH 1 (wire validation): a v27 re-export surface row's `local`
    // names the DECLARING unit's fn table — `validate_surface` must not
    // bound it against the re-exporter's own `funcs_len`. The chain is
    // utilx (`pub fn f`) → midx (`pub use utilx::{ f };`, NO own fn) →
    // app. The packed bundle must LOAD and the program must run.
    let base = rut_testkit::Scratch::new("bundle-reexport");
    let write = |name: &str, manifest: &str, src: &str| -> std::path::PathBuf {
        let dir = base.join(name);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("rut.jsonc"), manifest).unwrap();
        std::fs::write(dir.join("src/mod.rut"), src).unwrap();
        dir
    };
    write(
        "utilx",
        r#"{"name": "utilx"}"#,
        "pub fn f() -> i32 { return 7; }\n",
    );
    write(
        "midx",
        r#"{"name": "midx", "deps": {"utilx": {"path": "../utilx"}}}"#,
        "pub use utilx::{ f };\n",
    );
    let app = write(
        "app",
        r#"{"name": "app", "deps": {"midx": {"path": "../midx"}}}"#,
        "use midx::{ f };\nentry fn main() -> i32 { return f(); }\n",
    );

    let bytes = pack_bin(&app, &empty()).unwrap();
    let loaded = match rut_driver::Bundle::parse(&bytes) {
        Ok(l) => l,
        Err(e) => panic!("LOAD REFUSED: {e}"),
    };
    // the program runs on the loaded bundle: `main` answers f's 7
    let mut program = rut_driver::Bundle::builder();
    for p in loaded.pkgs().iter().cloned() {
        program = program.pkg(p);
    }
    let root = loaded.root().to_string();
    let g = rut_driver::Session::builder()
        .bundle(program.build())
        .entrypoint(&root)
        .build()
        .compile()
        .expect("compile the loaded walk");
    assert!(g.graph.diags.is_empty(), "{:?}", g.graph.diags);
    let flat = rut_core::link::flatten(g.graph.program.expect("linked program"));
    rut_vm::verify::verify(&flat).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    assert_eq!(vm.call::<_, i32>("main", ()).expect("run"), 7);
}
