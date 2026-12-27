//! Host rows are ordinary decls (the one-package law): any package's
//! modules may declare `host fn` rows beside ordinary source, the
//! demand side derives them from the pkg's own text, and a consumer
//! compiles against them with no hand-written Rust surface —
//! `pkgs/ink/rut/` and 03-plugin's `server/` load from disk.

mod common;

use common::{empty, load_path, pkg_named};
use rut_driver::bundle::Spec;
use rut_ir::types::{Shape, TY_I32, TY_NIL, TY_OPAQUE, TY_STR};
use rut_vm::OpaqueRef;
use std::collections::BTreeMap;

const SERVER_DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../examples/03-plugin/server"
);

/// The ink pkg through its crate's zip (the crate is the package's
/// only door; the bodies install separately through `rut_ink::pkg(..)`).
fn ink_pkg() -> rut_driver::Pkg {
    rut_driver::Bundle::parse(rut_ink::ZIP)
        .expect("a package crate's zip is the packer's own bytes")
        .pkgs()
        .iter()
        .find(|p| p.name() == "ink")
        .expect("the ink pkg rides in its crate's zip")
        .clone()
}

/// A program of exactly one pkg — the row reads' smallest world.
fn one_pkg_program(pkg: &rut_driver::Pkg) -> rut_driver::Bundle {
    rut_driver::Bundle::builder().pkg(pkg.clone()).build()
}

fn demand_rows(
    plan: &rut_driver::HostPlan,
    package: &str,
) -> BTreeMap<String, (Vec<Shape>, Shape)> {
    plan.demand()
        .rows()
        .iter()
        .filter(|r| r.package.as_ref() == package)
        .map(|r| (r.leaf.to_string(), (r.params.clone(), r.ret)))
        .collect()
}

fn server_plan() -> rut_driver::HostPlan {
    let loaded = load_path(std::path::Path::new(SERVER_DIR), &empty()).unwrap();
    let program = loaded
        .pkgs()
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p))
        .build();
    program.host_plan()
}

fn server_id(plan: &rut_driver::HostPlan, leaf: &str) -> rut_ir::program::HostBindingId {
    plan.binding_id("server", "index.rut", leaf)
        .unwrap_or_else(|| panic!("server row `{leaf}`"))
}

#[test]
fn ink_loads_from_its_zip_with_its_name_scope() {
    let loaded = rut_driver::Bundle::parse(rut_ink::ZIP).expect("the ink package zip loads");
    assert_eq!(loaded.root_spec().map(Spec::pkg), Some("ink"));
    let m = pkg_named(&loaded, "ink");
    // the demand-side ctx partitions the rows the pkg's own source
    // declares (the rows are DERIVED at this door, never stored)
    let program = one_pkg_program(m);
    let plan = program.host_plan();
    let rows = demand_rows(&plan, "ink");
    assert!(plan
        .binding_id("ink", "index.rut", "create_logger")
        .is_some());
    let mut want = BTreeMap::new();
    want.insert(
        "create_logger".to_string(),
        (vec![Shape::elem(TY_STR)], Shape::elem(TY_OPAQUE)),
    );
    want.insert(
        "logger_log".to_string(),
        (
            vec![
                Shape::elem(TY_OPAQUE),
                Shape::elem(TY_I32),
                Shape::elem(TY_STR),
            ],
            Shape::elem(TY_NIL),
        ),
    );
    assert_eq!(rows, want, "the two root rows, flat: {rows:?}");
}

#[test]
fn server_loads_from_disk() {
    let loaded = load_path(std::path::Path::new(SERVER_DIR), &empty()).expect("server loads");
    assert_eq!(loaded.root_spec().map(Spec::pkg), Some("server"));
    let m = pkg_named(&loaded, "server");
    let plan = one_pkg_program(m).host_plan();
    let rows = demand_rows(&plan, "server");
    assert!(plan
        .binding_id("server", "index.rut", "subscribe")
        .is_some());
    let mut want = BTreeMap::new();
    want.insert(
        "subscribe".to_string(),
        (
            vec![
                Shape::elem(TY_OPAQUE),
                Shape::elem(TY_STR),
                Shape::elem(TY_STR),
            ],
            Shape::elem(TY_NIL),
        ),
    );
    want.insert(
        "emit".to_string(),
        (
            vec![
                Shape::elem(TY_OPAQUE),
                Shape::elem(TY_STR),
                Shape::elem(TY_STR),
            ],
            Shape::elem(TY_NIL),
        ),
    );
    assert_eq!(rows, want, "the two root rows, flat: {rows:?}");
}

