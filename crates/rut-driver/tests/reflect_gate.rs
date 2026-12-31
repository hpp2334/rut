//! The reflect surface's acceptance gate (phase 3A): `builtin::reflect`
//! is the manifest-declared door — a program imports it ONLY where its
//! own manifest declares `builtin: { reflect: true }` (the gate is the
//! use-line name resolution; the message mirrors the import-gate law),
//! while `builtin::ty::is_same_type` — the ungated static question —
//! needs no declaration. The smoke run proves the doors end to end:
//! the rows are the linked program's own tables, read-only.

mod common;
use common as rut_vm;
/// One source pkg over the auto core, optionally declaring the
/// reflect capability. Closure and shape refusals come back as one
/// span-0 diagnostic.
fn graph_of(src: &str, reflect: bool) -> common::GraphOutput {
    let manifest = rut_driver::Manifest {
        builtin: rut_driver::Builtin { reflect },
        ..rut_driver::Manifest::lib("app", &[])
    };
    match rut_driver::Session::builder()
        .bundle(
            rut_driver::BundleBuilder::module("app", src)
                .manifest(manifest)
                .build(),
        )
        .build()
        .compile()
    {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

fn vm_for(src: &str) -> rut_vm::interp::Vm {
    let out = graph_of(src, true);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("linked program");
    let hosts = common::HostRegistry::new();
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm")
}

const GATE_SRC: &str = r#"
import { reflect } from "builtin";
offer function main() -> int32 { return 0; }
"#;

#[test]
fn reflect_import_requires_the_manifest_flag() {
    let out = graph_of(GATE_SRC, false);
    assert!(
        out.diags
            .iter()
            .any(|d| d.message == "`builtin`'s `reflect` is gated — declare `builtin: { reflect: true }` in rut.jsonc"),
        "the gate names the manifest fix: {:?}",
        out.diags
    );
    assert_eq!(out.diags.len(), 1, "one diag: {:?}", out.diags);
}

#[test]
fn reflect_import_compiles_with_the_flag_declared() {
    let out = graph_of(GATE_SRC, true);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}

#[test]
fn reflect_qualified_and_module_spellings_gate_alike() {
    let qualified = r#"
import { reflect } from "builtin";
offer function main() -> int32 {
    let v: reflect::Value = reflect::Value::of::<int32>(5);
    return 0;
}
"#;
    let out = graph_of(qualified, false);
    assert!(
        out.diags
            .iter()
            .any(|d| d.message.contains("`builtin`'s `reflect` is gated")),
        "the qualified spelling gates too: {:?}",
        out.diags
    );
    let module = r#"
import * as builtin from "builtin";
offer function main() -> int32 {
    let v: builtin::reflect::Value = builtin::reflect::Value::of::<int32>(5);
    return 0;
}
"#;
    let out = graph_of(module, false);
    assert!(
        out.diags
            .iter()
            .any(|d| d.message.contains("`builtin`'s `reflect` is gated")),
        "the module-leaf spelling gates too: {:?}",
        out.diags
    );
}

/// The flat spelling, pinned as it refuses: `reflect::Value` is no root export
/// of `builtin` (no root re-export stands beside the gate — every
/// door goes through `builtin::reflect::..`), so `use builtin::{
/// reflect::Value }` is the name-resolution miss at the use line, whatever the
/// manifest declares. The gated surface binds only through the
/// module-path spellings; the flag-fed bind gate (the origin laid by
/// the declaring side) is the layer under those, proven by the
/// qualified pins above and the compiled-lane pin below.
#[test]
fn the_flat_spelling_refuses_at_the_use_line() {
    let src = r#"
import { Value } from "builtin";
offer function main() -> int32 { return 0; }
"#;
    let out = graph_of(src, false);
    assert_eq!(out.diags.len(), 1, "one diag: {:?}", out.diags);
    assert_eq!(
        out.diags[0].message, "`Value` is not exported by `builtin`",
        "the flat spelling is the plain name-resolution miss: {:?}",
        out.diags
    );
    assert!(
        out.diags[0].start > 0,
        "attributed at the use line, not span 0: {:?}",
        out.diags[0]
    );
    let declared = graph_of(src, true);
    assert_eq!(
        declared.diags.len(),
        1,
        "the declaration grants the import right to the gated MODULE, not a root re-export that does not exist: {:?}",
        declared.diags
    );
    assert_eq!(
        declared.diags[0].message,
        "`Value` is not exported by `builtin`"
    );
}

#[test]
fn is_same_type_needs_no_manifest() {
    // the ungated static question: identity comparison answers at
    // compile time, no table read, no declaration
    let src = r#"
import { is_same_type } from "builtin";
offer function main() -> int32 {
    if (is_same_type::<int32, int32>()) { return 1; }
    return 0;
}
"#;
    let out = graph_of(src, false);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}

/// The qualified-head bypass pin: `reflect::type_of::<i32>()` with
/// NO `use` line resolves through the dep-module walk, not the use
/// lane — the same per-pkg gate answers there, with the same message
/// (and nothing else diagnoses alongside it).
#[test]
fn qualified_call_heads_gate_like_use_lines() {
    let src = r#"
import { reflect } from "builtin";
offer function main() -> int32 {
    let t = reflect::type_of::<int32>();
    return 0;
}
"#;
    let out = graph_of(src, false);
    assert!(
        out.diags
            .iter()
            .any(|d| d.message == "`builtin`'s `reflect` is gated — declare `builtin: { reflect: true }` in rut.jsonc"),
        "the qualified spelling answers the gate: {:?}",
        out.diags
    );
    assert_eq!(out.diags.len(), 1, "one diag: {:?}", out.diags);
}

/// The qualified value head (`builtin::reflect::X` with no `use`) is the
/// same gate — the dep-module value walk never sees the module either.
#[test]
fn qualified_value_heads_gate_like_use_lines() {
    let src = r#"
import { reflect } from "builtin";
offer function main() -> int32 {
    let f = reflect::type_of;
    return 0;
}
"#;
    let out = graph_of(src, false);
    assert!(
        out.diags
            .iter()
            .any(|d| d.message == "`builtin`'s `reflect` is gated — declare `builtin: { reflect: true }` in rut.jsonc"),
        "the qualified value spelling answers the gate: {:?}",
        out.diags
    );
}

/// The declared pkg's qualified spelling compiles and the doors answer
/// through the ambient binding — the capability is the manifest's, not
/// the use line's.
#[test]
fn qualified_call_heads_compile_and_answer_with_the_flag() {
    let mut vm = vm_for(
        r#"
import { reflect } from "builtin";
offer function main() -> int32 {
    let t = reflect::type_of::<int32>();
    if (t.name() != "int32") { return 1; }
    return 0;
}
"#,
    );
    let v: i32 = vm.call::<_, i32>("main", ()).expect("run");
    assert_eq!(v, 0, "the qualified ladder failed at step {v}");
}

/// The `__builtin_*` namespace law's driver pin: the raw type-id word
/// spells only inside core/core_host — a user spelling is the one
/// diagnostic, at the word's own lowering.
#[test]
fn the_builtin_namespace_rejects_spellings_outside_core() {
    let src = r#"
offer function main() -> uint32 {
    let x = __builtin_typeof int32;
    return x;
}
"#;
    let out = graph_of(src, false);
    assert!(
        out.diags
            .iter()
            .any(|d| d.message
                == "`__builtin_*` is a compiler builtin — only `builtin` may spell it"),
        "the namespace law's diagnostic: {:?}",
        out.diags
    );
    assert_eq!(out.diags.len(), 1, "one diag: {:?}", out.diags);
}

#[test]
fn the_builtin_manifest_gate_rejects_unknown_keys() {
    let text = r#"{
        "name": "app",
        "builtin": { "reflect": true, "flight": true }
    }"#;
    let err = rut_driver::parse_manifest(text).expect_err("unknown capability refuses");
    assert!(
        err.to_string().contains("builtin: unknown key 'flight'"),
        "{err}"
    );
    let retired = r#"{
        "name": "app",
        "builtin": { "launcher": true }
    }"#;
    let err = rut_driver::parse_manifest(retired).expect_err("the retired launcher key refuses");
    assert!(
        err.to_string().contains("builtin: unknown key 'launcher'"),
        "{err}"
    );
}

