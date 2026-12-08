//! The reflect surface's acceptance gate (phase 3A): `core::reflect`
//! is the manifest-declared door — a program imports it ONLY where its
//! own manifest declares `builtin: { reflect: true }` (the gate is the
//! use-line name resolution; the message mirrors the import-gate law),
//! while `core::ty::is_same_type` — the ungated static question —
//! needs no declaration. The smoke run proves the doors end to end:
//! the rows are the linked program's own tables, read-only.

use rut_ast::parser::Mode;

/// One source pkg over the auto core, optionally declaring the
/// reflect capability. Closure and shape refusals come back as one
/// span-0 diagnostic.
fn graph_of(src: &str, reflect: bool) -> rut_driver::GraphOutput {
    let manifest = rut_driver::Manifest {
        builtin: rut_driver::Builtin { reflect },
        ..rut_driver::Manifest::lib("app", &[])
    };
    match rut_driver::Session::builder()
        .bundle(
            rut_driver::BundleBuilder::module("app", src, Mode::Impl)
                .manifest(manifest)
                .build(),
        )
        .build()
        .compile()
    {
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

fn vm_for(src: &str) -> rut_vm::interp::Vm {
    let out = graph_of(src, true);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("linked program");
    rut_vm::verify::verify(&prog).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm")
}

const GATE_SRC: &str = r#"
use core::reflect::{ Value };
entry fn main() -> i32 { return 0; }
"#;

#[test]
fn reflect_import_requires_the_manifest_flag() {
    let out = graph_of(GATE_SRC, false);
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg == "`core::reflect` is not in scope — declare `builtin: { reflect: true }` in rut.jsonc"),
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
use core::reflect::{ Value };
entry fn main() -> i32 { return 0; }
"#;
    let out = graph_of(qualified, false);
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("`core::reflect` is not in scope")),
        "the qualified spelling gates too: {:?}",
        out.diags
    );
    let module = r#"
use core::{ reflect };
entry fn main() -> i32 { return 0; }
"#;
    let out = graph_of(module, false);
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("`core::reflect` is not in scope")),
        "the module-leaf spelling gates too: {:?}",
        out.diags
    );
}

#[test]
fn is_same_type_needs_no_manifest() {
    // the ungated static question: identity comparison answers at
    // compile time, no table read, no declaration
    let src = r#"
use core::{ is_same_type };
entry fn main() -> i32 {
    if (is_same_type<i32, i32>()) { return 1; }
    return 0;
}
"#;
    let out = graph_of(src, false);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}

/// The qualified-head bypass pin: `core::reflect::type_of<i32>()` with
/// NO `use` line resolves through the dep-module walk, not the use
/// lane — the same per-pkg gate answers there, with the same message
/// (and nothing else diagnoses alongside it).
#[test]
fn qualified_call_heads_gate_like_use_lines() {
    let src = r#"
entry fn main() -> i32 {
    let t = core::reflect::type_of<i32>();
    return 0;
}
"#;
    let out = graph_of(src, false);
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg == "`core::reflect` is not in scope — declare `builtin: { reflect: true }` in rut.jsonc"),
        "the qualified spelling answers the gate: {:?}",
        out.diags
    );
    assert_eq!(out.diags.len(), 1, "one diag: {:?}", out.diags);
}