#[test]
fn a_consumer_compiles_against_a_loaded_host_pkg() {
    let server = load_path(std::path::Path::new(SERVER_DIR), &empty()).unwrap();
    let compile_app = |src: &str| {
        let mut program = rut_driver::Bundle::builder();
        for p in server.pkgs().iter().cloned() {
            program = program.pkg(p);
        }
        program = program.pkg(
            // the app DECLARES its use (the server host rows)
            rut_driver::Pkg::builder("app", src)
                .manifest(rut_driver::Manifest::lib("app", &["server"]))
                .build(),
        );
        program = program.root("app");
        rut_driver::Session::builder()
            .bundle(program.build())
            .build()
            .compile()
            .unwrap()
    };
    let out = compile_app(
        "\n\
         import { subscribe, emit } from \"server\";\n\
         offer function main() -> nil {\n\
         \x20   let bus: opaque = opaque(0);\n\
         \x20   subscribe(bus, \"join\", \"on_join\");\n\
         \x20   emit(bus, \"join\", \"ada\");\n\
         }\n",
    );
    assert!(out.graph.diags.is_empty(), "diags: {:?}", out.graph.diags);
    assert!(out.graph.program.is_some());

    // a mistyped call is a compile diagnostic, not a call-time surprise
    let out = compile_app(
        "\n\
         import { subscribe } from \"server\";\n\
         offer function main() -> nil {\n\
         \x20   subscribe(\"not a bus\", \"join\", \"on_join\");\n\
         }\n",
    );
    assert!(
        out.graph
            .diags
            .iter()
            .any(|d| d.msg.contains("`opaque`") || d.msg.contains("argument")),
        "the mistyped call must be diagnosed: {:?}",
        out.graph.diags
    );
}

// ---- the crossing set: a non-crossing signature is a compile diag ----

/// The compile's diags over one composed pkg — the row checks' answer.
fn compile_diags(pkg: rut_driver::Pkg) -> Vec<String> {
    let name = pkg.name().to_string();
    let program = rut_driver::Bundle::builder().pkg(pkg).root(&name).build();
    match rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
    {
        Ok(out) => out.graph.diags.iter().map(|d| d.msg.clone()).collect(),
        Err(e) => vec![e.msg],
    }
}

#[test]
fn non_crossing_signatures_refuse_at_compile() {
    // the crossing-set rule holds: a host signature over anything but
    // the crossing set is a compile diagnostic, naming the offender
    let pkg =
        rut_driver::Pkg::builder("test", "export host function bad(v: [str]) -> str;\n").build();
    let diags = compile_diags(pkg);
    assert!(
        diags.iter().any(|d| d.contains("bad")),
        "the diag names the offender: {diags:?}"
    );

    // the `?` lane is one level deep over a crossing elem: `?i32`
    // crosses, a nested `?` still refuses
    let pkg =
        rut_driver::Pkg::builder("test", "export host function takes_ptr(p: ?i32);\n").build();
    assert!(
        compile_diags(pkg).is_empty(),
        "a ?i32 param crosses: the one-lane table answers its boot row"
    );
    let pkg =
        rut_driver::Pkg::builder("test", "export host function takes_ptr(p: ??i32);\n").build();
    let diags = compile_diags(pkg);
    assert!(
        diags.iter().any(|d| d.contains("takes_ptr")),
        "a nested optional refuses: {diags:?}"
    );

    // a `self` receiver cannot cross
    let pkg =
        rut_driver::Pkg::builder("test", "export host function probe(self) -> nil;\n").build();
    let diags = compile_diags(pkg);
    assert!(
        diags.iter().any(|d| d.contains("probe")),
        "a self receiver refuses: {diags:?}"
    );

    // and a pkg that does not parse answers its syntax errors
    let pkg = rut_driver::Pkg::builder("test", "export host function broken(;\n").build();
    let diags = compile_diags(pkg);
    assert!(!diags.is_empty(), "parse failures refuse: {diags:?}");
}

#[test]
fn ordinary_rows_ride_beside_host_rows() {
    // the one-package law: a `pub const` row, an ordinary fn, and a
    // host row are ALL just decls of one package — nothing refuses,
    // and the const folds like any module const
    let pkg = rut_driver::Pkg::builder(
        "test",
        "export const PI: f64 = 3.141592653589793;\nexport host function ping() -> bool;\nexport function ts() -> f64 { return PI; }\n",
    )
    .build();
    let program = rut_driver::Bundle::builder().pkg(pkg).build();
    let plan = program.host_plan();
    let rows = demand_rows(&plan, "test");
    assert!(rows.contains_key("ping"), "{rows:?}");
    assert!(plan.binding_id("test", "index.rut", "ping").is_some());
}