// ---- the doors, end to end: the rows read the linked program's own
// tables ----

#[test]
fn the_value_doors_round_trip_a_struct() {
    let mut vm = vm_for(
        r#"
import { reflect } from "builtin";

export struct Point {
    public x: int32;
    public y: int32;
    public function new(x: int32, y: int32) -> Point { return Point { x: x, y: y }; }
}

function kind_name(v: reflect::Value) -> string {
    return when (v.kind()) {
        reflect::Kind::Struct -> "struct",
        reflect::Kind::I32 -> "i32",
        else -> "other",
    };
}

offer function main() -> int32 {
    let v = reflect::Value::of::<Point>(Point::new(7, 9));
    if (kind_name(v) != "struct") { return 1; }
    let t = v.type_of();
    if (t.field_count() != 2) { return 2; }
    if (t.field_name(0) != "x") { return 3; }
    let fx = v.field(0)!;
    if (fx.get::<int32>()! != 7) { return 4; }
    let moved = reflect::Value::of::<Point>(Point::new(1, 2));
    if (!moved.set_field(0, reflect::Value::of::<int32>(5))) { return 5; }
    if (moved.field(0)!.get::<int32>()! != 5) { return 6; }
    let nine = reflect::Value::of::<int32>(9);
    if (kind_name(nine) != "i32") { return 7; }
    if (nine.get::<int64>() != nil) { return 8; }
    if (nine.get::<int32>()! != 9) { return 9; }
    if (reflect::type_of::<Point>().name() != "Point") { return 10; }
    return 0;
}
"#,
    );
    let v: i32 = vm.call::<_, i32>("main", ()).expect("run");
    assert_eq!(v, 0, "the door ladder failed at step {v}");
}