/// The qualified value head (`core::reflect::X` with no `use`) is the
/// same gate — the dep-module value walk never sees the module either.
#[test]
fn qualified_value_heads_gate_like_use_lines() {
    let src = r#"
entry fn main() -> i32 {
    let f = core::reflect::type_of;
    return 0;
}
"#;
    let out = graph_of(src, false);
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg == "`core::reflect` is not in scope — declare `builtin: { reflect: true }` in rut.jsonc"),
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
entry fn main() -> i32 {
    let t = core::reflect::type_of<i32>();
    if (t.name() != "i32") { return 1; }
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
entry fn main() -> u32 {
    let x = __builtin_typeof i32;
    return x;
}
"#;
    let out = graph_of(src, false);
    assert!(
        out.diags.iter().any(|d| d.msg
            == "`__builtin_*` is a compiler builtin — only core and core_host may spell it"),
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
}

// ---- the doors, end to end: the rows read the linked program's own
// tables ----

#[test]
fn the_value_doors_round_trip_a_struct() {
    let mut vm = vm_for(
        r#"
use core::reflect::{ Value, Kind, type_of };

pub struct Point {
    pub x: i32;
    pub y: i32;
    pub fn new(x: i32, y: i32) -> Point { return Point { x: x, y: y }; }
}

fn kind_name(v: Value) -> str {
    return when (v.kind()) {
        Kind::Struct -> "struct",
        Kind::I32 -> "i32",
        else -> "other",
    };
}

entry fn main() -> i32 {
    let v = Value::of<Point>(Point::new(7, 9));
    if (kind_name(v) != "struct") { return 1; }
    let t = v.ty();
    if (t.field_count() != 2) { return 2; }
    if (t.field_name(0) != "x") { return 3; }
    let fx = v.field(0)!;
    if (fx.get<i32>()! != 7) { return 4; }
    let moved = Value::of<Point>(Point::new(1, 2));
    if (!moved.set_field(0, Value::of<i32>(5))) { return 5; }
    if (moved.field(0)!.get<i32>()! != 5) { return 6; }
    let nine = Value::of<i32>(9);
    if (kind_name(nine) != "i32") { return 7; }
    if (nine.get<i64>() != nil) { return 8; }
    if (nine.get<i32>()! != 9) { return 9; }
    if (type_of<Point>().name() != "Point") { return 10; }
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
use core::reflect::{ Value, type_of };

pub interface Start {
    fn begin() -> i32;
}

pub struct Widget impl Start {
    pub x: i32;
    pub fn begin() -> i32 { return 42; }
    pub fn new(x: i32) -> Widget { return Widget { x: x }; }
}

pub enum Color { Red, Green }

entry fn main() -> i32 {
    let t = type_of<Widget>();
    // field_name(-1) is "" — field 0's name would be "x"
    if (t.field_name(-1) != "") { return 1; }
    // field_type(-1) is nil — field 0's type would be i32's handle
    if (t.field_type(-1) != nil) { return 2; }
    // field_visible(-1) is false — field 0 IS visible, so a clamp
    // would answer true
    if (t.field_visible(-1)) { return 3; }
    // member_name(-1) is "" — Color's member 0 would be "Red"
    let c = type_of<Color>();
    if (c.member_name(-1) != "") { return 4; }
    // dispatch at m < 0 is the undeclared nil — method 0 is live and
    // would answer 42
    let v = Value::of<Widget>(Widget::new(1));
    let d = v.ty().dispatch(type_of<Start>(), -1, []);
    if (d != nil) { return 5; }
    // the control: method 0 at the SAME type answers — the nil above
    // is the miss, not a dead lane
    let d0 = v.ty().dispatch(type_of<Start>(), 0, []);
    if (d0 == nil) { return 6; }
    if (d0!.get<i32>()! != 42) { return 7; }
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
use core::reflect::{ Value, Kind, type_of };

entry fn main() -> i32 {
    let xs: [i32] = [1, 2, 3];
    let v = Value::of<[i32]>(xs);
    if (v.kind() != Kind::Array) { return 1; }
    if (v.len()! != 3) { return 2; }
    if (v.at(1)!.get<i32>()! != 2) { return 3; }

    let ages: map<str, i32> = map<str, i32>{ "apple": 1, "pear": 2 };
    let m = Value::of<map<str, i32>>(ages);
    if (m.kind() != Kind::Map) { return 4; }
    if (m.len()! != 2) { return 5; }
    let pairs = m.entries()!;
    if (pairs[0].0.get<str>()! != "apple") { return 6; }
    if (pairs[0].1.get<i32>()! != 1) { return 7; }

    let built = Value::of_map(type_of<map<str, i32>>(), [
        (Value::of<str>("pear"), Value::of<i32>(2)),
        (Value::of<str>("fig"), Value::of<i32>(3)),
        (Value::of<str>("pear"), Value::of<i32>(9)),
    ])!;
    if (built.len()! != 2) { return 8; }
    let back = built.entries()!;
    if (back[0].1.get<i32>()! != 9) { return 9; }
    return 0;
}
"#,
    );
    let v: i32 = vm.call::<_, i32>("main", ()).expect("run");
    assert_eq!(v, 0, "the container ladder failed at step {v}");
}

// ---- the re-export hole: a flag-declaring dep must not leak the
// capability to undeclared importers through its own surface ----

const REEXPORT_DEP_SRC: &str = "pub use core::reflect::{ Value, type_of };\n";
const REEXPORT_ROOT_SRC: &str = r#"
use probe_dep::{ Value, type_of };

entry fn main() -> i32 {
    let v = Value::of<i32>(5);
    let t = type_of<i32>();
    if (v.get<i32>()! != 5) { return 1; }
    if (t.name() != "i32") { return 2; }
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
        ..rut_driver::Manifest::lib("probe_dep", &["core"])
    };
    let root_manifest = rut_driver::Manifest {
        builtin: rut_driver::Builtin {
            reflect: root_declares,
        },
        ..rut_driver::Manifest::lib("app", &["probe_dep"])
    };
    rut_driver::BundleBuilder::module("app", root_src, Mode::Impl)
        .manifest(root_manifest)
        .pkg(
            rut_driver::Pkg::builder("probe_dep", dep_src, Mode::Impl)
                .manifest(dep_manifest)
                .build(),
        )
        .build()
}

fn graph_of_world(world: rut_driver::Bundle) -> rut_driver::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(world)
        .build()
        .compile()
    {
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
            d.msg
            == "`core::reflect` is not in scope — declare `builtin: { reflect: true }` in rut.jsonc"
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
    rut_vm::verify::verify(&prog).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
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
            d.msg
            == "`core::reflect` is not in scope — declare `builtin: { reflect: true }` in rut.jsonc"
        }),
        "the dep's own compile refuses first: {:?}",
        out.diags
    );
}