#[test]
fn a_staged_builtin_rows_are_expected_never_skipped() {
    // the distillation hides nothing under the reserved name: a staged
    // `builtin`'s rows are expected like any other pkg's, so a host's
    // `verify_against` names them — the drift is no longer hidden (the
    // compose door refuses the non-engine trees; this door distills
    // exactly what was staged)
    let program = rut_driver::Bundle::builder()
        .pkg(rut_driver::Pkg::builder("builtin", "export host function probe() -> i64;\n").build())
        .build();
    let plan = program.host_plan();
    let expected = plan.expected();
    let id = plan
        .binding_id("builtin", "index.rut", "probe")
        .expect("the staged builtin's probe row");
    assert!(
        expected.contains_key(&id),
        "the staged builtin's rows are expected, never skipped: {expected:?}"
    );
}

// ---- the load-time binding contract: host rows ↔ host impl ----
// Registration is PRE-VM now: the registry is built, checked against the
// session's declared surface, and handed to `Vm::new`, which joins it
// against the program's host thunks.

/// The magic-lane `server` bodies: the closure's Rust shape IS the
/// declared row — `(OpaqueRef, &str, &str) -> ()`. `second` swaps emit's
/// second param type to fabricate a runtime drift for the panic tests
/// (a Rust-side drift cannot compile anymore — decision 7's point).
fn server_registry(emit_second: Option<rut_ir::types::TypeId>) -> rut_vm::interp::HostRegistry {
    let plan = server_plan();
    let mut hosts = rut_vm::interp::HostRegistry::new();
    rut_vm::register!(
        hosts,
        server_id(&plan, "subscribe"),
        (OpaqueRef, &str, &str) -> (),
        |_vm: &mut rut_vm::interp::Vm, _bus: OpaqueRef, _t: &str, _h: &str| (),
    );
    match emit_second {
        // the declared shape — `(OpaqueRef, str, str)`
        None | Some(TY_STR) => rut_vm::register!(
            hosts,
            server_id(&plan, "emit"),
            (OpaqueRef, &str, &str) -> (),
            |_vm: &mut rut_vm::interp::Vm, _bus: OpaqueRef, _t: &str, _h: &str| (),
        ),
        // a fabricated runtime drift: i64 where the row declares str
        // (a RUST-side drift cannot compile anymore — that is decision 7)
        Some(rut_ir::types::TY_I64) => rut_vm::register!(
            hosts,
            server_id(&plan, "emit"),
            (OpaqueRef, i64, &str) -> (),
            |_vm: &mut rut_vm::interp::Vm, _bus: OpaqueRef, _n: i64, _h: &str| (),
        ),
        Some(_) => unreachable!(),
    }
    hosts
}

fn server_expected() -> rut_vm::interp::ExpectedHostFns {
    server_plan().expected()
}

#[test]
fn a_matching_binding_table_verifies() {
    let expected = server_expected();
    assert_eq!(
        expected.len(),
        2,
        "exactly the two server fns: {expected:?}"
    );
    assert!(expected.contains_key(&server_id(&server_plan(), "subscribe")));
    let hosts = server_registry(Some(TY_STR));
    hosts.verify_against(&expected); // no panic — the contract holds
}

#[test]
#[should_panic(expected = "declared by a mounted package but never bound")]
fn a_missing_body_panics_early() {
    let plan = server_plan();
    let expected = plan.expected();
    // `emit` never registered — the panic names it, before the Vm exists
    let mut hosts = rut_vm::interp::HostRegistry::new();
    rut_vm::register!(
        hosts,
        server_id(&plan, "subscribe"),
        (OpaqueRef, &str, &str) -> (),
        |_vm: &mut rut_vm::interp::Vm, _bus: OpaqueRef, _t: &str, _h: &str| (),
    );
    hosts.verify_against(&expected);
}

#[test]
#[should_panic(expected = "signature drift")]
fn a_drifted_signature_panics_early() {
    use rut_ir::types::TY_I64;
    let expected = server_expected();
    // the binding took an i64 where the row declares a str
    let hosts = server_registry(Some(TY_I64));
    hosts.verify_against(&expected);
}