/// The out-of-range contract at NEGATIVE indices: every query door
/// answers its miss (`""`/`nil`/`false`), never a clamp to index 0 —
/// and dispatch's negative method ordinal is the undeclared nil, not a
/// dispatch of method 0 (whose live answer would be observable).
#[test]
fn negative_indices_answer_the_miss_never_field_zero() {
    let mut vm = vm_for(
        r#"
import { reflect } from "builtin";

export interface Start {
    function begin() -> int32;
}

export struct Widget implement Start {
    public x: int32;
    public function begin() -> int32 { return 42; }
    public function new(x: int32) -> Widget { return Widget { x: x }; }
}

export enum Color { Red, Green }

offer function main() -> int32 {
    let t = reflect::type_of::<Widget>();
    // field_name(-1) is "" — field 0's name would be "x"
    if (t.field_name(-1) != "") { return 1; }
    // field_type(-1) is nil — field 0's type would be i32's handle
    if (t.field_type(-1) != nil) { return 2; }
    // field_visible(-1) is false — field 0 IS visible, so a clamp
    // would answer true
    if (t.field_visible(-1)) { return 3; }
    // member_name(-1) is "" — Color's member 0 would be "Red"
    let c = reflect::type_of::<Color>();
    if (c.member_name(-1) != "") { return 4; }
    // dispatch at m < 0 is the undeclared nil — method 0 is live and
    // would answer 42
    let v = reflect::Value::of::<Widget>(Widget::new(1));
    let d = v.type_of().dispatch(reflect::type_of::<Start>(), -1, []);
    if (d != nil) { return 5; }
    // the control: method 0 at the SAME type answers — the nil above
    // is the miss, not a dead lane
    let d0 = v.type_of().dispatch(reflect::type_of::<Start>(), 0, []);
    if (d0 == nil) { return 6; }
    if (d0!.get::<int32>()! != 42) { return 7; }
    return 0;
}
"#,
    );
    let v: i32 = vm.call::<_, i32>("main", ()).expect("run");
    assert_eq!(v, 0, "the negative-index ladder failed at step {v}");
}

