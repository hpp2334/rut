//! The shaped host contract through compiled rut: `?T` over any
//! crossing element, tuples, and `?` over tuples — the rows lower to
//! SHAPES and cross both ways through compiled rut via the `rets`
//! fixture provider.

mod common;
use common as rut_vm;
use rut_abi::shape::{Shape, TY_BOOL, TY_BYTES, TY_I32, TY_I64, TY_NIL, TY_OPAQUE, TY_STR};
use rut_host::rust::RustProvider;
use rut_host::{HostEngine as _, RutArrayHandle, RutMapHandle, RutStrHandle};
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use rut_vm::interp::Vm;

const DECL: &str = "\
export host function qstr_pick() -> ?str;
export host function qbytes_pick() -> ?bytes;
export host function qopaque_pick() -> ?opaque;
export host function bytes_give() -> bytes;
export host function qi32_pick() -> ?i32;
export host function qi32_give(v: ?i32) -> i64;
export host function pair_give() -> (i32, i64);
export host function qpair_pick() -> ?(i32, i64);
export host function pair_take(p: (i32, i64)) -> i64;
";

fn rets_pkg(src: &str) -> rut_driver::Pkg {
    rut_driver::Pkg::builder("rets", src).build()
}

fn compile_diags(pkg: rut_driver::Pkg) -> Vec<String> {
    let name = pkg.name().to_string();
    let program = rut_driver::Bundle::builder().pkg(pkg).root(&name).build();
    match rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
    {
        Ok(out) => out.diags().iter().map(|d| d.msg.clone()).collect(),
        Err(e) => vec![e.msg],
    }
}

/// The emitted host demand rows of a declared host pkg, exercised by an
/// app whose `main` touches the named rows.
fn demands_with(decl: &str, app_calls: &str) -> BTreeMap<String, (Vec<Shape>, Shape)> {
    let program = rut_driver::Bundle::builder()
        .pkg(rets_pkg(decl))
        .pkg(
            rut_driver::Pkg::builder("app", app_calls)
                .manifest(rut_driver::Manifest::lib("app", &["rets"]))
                .build(),
        )
        .root("app")
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("composes");
    assert!(
        compiled.diags().is_empty(),
        "decl demands compile clean: {:?}",
        compiled.diags()
    );
    compiled
        .emitted()
        .expect("emitted")
        .host_demands
        .iter()
        .map(|d| (d.leaf.clone(), (d.params.clone(), d.ret)))
        .collect()
}

#[test]
fn the_answer_lanes_spell_in_the_decl_grammar() {
    let rows = demands_with(
        DECL,
        "import { qstr_pick, qbytes_pick, qopaque_pick, bytes_give, qi32_pick, qi32_give, pair_give, qpair_pick, pair_take } from \"rets\";
offer function main() -> i64 {
    let _ = qstr_pick();
    let _ = qbytes_pick();
    let _ = qopaque_pick();
    let _ = bytes_give();
    let _ = qi32_pick();
    let _ = qi32_give(nil);
    let _ = pair_give();
    let _ = qpair_pick();
    pair_take((1, 2))
}\n",
    );
    let mut want = BTreeMap::new();
    want.insert(
        "qstr_pick".to_string(),
        (vec![], Shape::opt(Shape::elem(TY_STR))),
    );
    want.insert(
        "qbytes_pick".to_string(),
        (vec![], Shape::opt(Shape::elem(TY_BYTES))),
    );
    want.insert(
        "qopaque_pick".to_string(),
        (vec![], Shape::opt(Shape::elem(TY_OPAQUE))),
    );
    want.insert("bytes_give".to_string(), (vec![], Shape::elem(TY_BYTES)));
    want.insert(
        "qi32_pick".to_string(),
        (vec![], Shape::opt(Shape::elem(TY_I32))),
    );
    want.insert(
        "qi32_give".to_string(),
        (vec![Shape::opt(Shape::elem(TY_I32))], Shape::elem(TY_I64)),
    );
    want.insert(
        "pair_give".to_string(),
        (
            vec![],
            Shape::tuple(&[Shape::elem(TY_I32), Shape::elem(TY_I64)]),
        ),
    );
    want.insert(
        "qpair_pick".to_string(),
        (
            vec![],
            Shape::opt(Shape::tuple(&[Shape::elem(TY_I32), Shape::elem(TY_I64)])),
        ),
    );
    want.insert(
        "pair_take".to_string(),
        (
            vec![Shape::tuple(&[Shape::elem(TY_I32), Shape::elem(TY_I64)])],
            Shape::elem(TY_I64),
        ),
    );
    assert_eq!(rows, want, "each lane lowers to its shape: {rows:?}");
}