#[test]
#[should_panic(expected = "declared by no mounted package")]
fn an_undeclared_binding_panics_early() {
    let expected = server_expected();
    // a body for a fn no package declares — a typo'd binding caught
    // here instead of trapping mid-run
    let mut hosts = server_registry(Some(TY_STR));
    rut_vm::register!(
        hosts,
        rut_ir::program::HostBindingId::from_bits(999),
        (OpaqueRef, &str, &str) -> (),
        |_vm: &mut rut_vm::interp::Vm, _bus: OpaqueRef, _t: &str, _h: &str| (),
    );
    hosts.verify_against(&expected);
}

#[test]
fn the_vm_new_join_refuses_an_unbound_thunk() {
    // a program with ONE host thunk; an empty registry cannot boot it —
    // the error names the fn (declared ⊆ bound, at boot)
    let mut prog = rut_ir::program::Program {
        types: rut_ir::types::TypeTable::boot(),
        ..rut_ir::program::Program::default()
    };
    prog.funcs
        .push(rut_ir::program::Func::Host(rut_ir::program::HostFuncCode {
            binding: rut_ir::program::HostBindingId::from_bits(0),
            label: "server:probe".into(),
            params: vec![TY_STR],
            ret: TY_NIL,
        }));
    prog.finish();
    let limits = rut_vm::interp::Limits::default();
    let err = match rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog.clone()))
        .limits(limits.clone())
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
    {
        Err(t) => t,
        Ok(_) => panic!("an empty registry must not boot a program with host thunks"),
    };
    assert!(
        err.msg.contains("server:probe") && err.msg.contains("never bound"),
        "the boot error names the unbound thunk: {}",
        err.msg
    );
    // with the body registered, the same program boots
    let mut hosts = rut_vm::interp::HostRegistry::new();
    rut_vm::register!(
        hosts,
        rut_ir::program::HostBindingId::from_bits(0),
        (&str,) -> (),
        |_vm: &mut rut_vm::interp::Vm, _s: &str| ()
    );
    assert!(rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits.clone())
        .hosts(hosts)
        .build()
        .is_ok());
}

// ---- the installer lane: `host_pkg_context` + `install_host_pkg` ----

#[test]
fn host_pkg_context_partitions_per_pkg_and_keeps_async_rows_one_row() {
    // the ctx partitions the mounted pkgs' rows by scope (the pkg
    // name — the registration naming has no override) and expands async
    // rows into their family
    // ink, through its crate's zip; engine's single row spelled inline
    let ink = ink_pkg();
    let engine = rut_driver::Pkg::builder(
        "engine",
        "export host async function probe(k: str) -> bool;\n",
    )
    .build();
    let program = rut_driver::Bundle::builder().pkg(ink).pkg(engine).build();
    let plan = program.host_plan();
    let ctx = plan.context();
    let ink_rows = demand_rows(&plan, "ink");
    assert!(ink_rows.contains_key("create_logger"));
    assert!(ink_rows.contains_key("logger_log"));
    assert!(!ink_rows.contains_key("probe"), "rows never cross scopes");
    let engine_rows = demand_rows(&plan, "engine");
    assert!(engine_rows.contains_key("probe"), "{engine_rows:?}");
    assert_eq!(
        engine_rows["probe"].1,
        Shape::future(Shape::elem(rut_ir::types::TY_BOOL)),
        "the async row answers Future<bool>"
    );
    for suffix in ["__start", "__yield", "__take", "__cancel"] {
        assert!(
            !engine_rows.contains_key(&format!("probe{suffix}")),
            "no family row probe{suffix}"
        );
    }
    assert!(plan.binding_id("engine", "index.rut", "probe").is_some());
    assert!(plan
        .binding_id("ink", "index.rut", "create_logger")
        .is_some());

    assert_eq!(program.expected_host_fns(), plan.expected());

    let mut hosts = rut_vm::interp::HostRegistry::new();
    for h in rut_ink::pkg(|_| {}).hosts {
        plan.install_pkg(&mut hosts, &ctx, h);
    }
    let err = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        hosts.verify_against(&ctx.flatten());
    }))
    .err()
    .and_then(|e| e.downcast_ref::<String>().cloned())
    .expect("verify panics on the uninstalled engine rows");
    let engine_id = plan
        .binding_id("engine", "index.rut", "probe")
        .expect("engine probe");
    assert!(
        err.contains(&format!("#{engine_id}")) && err.contains("never bound"),
        "{err}"
    );
}

