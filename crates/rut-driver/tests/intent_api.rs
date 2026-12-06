//! The intent-level public API (L6): the offered world is bundles and
//!       host bodies, over ONE compose door —
//!       `Session::builder()..bundle(..)` and `.host(..)`. The archive
//!       handle ([`rut_driver::Bundle`]) decodes + verifies once and
//!       relocates + mounts per world; `Bundle::builder()` composes
//!       ephemeral source without compiling; strip restore lives on the
//!       handle; composed pkg data rides a second `.bundle(..)` (first
//!       mount wins). The bundle CLONES — parse once, offer many.

mod common;
use common::{empty, pack_bin};

use std::path::Path;

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("intent-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

/// `util` — a linkable leaf pkg — plus an `app` that uses it: the
/// smallest compiled archive with a dep group.
fn util_world(tag: &str) -> rut_testkit::Scratch {
    let root = scratch(tag);
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        r#"{"name": "app", "deps": {"util": {"path": "../util"}}}"#,
    );
    write(
        &app,
        "src/mod.rut",
        "use util::{ twice };\n\nentry fn go() -> i64 {\n    return twice(21);\n}\n",
    );
    let util = root.join("util");
    write(&util, "rut.jsonc", r#"{"name": "util"}"#);
    write(
        &util,
        "src/mod.rut",
        "pub fn twice(v: i64) -> i64 {\n    return v * 2;\n}\n",
    );
    root
}

/// The flat text of the linked root program — the lane-equality probe
/// (dir-compiled vs archive-mounted must spell the same program).
fn linked_binary(compiled: &rut_driver::Compiled) -> Vec<u8> {
    rut_core::binary::encode(&rut_core::link::flatten(
        compiled.graph.program.clone().expect("linked"),
    ))
}

/// One run over the decoded handle: parse once, offer many. Two runs
/// over ONE `Bundle` compile byte-identically, and the archive lane
/// RUNS like the dir lane — the decode happened once, the relocation
/// per world.
#[test]
fn bundle_parse_once_offers_many_across_runs() {
    let root = util_world("reuse");
    let dir = root.join("app");
    let bytes = pack_bin(&dir, &empty()).expect("pack the closure");
    let bundle = rut_driver::Bundle::parse(&bytes).expect("decode + verify once");

    let dir_program = common::load(&dir, &empty()).expect("walk the dir");
    let dir_run = rut_driver::Session::builder()
        .bundle(dir_program)
        .entrypoint("app")
        .build()
        .compile()
        .expect("the dir lane compiles");
    let mut last: Option<Vec<u8>> = None;
    for _ in 0..2 {
        // the ONE door over the handle — clone per offer, every offer
        // re-mounts per world (the decode happened once)
        let compiled = rut_driver::Session::builder()
            .bundle(bundle.clone())
            .entrypoint("app")
            .build()
            .compile()
            .expect("the archive lane compiles");
        let bin = linked_binary(&compiled);
        if let Some(prev) = &last {
            assert_eq!(&bin, prev, "each run of one handle is byte-identical");
        }
        last = Some(bin);
    }
    // and the archive lane answers what the dir lane answers
    assert_eq!(
        run_entry(last.unwrap()),
        run_entry(linked_binary(&dir_run)),
        "archive == dir, run for run"
    );
}

/// Boot a linked binary and call its entry — the run-behavior probe.
fn run_entry(binary: Vec<u8>) -> i64 {
    let flat = rut_core::link::flatten(
        rut_core::binary::decode(&binary).expect("decode the linked binary"),
    );
    rut_vm::verify::verify(&flat).expect("verify");
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(rut_vm::interp::Limits::default())
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("boot");
    vm.call("go", ()).expect("run")
}

/// `pkg(..)` over a host pkg's bodies — the `Offer::Host` arm of the
/// classification — installs them against the rows snapshot at
/// `.compile()`; the walked pkg data (the consumer source, the
/// declared rows) mounts through the data door beside it.
#[test]
fn pkg_host_offers_the_host_bodies() {
    let mut sample = rut_vm::HostPkg::new("sample_host");
    sample.register::<_, (i64,), i64, _>("twice", |_vm: &mut rut_vm::interp::Vm, v: i64| v * 2);
    // the demand side: the host surface's `.d.rut` row lowers through
    // the compose door (the surface text the rows derive from)
    let surface = rut_driver::Pkg::host_surface(
        "sample_host",
        "pub host fn twice(v: i64) -> i64;\n",
        "sample_host.d.rut",
        Default::default(),
    )
    .expect("the surface lowers")
    .build();
    let compiled = rut_driver::Session::builder()
        .bundle(
            rut_driver::Bundle::builder()
                .pkg(
                    rut_driver::Pkg::builder(
                        "app",
                        "use sample_host::{ twice };\n\nentry fn go() -> i64 {\n    return twice(20);\n}\n",
                        rut_driver::Mode::Impl,
                    )
                    .manifest(rut_driver::Manifest::lib("app", &["sample_host"]))
                    .build(),
                )
                .pkg(surface)
                .build(),
        )
        .host(sample)
        .entrypoint("app")
        .build()
        .compile()
        .expect("host rows bind");
    assert!(
        compiled.graph.diags.is_empty(),
        "{:?}",
        compiled
            .graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
    );
    let flat = rut_core::link::flatten(compiled.graph.program.expect("linked"));
    let limits = rut_vm::interp::Limits::default();
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(compiled.hosts)
        .build()
        .expect("boot");
    let got: i64 = vm.call("go", ()).expect("run");
    assert_eq!(got, 40);
}

/// `Bundle::builder()` composes a one-member source program — no
/// compile, no container — and a run compiles the member at the
/// offer. The linked program equals the same source offered as
/// mounted data (the data door).
#[test]
fn a_built_bundle_assembles_and_the_run_compiles() {
    let src = "entry fn go() -> i64 {\n    return 6 * 7;\n}\n";
    let inline = rut_driver::BundleBuilder::module("app", src, rut_driver::Mode::Impl).build();
    // assembly, never compilation: the handle carries text, not bytes
    let via_handle = rut_driver::Session::builder()
        .bundle(inline)
        .entrypoint("app")
        .build()
        .compile()
        .expect("the run compiles the member");
    let via_data = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", src, rut_driver::Mode::Impl).build())
        .entrypoint("app")
        .build()
        .compile()
        .expect("the data-door offer compiles");
    assert_eq!(
        linked_binary(&via_handle),
        linked_binary(&via_data),
        "one member, one program — the offer shape cannot matter"
    );
}

/// A decoded archive whose per-world mount refuses defers the error to
/// `.compile()` — the chain stays fluent, the refusal stays loud. The
/// construction: a doctored scope ledger (every row bumped off the
/// binaries' own scopes) passes the decode gate — the ledger's shape
/// is legal, every binary decodes, every fingerprint agrees — and
/// refuses at the mount, where the rows must AGREE with what the
/// binaries carry.
#[test]
fn a_mount_refusal_surfaces_at_compile_not_at_offer() {
    let root = util_world("defer");
    let dir = root.join("app");
    let bytes = pack_bin(&dir, &empty()).expect("pack");
    let doctored: Vec<(String, Vec<u8>)> = rut_driver::bundle::parse_bundle(&bytes)
        .unwrap()
        .into_iter()
        .map(|(n, mut b)| {
            if n == "rut.scopes" {
                let text = std::str::from_utf8(&b).unwrap().to_string();
                let mut out = String::new();
                for line in text.lines() {
                    if let Some((l, r)) = line.split_once('=') {
                        let scope: u32 = l.trim().parse().unwrap();
                        out.push_str(&format!(
                            "{span} = {rest}\n",
                            span = scope + 100,
                            rest = r.trim()
                        ));
                    }
                }
                b = out.into_bytes();
            }
            (n, b)
        })
        .collect();
    let sealed = rut_driver::bundle::write_bundle(&doctored).unwrap();
    // the decode gate passes — the handle builds
    let bundle = rut_driver::Bundle::parse(&sealed).expect("decode (the ledger's shape is legal)");
    // the offer is infallible; the refusal surfaces at .compile()
    let err = rut_driver::Session::builder()
        .bundle(bundle)
        .entrypoint("app")
        .build()
        .compile()
        .expect_err("the doctored ledger refuses at the mount");
    assert!(err.msg.contains("ledger"), "{err}");
}