#[test]
fn a_q_param_crosses() {
    let rows = demands_with(
        "export host function f(x: ?str);\n",
        "import { f } from \"rets\";\noffer function main() { f(nil); }\n",
    );
    assert_eq!(
        rows.get("f"),
        Some(&(vec![Shape::opt(Shape::elem(TY_STR))], Shape::elem(TY_NIL))),
        "the ?str param lowers to the opt shape"
    );
}

#[test]
fn a_q_primitive_return_crosses() {
    let rows = demands_with(
        "export host function f() -> ?i32;\nexport host function g() -> ?bool;\n",
        "import { f, g } from \"rets\";\noffer function main() { let _ = f(); let _ = g(); }\n",
    );
    assert_eq!(
        rows.get("f"),
        Some(&(vec![], Shape::opt(Shape::elem(TY_I32))))
    );
    assert_eq!(
        rows.get("g"),
        Some(&(vec![], Shape::opt(Shape::elem(TY_BOOL))))
    );
}

#[test]
fn nesting_beyond_the_answer_optionals_still_refuses() {
    let diags = compile_diags(rets_pkg("export host function f() -> ??str;"));
    assert!(
        diags.iter().any(|d| d.contains("f")),
        "nested optional refuses: {diags:?}"
    );
    let diags = compile_diags(rets_pkg("export host function f() -> ?Box<?str>;"));
    assert!(
        diags.iter().any(|d| d.contains("f")),
        "qualified answer refuses: {diags:?}"
    );
}

fn env_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Mount the fixture `rets` pkg + its consumer, run `main`, answer the
/// result and the heap balance.
fn run_app(src: &str, some: bool) -> (i64, u64) {
    let _guard = env_lock();
    if some {
        std::env::remove_var("RUT_FIXTURE_NIL");
    } else {
        std::env::set_var("RUT_FIXTURE_NIL", "1");
    }
    let mut bb = rut_driver::BundleBuilder::module("app", src)
        .manifest(rut_driver::Manifest::lib("app", &["rets"]));
    for p in common::fixture_pkgs("rets") {
        bb = bb.pkg(p);
    }
    let program = bb.build();
    let policy = common::fixture_policy("rets");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("compiles");
    assert!(
        compiled.diags().is_empty(),
        "the answer-lane consumer compiles: {:?}",
        compiled.diags()
    );
    let mut vm = Vm::new_from_compiled(compiled)
        .expect("compiled")
        .limits(limits)
        .policy(policy)
        .build()
        .expect("vm");
    let base = vm.heap_usage();
    let answer: i64 = vm.call("main", ()).expect("run");
    let delta = vm.heap_usage() - base;
    std::env::remove_var("RUT_FIXTURE_NIL");
    (answer, delta)
}

#[test]
fn the_some_shapes_cross_back_through_compiled_rut() {
    let (answer, _delta) = run_app(
        "import { qstr_pick, qbytes_pick, qopaque_pick, bytes_give } from \"rets\";\n\
         offer function main() -> i64 {\n\
         \x20   let s = qstr_pick();\n\
         \x20   if (s == nil) { return 1; }\n\
         \x20   let b = qbytes_pick();\n\
         \x20   if (b == nil) { return 2; }\n\
         \x20   let o = qopaque_pick();\n\
         \x20   if (o == nil) { return 3; }\n\
         \x20   let raw = bytes_give();\n\
         \x20   return raw.len() as i64;\n\
         }\n",
        true,
    );
    assert_eq!(
        answer, 3,
        "every Some crossed back; bytes carried its octets"
    );
}