#[test]
fn containers_and_opts_round_trip() {
    let mut vm = vm_for(
        r#"
import { reflect } from "builtin";

offer function main() -> int32 {
    let xs: [int32] = [1, 2, 3];
    let v = reflect::Value::of::<[int32]>(xs);
    if (v.kind() != reflect::Kind::Array) { return 1; }
    if (v.length()! != 3) { return 2; }
    if (v.at(1)!.get::<int32>()! != 2) { return 3; }

    let ages: map<string, int32> = map::<string, int32>{ "apple": 1, "pear": 2 };
    let m = reflect::Value::of::<map<string, int32>>(ages);
    if (m.kind() != reflect::Kind::Map) { return 4; }
    if (m.length()! != 2) { return 5; }
    let pairs = m.entries()!;
    if (pairs.length() != 2) { return 5; }
    let apple_ok = false;
    let pear_ok = false;
    let pi = 0;
    while (pi < pairs.length()) {
        let k = pairs[pi].0.get::<string>()!;
        let val = pairs[pi].1.get::<int32>()!;
        if (k == "apple" && val == 1) { apple_ok = true; }
        if (k == "pear" && val == 2) { pear_ok = true; }
        pi = pi + 1;
    }
    if (!apple_ok) { return 6; }
    if (!pear_ok) { return 7; }

    let built = reflect::Value::of_map(reflect::type_of::<map<string, int32>>(), [
        (reflect::Value::of::<string>("pear"), reflect::Value::of::<int32>(2)),
        (reflect::Value::of::<string>("fig"), reflect::Value::of::<int32>(3)),
        (reflect::Value::of::<string>("pear"), reflect::Value::of::<int32>(9)),
    ])!;
    if (built.length()! != 2) { return 8; }
    let back = built.entries()!;
    if (back.length() != 2) { return 8; }
    let pear_nine = false;
    let fig_three = false;
    let bi = 0;
    while (bi < back.length()) {
        let k = back[bi].0.get::<string>()!;
        let val = back[bi].1.get::<int32>()!;
        if (k == "pear" && val == 9) { pear_nine = true; }
        if (k == "fig" && val == 3) { fig_three = true; }
        bi = bi + 1;
    }
    if (!pear_nine || !fig_three) { return 9; }
    return 0;
}
"#,
    );
    let v: i32 = vm.call::<_, i32>("main", ()).expect("run");
    assert_eq!(v, 0, "the container ladder failed at step {v}");
}

// ---- the re-export hole: a flag-declaring dep must not leak the
// capability to undeclared importers through its own surface ----

const REEXPORT_DEP_SRC: &str = "export { reflect } from \"builtin\";\n";
const REEXPORT_ROOT_SRC: &str = r#"
import { reflect } from "probe_dep";

offer function main() -> int32 {
    let v = reflect::Value::of::<int32>(5);
    let t = reflect::type_of::<int32>();
    if (v.get::<int32>()! != 5) { return 1; }
    if (t.name() != "int32") { return 2; }
    return 0;
}
"#;

