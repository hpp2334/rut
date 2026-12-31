//! Host rows are ordinary declarations: the `server` fixture declares
//! `subscribe`/`emit` rows over `(opaque, str, str) -> nil`, its
//! provider answers them, and a consumer compiles against the surface
//! and calls them through the fixture policy.

mod common;
use common as rut_vm;
use rut_abi::shape::{Shape, TY_NIL, TY_OPAQUE, TY_STRING};
use std::collections::BTreeMap;

type DemandMap = BTreeMap<(String, String), (Vec<Shape>, Shape)>;

fn app_with_server(src: &str) -> (rut_driver::Bundle, DemandMap) {
    let mut b = rut_driver::Bundle::builder().root("app");
    for p in common::fixture_pkgs("server") {
        b = b.pkg(p.clone());
    }
    let program = b
        .pkg(
            rut_driver::Pkg::builder("app", src)
                .manifest(rut_driver::Manifest::lib("app", &["server"]))
                .build(),
        )
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program.clone())
        .build()
        .compile()
        .expect("composes");
    assert!(compiled.diags().is_empty(), "diags: {:?}", compiled.diags());
    let rows = compiled
        .emitted()
        .expect("emitted")
        .host_demands
        .iter()
        .filter(|d| d.package_name == "server")
        .map(|d| {
            (
                (d.module_path.clone(), d.leaf.clone()),
                (d.params.clone(), d.ret),
            )
        })
        .collect();
    (program, rows)
}

#[test]
fn server_rows_spell_their_crossing_shapes() {
    let (_program, rows) = app_with_server(
        "import { subscribe, emit } from \"server\";\n\
         offer function main() -> nil {\n\
             let bus: opaque = opaque(nil);\n\
             subscribe(bus, \"join\", \"on_join\");\n\
             emit(bus, \"join\", \"ada\");\n\
         }\n",
    );
    let want = (
        vec![
            Shape::elem(TY_OPAQUE),
            Shape::elem(TY_STRING),
            Shape::elem(TY_STRING),
        ],
        Shape::elem(TY_NIL),
    );
    assert_eq!(
        rows.get(&("index.rut".to_string(), "subscribe".to_string())),
        Some(&want),
        "subscribe row: {rows:?}"
    );
    assert_eq!(
        rows.get(&("index.rut".to_string(), "emit".to_string())),
        Some(&want),
        "emit row: {rows:?}"
    );
}

#[test]
fn a_consumer_compiles_against_the_server_fixture_and_runs_the_rows() {
    let (program, _rows) = app_with_server(
        "import { subscribe, emit } from \"server\";\n\
         offer function main() -> nil {\n\
             let bus: opaque = opaque(nil);\n\
             subscribe(bus, \"join\", \"on_join\");\n\
             emit(bus, \"join\", \"ada\");\n\
         }\n",
    );
    let mut vm = common::boot_program(program, rut_vm::interp::Limits::default(), None);
    vm.call::<_, ()>("main", ()).expect("provider rows run");
}

#[test]
fn a_mistyped_call_is_diagnosed() {
    let mut b = rut_driver::Bundle::builder().root("app");
    for p in common::fixture_pkgs("server") {
        b = b.pkg(p.clone());
    }
    let program = b
        .pkg(
            rut_driver::Pkg::builder(
                "app",
                "import { subscribe } from \"server\";\n\
                 offer function main() -> nil {\n\
                     subscribe(\"not a bus\", \"join\", \"on_join\");\n\
                 }\n",
            )
            .manifest(rut_driver::Manifest::lib("app", &["server"]))
            .build(),
        )
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("composes");
    assert!(
        compiled
            .diags()
            .iter()
            .any(|d| d.message.contains("`opaque`") || d.message.contains("argument")),
        "the mistyped call must be diagnosed: {:?}",
        compiled.diags()
    );
}

#[test]
fn non_crossing_signatures_refuse_at_compile() {
    let compile_diags = |src: &str| -> Vec<String> {
        let pkg = rut_driver::Pkg::builder("test", src).build();
        let program = rut_driver::Bundle::builder().pkg(pkg).root("test").build();
        match rut_driver::Session::builder()
            .bundle(program)
            .build()
            .compile()
        {
            Ok(out) => out.diags().iter().map(|d| d.message.clone()).collect(),
            Err(e) => vec![e.message],
        }
    };
    let diags = compile_diags("export host function bad(v: [string]) -> string;\n");
    assert!(
        diags.iter().any(|d| d.contains("bad")),
        "the diag names the offender: {diags:?}"
    );
    assert!(compile_diags("export host function takes_ptr(p: ?int32);\n").is_empty());
    let diags = compile_diags("export host function takes_ptr(p: ??int32);\n");
    assert!(
        diags.iter().any(|d| d.contains("takes_ptr")),
        "a nested optional refuses: {diags:?}"
    );
    let diags = compile_diags("export host function probe(self) -> nil;\n");
    assert!(
        diags.iter().any(|d| d.contains("probe")),
        "a self receiver refuses: {diags:?}"
    );
    let diags = compile_diags("export host function broken(;\n");
    assert!(!diags.is_empty(), "parse failures refuse: {diags:?}");
}

#[test]
fn ink_fixture_declares_provider_targets() {
    let bundle = rut_driver::Bundle::parse(&rut_testkit::package_zip("ink"))
        .expect("the ink package zip loads");
    let root = bundle.pkgs().first().expect("ink root");
    assert_eq!(root.name(), "ink");
    assert!(
        !root.manifest().host.providers.is_empty(),
        "ink declares its provider rows"
    );
    assert!(root.src().contains("export host function create_logger"));
}

#[test]
fn ordinary_rows_ride_beside_host_rows() {
    let pkg = rut_driver::Pkg::builder(
        "test",
        "export const PI: float64 = 3.141592653589793;\nexport host function ping() -> boolean;\nexport function ts() -> float64 { return PI; }\n",
    )
    .build();
    let program = rut_driver::Bundle::builder()
        .pkg(pkg)
        .pkg(
            rut_driver::Pkg::builder(
                "app",
                "import { ping } from \"test\";\noffer function main() -> boolean { ping() }\n",
            )
            .manifest(rut_driver::Manifest::lib("app", &["test"]))
            .build(),
        )
        .root("app")
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("composes");
    assert!(compiled.diags().is_empty(), "{:?}", compiled.diags());
    assert!(compiled
        .emitted()
        .expect("emitted")
        .host_demands
        .iter()
        .any(|d| d.leaf == "ping"));
}