#[test]
fn the_nil_shapes_answer_the_flat_nil_through_compiled_rut() {
    let (answer, _delta) = run_app(
        "import { qstr_pick, qbytes_pick, qopaque_pick, bytes_give } from \"rets\";\n\
         offer function main() -> i64 {\n\
         \x20   let s = qstr_pick();\n\
         \x20   if (s == nil) { return 1; }\n\
         \x20   return 0;\n\
         }\n",
        false,
    );
    assert_eq!(answer, 1, "the miss crossed as the flat nil");
}

#[test]
fn the_qi32_shapes_cross_back_through_compiled_rut() {
    let (answer, _delta) = run_app(
        "import { qi32_pick } from \"rets\";\n\
         offer function main() -> i64 {\n\
         \x20   let v = qi32_pick();\n\
         \x20   if (v == nil) { return -1; }\n\
         \x20   return v! as i64;\n\
         }\n",
        true,
    );
    assert_eq!(answer, 7, "the ?i32 Some crossed back");
    let (answer, _delta) = run_app(
        "import { qi32_pick } from \"rets\";\n\
         offer function main() -> i64 {\n\
         \x20   let v = qi32_pick();\n\
         \x20   if (v == nil) { return -1; }\n\
         \x20   return v! as i64;\n\
         }\n",
        false,
    );
    assert_eq!(answer, -1, "the nil answer is the flat nil");
}

#[test]
fn the_qi32_param_crosses_both_ways_through_compiled_rut() {
    let (answer, _delta) = run_app(
        "import { qi32_give } from \"rets\";\n\
         offer function main() -> i64 {\n\
         \x20   let a = qi32_give(7);\n\
         \x20   let b = qi32_give(nil);\n\
         \x20   return a + b;\n\
         }\n",
        true,
    );
    assert_eq!(answer, 6, "the ?i32 param crossed both ways");
}

#[test]
fn a_pair_answer_reads_both_fields_home() {
    let (answer, _delta) = run_app(
        "import { pair_give } from \"rets\";\n\
         offer function main() -> i64 {\n\
         \x20   let p = pair_give();\n\
         \x20   return p.0 as i64 + p.1;\n\
         }\n",
        true,
    );
    assert_eq!(answer, 12, "3 + 9 — both fields read home");
}

#[test]
fn the_nil_qpair_answers_the_flat_nil() {
    let (answer, _delta) = run_app(
        "import { qpair_pick } from \"rets\";\n\
         offer function main() -> i64 {\n\
         \x20   let p = qpair_pick();\n\
         \x20   if (p == nil) { return 42; }\n\
         \x20   return 0;\n\
         }\n",
        false,
    );
    assert_eq!(answer, 42, "the nil ?pair is the flat nil");
}

#[test]
fn the_some_qpair_answer_boxes_the_pair() {
    let (answer, _delta) = run_app(
        "import { qpair_pick } from \"rets\";\n\
         offer function main() -> i64 {\n\
         \x20   let p = qpair_pick();\n\
         \x20   if (p == nil) { return -1; }\n\
         \x20   return p!.0 as i64 + p!.1;\n\
         }\n",
        true,
    );
    assert_eq!(answer, 11, "7 + 4 — the boxed pair flattened on the deref");
}

#[test]
fn a_pair_param_crosses_into_the_binding() {
    let (answer, _delta) = run_app(
        "import { pair_take } from \"rets\";\n\
         offer function main() -> i64 {\n\
         \x20   return pair_take((3, 4));\n\
         }\n",
        true,
    );
    assert_eq!(answer, 4, "the pair param read home field by field");
}