/// The reviewer's probe world: `probe_dep` re-exports the whole
/// reflect surface at its root; `app` imports THAT spelling only.
fn reexport_world(
    root_src: &str,
    dep_src: &str,
    dep_declares: bool,
    root_declares: bool,
) -> rut_driver::Bundle {
    let dep_manifest = rut_driver::Manifest {
        builtin: rut_driver::Builtin {
            reflect: dep_declares,
        },
        ..rut_driver::Manifest::lib("probe_dep", &["builtin"])
    };
    let root_manifest = rut_driver::Manifest {
        builtin: rut_driver::Builtin {
            reflect: root_declares,
        },
        ..rut_driver::Manifest::lib("app", &["probe_dep"])
    };
    rut_driver::BundleBuilder::module("app", root_src)
        .manifest(root_manifest)
        .pkg(
            rut_driver::Pkg::builder("probe_dep", dep_src)
                .manifest(dep_manifest)
                .build(),
        )
        .build()
}

fn graph_of_world(world: rut_driver::Bundle) -> common::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(world)
        .build()
        .compile()
    {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

#[test]
fn reexport_of_the_capability_refuses_at_the_undeclared_importer() {
    let out = graph_of_world(reexport_world(
        REEXPORT_ROOT_SRC,
        REEXPORT_DEP_SRC,
        true,
        false,
    ));
    assert!(
        out.diags.iter().all(|d| {
            d.message
            == "`builtin`'s `reflect` is gated — declare `builtin: { reflect: true }` in rut.jsonc"
        }),
        "the re-export rows answer the gate at the importer's use line: {:?}",
        out.diags
    );
    assert!(
        !out.diags.is_empty(),
        "the undeclared importer refuses: {:?}",
        out.diags
    );
}

#[test]
fn reexport_imports_answer_when_the_importer_declares() {
    let out = graph_of_world(reexport_world(
        REEXPORT_ROOT_SRC,
        REEXPORT_DEP_SRC,
        true,
        true,
    ));
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("linked program");
    let hosts = common::HostRegistry::new();
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm");
    let v: i32 = vm.call::<_, i32>("main", ()).expect("run");
    assert_eq!(
        v, 0,
        "the door ladder through the re-export failed at step {v}"
    );
}

#[test]
fn reexport_control_dep_without_the_flag_refuses_at_the_dep() {
    let out = graph_of_world(reexport_world(
        REEXPORT_ROOT_SRC,
        REEXPORT_DEP_SRC,
        false,
        false,
    ));
    assert!(
        out.diags.iter().any(|d| {
            d.message
            == "`builtin`'s `reflect` is gated — declare `builtin: { reflect: true }` in rut.jsonc"
        }),
        "the dep's own compile refuses first: {:?}",
        out.diags
    );
}

/// The re-export chain through a declaring helper lib, pinned at ONE
/// leaf: the app's `use probe_dep::{ reflect::Value };` refuses exactly once —
/// the gate message at the use line. The row's `gated` capability
/// chained from builtin's declaring row through probe_dep's re-export
/// lay; the bind gate reads the key, the spelling is irrelevant.
#[test]
fn the_chained_reexport_refuses_once_at_the_use_line() {
    let root_src =
        "import { reflect } from \"probe_dep\";\n\noffer function main() -> int32 { return 0; }\n";
    let out = graph_of_world(reexport_world(root_src, REEXPORT_DEP_SRC, true, false));
    assert_eq!(out.diags.len(), 1, "one diag: {:?}", out.diags);
    assert_eq!(
        out.diags[0].message,
        "`builtin`'s `reflect` is gated — declare `builtin: { reflect: true }` in rut.jsonc"
    );

    // the same app declaring the capability: the chained row binds and
    // serves the doors end to end
    let allowed = reexport_world(
        "import { reflect } from \"probe_dep\";\n\n\
         offer function main() -> int32 {\n\
         \x20   let v = reflect::Value::of::<int32>(5);\n\
         \x20   if (v.get::<int32>()! != 5) { return 1; }\n\
         \x20   return 0;\n\
         }\n",
        REEXPORT_DEP_SRC,
        true,
        true,
    );
    let c = rut_driver::Session::builder()
        .bundle(allowed)
        .build()
        .compile()
        .expect("compile");
    assert!(
        common::GraphOutput::from_compiled(c.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(c.clone()).diags
    );
    let flat = common::GraphOutput::from_compiled(c.clone())
        .program
        .expect("linked");
    let hosts = common::HostRegistry::new();
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm");
    let v: i32 = vm.call::<_, i32>("main", ()).expect("run");
    assert_eq!(v, 0, "the chained door ladder failed at step {v}");
}

/// The ambient leak closes: the undeclared app calling a re-exported
/// gated fn QUALIFIED (no `use` line for it) bound through the
/// flag-blind ambient tree before the row-skip — now the module child
/// tombstones, and the qualified walk refuses WITH THE GATE MESSAGE
/// (never a walk miss). The same app declaring the capability
/// compiles and answers through the composed tree.
#[test]
fn the_ambient_qualified_spelling_refuses_through_the_tombstone() {
    // thatlib declares the capability and re-exports `reflect::type_of` inside
    // its own `pub mod gated` (an in-memory file child); `ping` is the
    // ungated root helper whose use line ensures the dep without
    // touching the gated name
    let leak_world = |root_src: &str, root_declares: bool| -> rut_driver::Bundle {
        let dep_manifest = rut_driver::Manifest {
            builtin: rut_driver::Builtin { reflect: true },
            ..rut_driver::Manifest::lib("thatlib", &["builtin"])
        };
        let root_manifest = rut_driver::Manifest {
            builtin: rut_driver::Builtin {
                reflect: root_declares,
            },
            ..rut_driver::Manifest::lib("app", &["thatlib"])
        };
        let mut children = std::collections::BTreeMap::new();
        children.insert(
            "gated".to_string(),
            rut_driver::bundle::ModuleText {
                text: "export { reflect } from \"builtin\";\n".to_string(),
                module_path: "gated/index.rut".to_string(),
            },
        );
        rut_driver::BundleBuilder::module("app", root_src)
            .manifest(root_manifest)
            .pkg(
                rut_driver::Pkg::builder(
                    "thatlib",
                    "export * as gated from \"./gated\";\nexport function ping() -> int32 { return 1; }\n",
                )
                .children(children)
                .manifest(dep_manifest)
                .build(),
            )
            .build()
    };
    let out = graph_of_world(leak_world(
        "import * as thatlib from \"thatlib\";\noffer function main() -> int32 {\n    let t = thatlib::gated::reflect::type_of::<int32>();\n    return 0;\n}\n",
        false,
    ));
    assert_eq!(out.diags.len(), 1, "one diag: {:?}", out.diags);
    assert_eq!(
        out.diags[0].message,
        "`builtin`'s `reflect` is gated — declare `builtin: { reflect: true }` in rut.jsonc",
        "the tombstoned child answers the qualified walk with the gate message: {:?}",
        out.diags
    );

    // the same app declaring the capability: the tree composes (the
    // tombstone is the undeclared view only) and the ambient spelling
    // compiles clean
    let c = rut_driver::Session::builder()
        .bundle(leak_world(
            "import * as thatlib from \"thatlib\";\noffer function main() -> int32 {\n    let t = thatlib::gated::reflect::type_of::<int32>();\n    return 0;\n}\n",
            true,
        ))
        .build()
        .compile()
        .expect("compile");
    assert!(
        common::GraphOutput::from_compiled(c.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(c.clone()).diags
    );
}

/// The compiled-lane pin (the CLI probe's shape): the packed compiled
/// dep carries the origin marker on its export row, and the undeclared
/// consumer's binding refuses — the gate is the binding, not the use
/// text.
#[test]
fn the_compiled_dep_lane_gates_the_reexport_origin() {
    let root = rut_testkit::Scratch::new("reflect-gate-compiled");
    let dep = root.join("probe_dep");
    std::fs::create_dir_all(dep.join("src")).unwrap();
    std::fs::write(
        dep.join("rut.jsonc"),
        r#"{"name": "probe_dep", "builtin": { "reflect": true }}"#,
    )
    .unwrap();
    std::fs::write(
        dep.join("src/index.rut"),
        "export { reflect } from \"builtin\";\n",
    )
    .unwrap();
    let bytes = {
        let fs = rut_native::Disk::new();
        rut_driver::Packer::builder(&fs, &rut_native::MemDepot::new())
            .build()
            .pack(&rut_native::resolve_cwd(&dep).expect("resolve dep"))
            .expect("pack")
            .bytes()
            .to_vec()
    };
    let loaded = rut_driver::Bundle::parse(&bytes).expect("load");

    // the undeclared consumer: the re-exported names refuse at the
    // binding (the marker rides the source's export row)
    let refused = loaded
        .pkgs()
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder().root("consumer"), |b, p| {
            b.pkg(p)
        })
        .pkg(
            rut_driver::Pkg::builder(
                "consumer",
                "import { reflect } from \"probe_dep\";\n\n\
                 offer function go() -> int32 {\n\
                 \x20   return 0;\n\
                 }\n",
            )
            .manifest(rut_driver::Manifest::lib("consumer", &["probe_dep"]))
            .build(),
        )
        .build();
    let g = rut_driver::Session::builder()
        .bundle(refused)
        .build()
        .compile();
    let diags = match g {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()).diags,
        Err(e) => vec![common::test_diag(e.message)],
    };
    assert_eq!(
        diags.len(),
        1,
        "the single-name namespace import gates once: {diags:?}"
    );
    assert!(
        !diags.is_empty()
            && diags.iter().all(|d| d.message
                == "`builtin`'s `reflect` is gated — declare `builtin: { reflect: true }` in rut.jsonc"),
        "the compiled dep's re-export refuses with the gate message alone: {diags:?}"
    );

    // the declaring consumer: the same compiled dep answers
    let allowed = loaded
        .pkgs()
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder().root("consumer"), |b, p| {
            b.pkg(p)
        })
        .pkg(
            rut_driver::Pkg::builder(
                "consumer",
                "import { reflect } from \"probe_dep\";\n\n\
                 offer function go() -> int32 {\n\
                 \x20   let v = reflect::Value::of::<int32>(5);\n\
                 \x20   let t = reflect::type_of::<int32>();\n\
                 \x20   if (v.get::<int32>()! != 5) { return 1; }\n\
                 \x20   if (t.name() != \"int32\") { return 2; }\n\
                 \x20   return 0;\n\
                 }\n",
            )
            .manifest(rut_driver::Manifest {
                builtin: rut_driver::Builtin { reflect: true },
                ..rut_driver::Manifest::lib("consumer", &["probe_dep"])
            })
            .build(),
        )
        .build();
    let g = rut_driver::Session::builder()
        .bundle(allowed)
        .build()
        .compile()
        .expect("compile");
    assert!(
        common::GraphOutput::from_compiled(g.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(g.clone()).diags
    );
    let flat = common::GraphOutput::from_compiled(g.clone())
        .program
        .expect("linked");
    let hosts = common::HostRegistry::new();
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm");
    let v: i32 = vm.call::<_, i32>("go", ()).expect("run");
    assert_eq!(
        v, 0,
        "the door ladder through the compiled re-export failed at step {v}"
    );
}

// ---- the core_host reflect family: engine plumbing (invariant 9's
// raw identity-u32 lane) — the rows spell only inside core/core_host,
// flag or no flag; core's own internal spelling stays legal (every
// door pin above compiles core's reflect.rut through this exact use
// line), and the manifest-gated builtin::reflect path stays green ----

/// A user's own `reflect_*` name is an ordinary name — the family gate
/// keys on the `core_host` head, never the name alone.
#[test]
fn a_users_own_reflect_named_fn_is_ordinary() {
    let src = r#"
function reflect_helper(v: int32) -> int32 {
    return v * 2;
}

offer function main() -> int32 {
    return reflect_helper(21);
}
"#;
    let out = graph_of(src, false);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}