/// The compiled-lane pin (the CLI probe's shape): the packed compiled
/// dep carries the origin marker on its surface, and the undeclared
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
        dep.join("src/mod.rut"),
        "pub use core::reflect::{ Value, type_of };\n",
    )
    .unwrap();
    let bytes = {
        let fs = rut_native::Disk::new();
        rut_driver::Packer::builder(&fs, &rut_native::MemDepot::new())
            .mode(rut_driver::PackMode::Bin)
            .build()
            .pack(&dep.to_string_lossy())
            .expect("pack")
            .bytes()
            .to_vec()
    };
    let loaded = rut_driver::Bundle::parse(&bytes).expect("load");

    // the undeclared consumer: the re-exported names refuse at the
    // binding (the marker rode the compiled surface)
    let refused = loaded
        .pkgs()
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p))
        .pkg(
            rut_driver::Pkg::builder(
                "consumer",
                "use probe_dep::{ Value, type_of };\n\n\
                 entry fn go() -> i32 {\n\
                 \x20   return 0;\n\
                 }\n",
                Mode::Impl,
            )
            .manifest(rut_driver::Manifest::lib("consumer", &["probe_dep"]))
            .build(),
        )
        .build();
    let g = rut_driver::Session::builder()
        .bundle(refused)
        .entrypoint("consumer")
        .build()
        .compile();
    let diags = match g {
        Ok(c) => c.graph.diags,
        Err(e) => vec![rut_lexer::diag::Diag::new(
            rut_lexer::span::Span::new(0, 0),
            e.msg,
        )],
    };
    assert_eq!(
        diags.len(),
        2,
        "both re-exported leaves gate (Value + type_of): {diags:?}"
    );
    assert!(
        !diags.is_empty()
            && diags.iter().all(|d| d.msg
                == "`core::reflect` is not in scope — declare `builtin: { reflect: true }` in rut.jsonc"),
        "the compiled dep's re-export refuses with the gate message alone (both leaves): {diags:?}"
    );

    // the declaring consumer: the same compiled dep answers
    let allowed = loaded
        .pkgs()
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p))
        .pkg(
            rut_driver::Pkg::builder(
                "consumer",
                "use probe_dep::{ Value, type_of };\n\n\
                 entry fn go() -> i32 {\n\
                 \x20   let v = Value::of<i32>(5);\n\
                 \x20   let t = type_of<i32>();\n\
                 \x20   if (v.get<i32>()! != 5) { return 1; }\n\
                 \x20   if (t.name() != \"i32\") { return 2; }\n\
                 \x20   return 0;\n\
                 }\n",
                Mode::Impl,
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
        .entrypoint("consumer")
        .build()
        .compile()
        .expect("compile");
    assert!(g.graph.diags.is_empty(), "{:?}", g.graph.diags);
    let flat = rut_core::link::flatten(g.graph.program.expect("linked"));
    rut_vm::verify::verify(&flat).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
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
// line), and the manifest-gated core::reflect path stays green ----

/// The reviewer's probe: a plain `core_host` dep, no `builtin` table,
/// the raw row called — the namespace law refuses at the use line.
#[test]
fn the_core_host_reflect_rows_refuse_outside_core() {
    let manifest = rut_driver::Manifest::lib("app", &["core_host"]);
    let src = r#"
use core_host::{ reflect_type_name };

entry fn main() -> u32 {
    return reflect_type_name(0);
}
"#;
    let out = match rut_driver::Session::builder()
        .bundle(
            rut_driver::BundleBuilder::module("app", src, Mode::Impl)
                .manifest(manifest)
                .build(),
        )
        .build()
        .compile()
    {
        Ok(c) => c.graph,
        Err(e) => rut_driver::GraphOutput {
            diags: vec![rut_lexer::diag::Diag::new(
                rut_lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    };
    assert_eq!(out.diags.len(), 1, "one diag: {:?}", out.diags);
    assert!(
        out.diags[0].msg
            == "`core_host::reflect_*` is engine plumbing — only core and core_host may spell it",
        "the namespace law's diagnostic: {:?}",
        out.diags
    );
}

/// The control: plain core_host rows bind for a declaring dep exactly
/// as before — the family gate names `reflect_*`, not core_host.
#[test]
fn plain_core_host_rows_still_bind() {
    let manifest = rut_driver::Manifest::lib("app", &["core_host"]);
    // the row binds and lowers (the box drops — plain core_host rows
    // answer opaque, core's wrappers own the typed reads)
    let src = r#"
use core_host::{ capture_stacktrace };

entry fn main() -> i32 {
    capture_stacktrace();
    return 0;
}
"#;
    let out = rut_driver::Session::builder()
        .bundle(
            rut_driver::BundleBuilder::module("app", src, Mode::Impl)
                .manifest(manifest)
                .build(),
        )
        .build()
        .compile()
        .expect("compile");
    assert!(out.graph.diags.is_empty(), "{:?}", out.graph.diags);
}

/// A user's own `reflect_*` name is an ordinary name — the family gate
/// keys on the `core_host` head, never the name alone.
#[test]
fn a_users_own_reflect_named_fn_is_ordinary() {
    let src = r#"
fn reflect_helper(v: i32) -> i32 {
    return v * 2;
}

entry fn main() -> i32 {
    return reflect_helper(21);
}
"#;
    let out = graph_of(src, false);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}

/// The re-export route dies at the middle pkg: its own use line is
/// the gated spelling, so a chain can never compose the rows.
#[test]
fn reexport_of_the_rows_refuses_at_the_middle_pkg() {
    let dep_manifest = rut_driver::Manifest::lib("rows_dep", &["core_host"]);
    let dep_src = "pub use core_host::{ reflect_type_name };\n";
    let root_manifest = rut_driver::Manifest::lib("app", &["rows_dep"]);
    let root_src = r#"
use rows_dep::{ reflect_type_name };

entry fn main() -> u32 {
    return reflect_type_name(0);
}
"#;
    let world = rut_driver::BundleBuilder::module("app", root_src, Mode::Impl)
        .manifest(root_manifest)
        .pkg(
            rut_driver::Pkg::builder("rows_dep", dep_src, Mode::Impl)
                .manifest(dep_manifest)
                .build(),
        )
        .build();
    let out = match rut_driver::Session::builder()
        .bundle(world)
        .build()
        .compile()
    {
        Ok(c) => c.graph,
        Err(e) => rut_driver::GraphOutput {
            diags: vec![rut_lexer::diag::Diag::new(
                rut_lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    };
    assert!(
        out.diags.iter().any(|d| d.msg
            == "`core_host::reflect_*` is engine plumbing — only core and core_host may spell it"),
        "the middle pkg's own use line refuses: {:?}",
        out.diags
    );
}

// ---- the exemption's identity: the gates key on the ENGINE-MOUNTED
// core tree's marker, never the user-controlled spec string — a pkg
// merely NAMED core/core_host is the mount law's refusal, and the
// real tree keeps every exemption (the pins above stay green) ----

/// P7: a root pkg merely NAMED `core` — it carries no engine marker,
/// so the core-only exemptions never apply to it: the raw-row use
/// refuses with the namespace diagnostic (the fake cannot even pull
/// the real tree out of the world by name — the auto-offer honors the
/// first claim, and the gates treat the claimant as what it is).
#[test]
fn a_root_pkg_named_core_gains_no_exemption() {
    let src = r#"
use core_host::{ reflect_type_name };

entry fn main() -> u32 {
    return reflect_type_name(0);
}
"#;
    let out = match rut_driver::Session::builder()
        .bundle(
            rut_driver::BundleBuilder::module("core", src, Mode::Impl)
                .manifest(rut_driver::Manifest::lib("core", &["core_host"]))
                .build(),
        )
        .build()
        .compile()
    {
        Ok(c) => c.graph,
        Err(e) => rut_driver::GraphOutput {
            diags: vec![rut_lexer::diag::Diag::new(
                rut_lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    };
    assert!(
        out.diags.iter().all(|d| d.msg
            == "`core_host::reflect_*` is engine plumbing — only core and core_host may spell it"),
        "the forged name gains no exemption: {:?}",
        out.diags
    );
    assert!(
        !out.diags.is_empty(),
        "the forged-name world refuses: {:?}",
        out.diags
    );
}

/// P7b: the same forgery as a wrapping dep named `core` consumed by an
/// ordinary undeclared app — the wrapping unit is non-exempt, its raw
/// row use refuses, and the chain never composes.
#[test]
fn a_wrapping_dep_named_core_gains_no_exemption() {
    let dep_src = "pub use core_host::{ reflect_type_name };\n";
    let root_src = r#"
use core::{ reflect_type_name };

entry fn main() -> u32 {
    return reflect_type_name(0);
}
"#;
    let world = rut_driver::BundleBuilder::module("app", root_src, Mode::Impl)
        .manifest(rut_driver::Manifest::lib("app", &["core"]))
        .pkg(
            rut_driver::Pkg::builder("core", dep_src, Mode::Impl)
                .manifest(rut_driver::Manifest::lib("core", &["core_host"]))
                .build(),
        )
        .build();
    let out = match rut_driver::Session::builder()
        .bundle(world)
        .build()
        .compile()
    {
        Ok(c) => c.graph,
        Err(e) => rut_driver::GraphOutput {
            diags: vec![rut_lexer::diag::Diag::new(
                rut_lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    };
    assert!(
        out.diags.iter().all(|d| d.msg
            == "`core_host::reflect_*` is engine plumbing — only core and core_host may spell it"),
        "the forged wrapping dep gains no exemption: {:?}",
        out.diags
    );
    assert!(
        !out.diags.is_empty(),
        "the forged-name world refuses: {:?}",
        out.diags
    );
}