#[test]
fn the_shape_refusals_name_the_row() {
    let diags = compile_diags(rets_pkg("export host function f() -> (i32, Point);"));
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`f`") && d.contains("not a crossing type")),
        "a struct leaf refuses: {diags:?}"
    );
    let diags = compile_diags(rets_pkg("export host function f() -> [Point];"));
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`f`") && d.contains("not a crossing type")),
        "an array of a struct refuses: {diags:?}"
    );
    let diags = compile_diags(rets_pkg("export host function f(m: map<f64, i32>);"));
    assert!(
        diags.iter().any(|d| d.contains("`f`") && d.contains("f64")),
        "a non-admitted map key refuses: {diags:?}"
    );
    let diags = compile_diags(rets_pkg("export host function f() -> ??(i32, i64);"));
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`f`") && d.contains("one level deep")),
        "a nested ? over a tuple refuses: {diags:?}"
    );
    let diags = compile_diags(rets_pkg(
        "export host function f() -> (i32, i32, i32, i32, i32, i32, i32, i32, i32);",
    ));
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`f`") && d.contains("at most 8 elements")),
        "a 9-tuple refuses: {diags:?}"
    );
}

#[test]
fn the_shape_cap_refuses_without_panicking() {
    let diags = compile_diags(rets_pkg(
        "export host function f() -> (i32, (i32, (i32, (i32, (i32, (i32, (i32, (i32, i32))))))));",
    ));
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`f`") && d.contains("at most 16 nodes")),
        "a 17-node shape refuses naming the row: {diags:?}"
    );
    let diags = compile_diags(rets_pkg(
        "export host function f() -> ?(i32, i32, i32, i32, i32, i32, (i32, i32, i32, i32, i32, i32, i32, i32));",
    ));
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`f`") && d.contains("at most 16 nodes")),
        "a `?` over a 16-node shape refuses: {diags:?}"
    );
    let diags = compile_diags(rets_pkg(
        "export host function f() -> ?(i32, i32, i32, i32, i32, (i32, i32, i32, i32, i32, i32, i32, i32));",
    ));
    assert!(diags.is_empty(), "16 nodes is the legal edge: {diags:?}");
}

fn run_offer_lane(app_src: &str) -> TestVmAlias {
    let program = rut_driver::Bundle::builder()
        .pkg(rut_driver::Pkg::builder("app", app_src).build())
        .root("app")
        .build();
    common::boot_program(program, rut_vm::interp::Limits::default(), None)
}

type TestVmAlias = common::TestVm;

#[test]
fn a_call_tuple_argument_crosses_the_offer_lane() {
    let mut vm = run_offer_lane(
        "offer function add(p: (f64, f64)) -> f64 {\n\
         \x20   return p.0 + p.1;\n\
         }\n",
    );
    let answer: f64 = vm
        .call(
            "add",
            rut_host::HostValue::Tuple(vec![
                rut_host::HostValue::F64(3.0),
                rut_host::HostValue::F64(4.0),
            ]),
        )
        .expect("the crossing");
    assert_eq!(answer, 7.0, "the tuple argument read home field by field");
}

#[test]
fn a_call_option_argument_boxes_under_the_q_row() {
    let mut vm = run_offer_lane(
        "offer function double(v: ?i32) -> i64 {\n\
         \x20   if (v == nil) { return -1; }\n\
         \x20   return (v! * 2) as i64;\n\
         }\n",
    );
    let answer: i64 = vm.call("double", (Some(21i32),)).expect("the crossing");
    assert_eq!(answer, 42, "the Some boxed and read home");
    let answer: i64 = vm.call("double", (None::<i32>,)).expect("the crossing");
    assert_eq!(answer, -1, "the flat nil is None");
}

#[test]
fn a_downcast_alias_read_through_call_decodes_its_payload() {
    let mut vm = run_offer_lane(
        "offer function main() -> ?str {\n\
         \x20   let s: str = \"ada\";\n\
         \x20   let b = opaque(s);\n\
         \x20   return opaque::downcast::<str>(b);\n\
         }\n",
    );
    let answer: Option<RutStrHandle> = vm.call("main", ()).expect("the crossing");
    assert_eq!(
        answer.map(|s| s.to_string()),
        Some("ada".to_string()),
        "the alias's payload decoded through the one reader"
    );
}