#[test]
fn a_missing_installer_panics_naming_the_pkg_and_blanket_installs_boot_clean() {
    // the e2e contract: TWO host pkgs mounted, one installer missing —
    // the net (`Vm::new`) panics naming the pkg; installing BOTH over a
    // session that mounts a subset boots clean (the inert-merge law)
    use rut_vm::interp::{HostRegistry, Limits, Vm};

    let ink = ink_pkg();
    let server = rut_driver::Pkg::builder(
        "server",
        "export host function subscribe(bus: opaque, topic: str, handler: str) -> nil;\n",
    )
    .build();
    let program = rut_driver::Bundle::builder()
        .pkg(ink)
        .pkg(server)
        .pkg(
            // the app DECLARES its uses (both host rows)
            rut_driver::Pkg::builder(
                "app",
                "import { create_logger } from \"ink\";\nimport { subscribe } from \"server\";\noffer function main() -> opaque {\n    let log = create_logger(\"t\");\n    let bus: opaque = opaque(0);\n    subscribe(bus, \"join\", \"on_join\");\n    return log;\n}\n",
            )
            .manifest(rut_driver::Manifest::lib("app", &["ink", "server"]))
            .build(),
        )
        .root("app")
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program.clone())
        .build()
        .compile()
        .unwrap();
    assert!(
        compiled.graph.diags.is_empty(),
        "{:?}",
        compiled.graph.diags
    );
    let plan = compiled.host_plan().clone();
    let prog = std::rc::Rc::new(compiled.graph.program.expect("linked"));
    let limits = Limits::default();

    // ONE installer (ink's) ran; server's never did — the boot
    // refuses naming the missing pkg's row (the net: today's join)
    let ctx = plan.context();
    let mut hosts = HostRegistry::new();
    plan.install_engine(&mut hosts);
    for h in rut_ink::pkg(|_| {}).hosts {
        plan.install_pkg(&mut hosts, &ctx, h);
    }
    let err = match Vm::builder()
        .program(prog.clone())
        .limits(limits.clone())
        .hosts(hosts)
        .build()
    {
        Err(t) => t,
        Ok(_) => panic!("a missing installer must not boot the program"),
    };
    assert!(err.msg.contains("server:subscribe"), "{}", err.msg);
    assert!(err.msg.contains("never bound"), "{}", err.msg);

    // the blanket install: BOTH pkgs installed, boots clean
    let mut hosts = HostRegistry::new();
    plan.install_engine(&mut hosts);
    for h in rut_ink::pkg(|_| {}).hosts {
        plan.install_pkg(&mut hosts, &ctx, h);
    }
    rut_vm::register!(
        hosts,
        plan.binding_id("server", "index.rut", "subscribe")
            .expect("server subscribe"),
        (OpaqueRef, &str, &str) -> (),
        |_vm: &mut rut_vm::interp::Vm, _b: OpaqueRef, _t: &str, _h: &str| ()
    );
    let mut vm = Vm::builder()
        .program(prog)
        .limits(limits.clone())
        .hosts(hosts)
        .build()
        .expect("the blanket install boots");
    let _: OpaqueRef = vm.call("main", ()).expect("main");
}

/// Two loaded package keys claiming one name keep separate bindings;
/// a direct `.host(..)` offer names the package by bare name alone, so
/// the ambiguous binding panics instead of guessing one key.
#[test]
fn two_same_name_specs_keep_separate_bindings_and_ambiguous_host_panics() {
    use rut_compiler::{LoadedPackages, Manifest, ModuleSource, Spec, StagedPkg};
    let spec1 = Spec::of("duo", 1).expect("a package name");
    let spec2 = Spec::of("duo", 2).expect("a package name");
    let staged = |spec: Spec| StagedPkg {
        spec,
        files: vec![ModuleSource::root(
            "export host function f() -> i64;\n".to_string(),
        )],
        manifest: Manifest::lib("duo", &[]),
        declared_by: None,
        engine_builtin: false,
    };
    let loaded = LoadedPackages::from_staged(vec![staged(spec1.clone()), staged(spec2.clone())]);
    assert_eq!(loaded.specs_named("duo").len(), 2);
    let plan = rut_driver::HostPlan::from_packages(&loaded);
    let id1 = plan
        .binding_id_in(&spec1, "index.rut", "f")
        .expect("first key's row");
    let id2 = plan
        .binding_id_in(&spec2, "index.rut", "f")
        .expect("second key's row");
    assert_ne!(id1, id2, "same-name specs keep separate binding ids");
    assert!(
        plan.binding_id("duo", "index.rut", "f").is_none(),
        "a bare name naming two keys has no unique locator"
    );
    let err = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        plan.bind_pkg(rut_vm::HostPkg::new("duo"));
    }))
    .expect_err("binding a bare ambiguous host pkg panics");
    let msg = err
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| err.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default();
    assert!(msg.contains("ambiguous"), "{msg}");
    assert!(msg.contains("duo"), "{msg}");
}
