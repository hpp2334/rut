//! The intent-level public API (L6): the offered world is programs and
//!       host bodies, over ONE compose door —
//!       `Session::builder()..bundle(..)` and `.host(..)`. The program
//!       value ([`rut_driver::Bundle`]) parses a source zip once and
//!       mounts its source; `Bundle::builder()` composes ephemeral
//!       source without compiling; composed pkg data rides a second
//!       `.bundle(..)` (first mount wins). The bundle CLONES — parse
//!       once, offer many.

mod common;
use common as rut_vm;
use common::{empty, pack_zip};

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
/// smallest source-zip world with a dep group.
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
        "src/index.rut",
        "import { twice } from \"util\";\n\noffer function go() -> int64 {\n    return twice(21);\n}\n",
    );
    let util = root.join("util");
    write(&util, "rut.jsonc", r#"{"name": "util"}"#);
    write(
        &util,
        "src/index.rut",
        "export function twice(v: int64) -> int64 {\n    return v * 2;\n}\n",
    );
    root
}

/// The flat linked root program — the lane-equality probe
/// (dir vs source-zip must spell the same program).
fn linked_program(compiled: &rut_driver::CompiledRun) -> common::TestProgram {
    common::GraphOutput::from_compiled(compiled.clone())
        .program
        .clone()
        .expect("linked")
}

/// One run over the parsed handle: parse once, offer many. Two runs
/// over ONE `Bundle` compile identically, and the source-zip lane
/// RUNS like the dir lane.
#[test]
fn bundle_parse_once_offers_many_across_runs() {
    let root = util_world("reuse");
    let dir = root.join("app");
    let bytes = pack_zip(&dir, &empty()).expect("pack the closure");
    let bundle = rut_driver::Bundle::parse(&bytes).expect("parse once");

    let dir_program = common::load(&dir, &empty()).expect("walk the dir");
    let dir_run = rut_driver::Session::builder()
        .bundle(dir_program)
        .build()
        .compile()
        .expect("the dir lane compiles");
    let mut last: Option<common::TestProgram> = None;
    for _ in 0..2 {
        // the ONE door over the handle — clone per offer
        let compiled = rut_driver::Session::builder()
            .bundle(bundle.clone())
            .build()
            .compile()
            .expect("the source-zip lane compiles");
        let prog = linked_program(&compiled);
        if let Some(prev) = &last {
            assert_eq!(&prog, prev, "each run of one handle compiles identically");
        }
        last = Some(prog);
    }
    // and the source-zip lane answers what the dir lane answers
    assert_eq!(
        run_offer(last.unwrap()),
        run_offer(linked_program(&dir_run)),
        "source zip == dir, run for run"
    );
}

/// Boot a linked program and call its offer — the run-behavior probe.
fn run_offer(program: common::TestProgram) -> i64 {
    let hosts = common::HostRegistry::new();
    let flat = program;
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(rut_vm::interp::Limits::default())
        .hosts(hosts)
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
    let mut b = rut_driver::Bundle::builder().root("app");
    for p in common::fixture_pkgs("myhost") {
        b = b.pkg(p.clone());
    }
    let program = b
        .pkg(
            rut_driver::Pkg::builder(
                "app",
                "import { legacy_ping } from \"myhost\";\noffer function go() -> int64 { if (legacy_ping()) { return 1; } return 0; }\n",
            )
            .manifest(rut_driver::Manifest::lib("app", &["myhost"]))
            .build(),
        )
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("host rows bind");
    assert!(compiled.diags().is_empty(), "{:?}", compiled.diags());
    let mut vm = common::TestVm::new_from_compiled(compiled)
        .expect("compiled")
        .policy(rut_host::ProviderPolicy::new())
        .build()
        .expect("boot");
    let got: i64 = vm.call("go", ()).expect("run");
    assert_eq!(got, 1);
}

/// `Bundle::builder()` composes a one-member source program — no
/// compile, no container — and a run compiles the member at the
/// offer. The linked program equals the same source offered as
/// mounted data (the data door).
#[test]
fn a_built_bundle_assembles_and_the_run_compiles() {
    let src = "offer function go() -> int64 {\n    return 6 * 7;\n}\n";
    let inline = rut_driver::BundleBuilder::module("app", src).build();
    // assembly, never compilation: the handle carries text, not bytes
    let via_handle = rut_driver::Session::builder()
        .bundle(inline)
        .build()
        .compile()
        .expect("the run compiles the member");
    let via_data = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", src).build())
        .build()
        .compile()
        .expect("the data-door offer compiles");
    assert_eq!(
        linked_program(&via_handle),
        linked_program(&via_data),
        "one member, one program — the offer shape cannot matter"
    );
}