#[test]
fn arrays_and_maps_cross_host_rows() {
    let rows = demands_with(
        "export host function sum(xs: [i32]) -> i64;\n\
         export host function labels(m: map<str, i32>) -> [str];\n",
        "import { sum, labels } from \"rets\";\n\
         offer function main() -> i64 {\n\
         \x20   let m = map<str, i32>{ \"a\": 1 };\n\
         \x20   let _ = labels(m);\n\
         \x20   return sum([1, 2, 3]);\n\
         }\n",
    );
    assert_eq!(
        rows.get("sum"),
        Some(&(vec![Shape::array(Shape::elem(TY_I32))], Shape::elem(TY_I64)))
    );
    assert_eq!(
        rows.get("labels"),
        Some(&(
            vec![Shape::map(Shape::elem(TY_STR), Shape::elem(TY_I32))],
            Shape::array(Shape::elem(TY_STR))
        ))
    );
}

#[test]
fn a_rust_provider_row_and_offer_carry_array_and_map_handles() {
    let mut host_manifest = rut_driver::Manifest::lib("hostpkg", &[]);
    host_manifest
        .host
        .providers
        .push(rut_driver::ProviderDecl::rust());
    let host = rut_driver::Pkg::builder(
        "hostpkg",
        "export host function labels(names: map<str, i32>) -> [str];\n",
    )
    .manifest(host_manifest)
    .build();
    let app = rut_driver::Pkg::builder(
        "app",
        "import { labels } from \"hostpkg\";\n\
         offer function run(names: map<str, i32>) -> [str] { return labels(names); }\n",
    )
    .manifest(rut_driver::Manifest::lib("app", &["hostpkg"]))
    .build();
    let bundle = rut_driver::Bundle::builder()
        .root("app")
        .pkg(app)
        .pkg(host)
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(bundle)
        .build()
        .compile()
        .expect("the program compiles");
    assert!(compiled.diags().is_empty(), "{:?}", compiled.diags());
    let input = compiled.into_engine_input().expect("engine input");
    let provider = RustProvider::new("hostpkg")
        .sync_row::<(RutMapHandle<RutStrHandle, i32>,), RutArrayHandle<RutStrHandle>, _>(
            "index.rut",
            "labels",
            |(names,)| {
                let mut entries = names.to_vec();
                entries.sort_by_key(|entry| entry.1);
                Ok(RutArrayHandle::from_vec(
                    entries
                        .into_iter()
                        .map(|(name, _)| name)
                        .collect::<Vec<_>>(),
                ))
            },
        )
        .build()
        .expect("valid rust provider");
    let mut engine = rut_wasmtime::Engine::builder(input)
        .rust_provider(provider)
        .build()
        .expect("engine boots");
    let names = RutMapHandle::from_entries(vec![
        (RutStrHandle::from("second"), 2i32),
        (RutStrHandle::from("first"), 1i32),
    ]);
    let out: RutArrayHandle<RutStrHandle> = engine.call_offer("run", (names,)).expect("the offer");
    assert_eq!(out.len(), 2);
    let owned: Vec<String> = out.iter().map(|s| s.to_string()).collect();
    assert_eq!(owned, vec!["first".to_string(), "second".to_string()]);
    assert_eq!(out.get(0).expect("first element").as_str(), "first");
}

#[test]
fn the_boot_rows_keep_their_positions() {
    assert_eq!(TY_I64.as_bits(), 8);
    assert_eq!(TY_BYTES.as_bits(), 14);
    let opt_str = rut_abi::shape::TY_OPT_STR;
    assert_eq!(opt_str.as_bits(), 15);
    let opt_i32 = rut_abi::shape::TY_OPT_I32;
    assert_eq!(opt_i32.as_bits(), 25);
    let opt_bool = rut_abi::shape::TY_OPT_BOOL;
    assert_eq!(opt_bool.as_bits(), 29);
}
