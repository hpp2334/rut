//! The shaped host contract through compiled rut: `?T` over any
//! crossing element, tuples, and `?` over tuples — the rows lower to
//! SHAPES, verify against their Rust bindings structurally, and cross
//! both ways through compiled rut (the Some/nil shapes, the minted
//! boxes, the exact heap balance, and the refusal set).

mod common;

use rut_ir::types::{Shape, TY_BOOL, TY_BYTES, TY_I32, TY_I64, TY_NIL, TY_OPAQUE, TY_STR};
use std::collections::BTreeMap;

/// The host rows under test: the three `?T` answer lanes, plain
/// `bytes`, the `?i32` lanes (param + return), and the tuple lanes
/// (param + return, plain and optioned).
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

/// The `rets` pkg — the compose door over [`DECL`].
fn rets_pkg(src: &str) -> rut_driver::Pkg {
    rut_driver::Pkg::builder("rets", src).build()
}

fn rets_plan() -> rut_driver::HostPlan {
    rut_driver::Bundle::builder()
        .pkg(rets_pkg(DECL))
        .build()
        .host_plan()
}

fn id(plan: &rut_driver::HostPlan, leaf: &str) -> rut_ir::program::HostBindingId {
    plan.binding_id("rets", "index.rut", leaf)
        .unwrap_or_else(|| panic!("rets row `{leaf}`"))
}

/// The compile's diag texts over one composed pkg — the row checks'
/// answer (a non-crossing signature is a compile diag now).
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
fn the_answer_lanes_spell_in_the_decl_grammar() {
    // every row lowers to its SHAPE: `?T` the opt of the elem's boot
    // id, a tuple the tuple of its elements' shapes
    let program = rut_driver::Bundle::builder().pkg(rets_pkg(DECL)).build();
    let plan = program.host_plan();
    let rows = plan.expected();
    let id = |leaf: &str| id(&plan, leaf);
    let mut want = BTreeMap::new();
    want.insert(id("qstr_pick"), (vec![], Shape::opt(Shape::elem(TY_STR))));
    want.insert(
        id("qbytes_pick"),
        (vec![], Shape::opt(Shape::elem(TY_BYTES))),
    );
    want.insert(
        id("qopaque_pick"),
        (vec![], Shape::opt(Shape::elem(TY_OPAQUE))),
    );
    want.insert(id("bytes_give"), (vec![], Shape::elem(TY_BYTES)));
    want.insert(id("qi32_pick"), (vec![], Shape::opt(Shape::elem(TY_I32))));
    want.insert(
        id("qi32_give"),
        (vec![Shape::opt(Shape::elem(TY_I32))], Shape::elem(TY_I64)),
    );
    want.insert(
        id("pair_give"),
        (
            vec![],
            Shape::tuple(&[Shape::elem(TY_I32), Shape::elem(TY_I64)]),
        ),
    );
    want.insert(
        id("qpair_pick"),
        (
            vec![],
            Shape::opt(Shape::tuple(&[Shape::elem(TY_I32), Shape::elem(TY_I64)])),
        ),
    );
    want.insert(
        id("pair_take"),
        (
            vec![Shape::tuple(&[Shape::elem(TY_I32), Shape::elem(TY_I64)])],
            Shape::elem(TY_I64),
        ),
    );
    assert_eq!(rows, want, "each lane lowers to its shape: {rows:?}");
}

#[test]
fn a_q_param_crosses() {
    // `?T` crosses wherever `T` crosses — a `?str` param lowers to the
    // opt shape, the row's answer is nil
    let program = rut_driver::Bundle::builder()
        .pkg(rets_pkg("export host function f(x: ?str);"))
        .build();
    let plan = program.host_plan();
    let rows = plan.expected();
    let id = |leaf: &str| id(&plan, leaf);
    let mut want = BTreeMap::new();
    want.insert(
        id("f"),
        (vec![Shape::opt(Shape::elem(TY_STR))], Shape::elem(TY_NIL)),
    );
    assert_eq!(rows, want, "the ?str param lowers to the opt shape");
}

#[test]
fn nesting_beyond_the_answer_optionals_still_refuses() {
    // the `?` shape is the ONE legal nesting, one level deep — a nested
    // optional refuses naming its text
    let diags = compile_diags(rets_pkg("export host function f() -> ??str;"));
    assert!(
        diags.iter().any(|d| d.contains("f")),
        "a nested optional refuses: {diags:?}"
    );
    // ty_text never renders generic args (the pre-existing house shape) —
    // the refusal names the `?` head it saw
    let diags = compile_diags(rets_pkg("export host function f() -> ?Box<?str>;"));
    assert!(
        diags.iter().any(|d| d.contains("f")),
        "a qualified answer refuses: {diags:?}"
    );
}

#[test]
fn a_q_primitive_return_crosses() {
    // `?T` crosses wherever `T` crosses — a `?` over a primitive
    // answers its shape, in the answer position like everywhere
    let program = rut_driver::Bundle::builder()
        .pkg(rets_pkg(
            "export host function f() -> ?i32;\nexport host function g() -> ?bool;\n",
        ))
        .build();
    let plan = program.host_plan();
    let rows = plan.expected();
    let id = |leaf: &str| id(&plan, leaf);
    let mut want = BTreeMap::new();
    want.insert(id("f"), (vec![], Shape::opt(Shape::elem(TY_I32))));
    want.insert(id("g"), (vec![], Shape::opt(Shape::elem(TY_BOOL))));
    assert_eq!(rows, want, "the primitive lanes lower to their shapes");
}

#[test]
fn verify_against_names_the_q_rows_on_drift() {
    // the boot join compares SHAPES: a `-> ?str` row against
    // a `-> f64` binding panics naming BOTH shapes, the `?` spelled
    let program = rut_driver::Bundle::builder()
        .pkg(rets_pkg("export host function pick() -> ?str;"))
        .build();
    let plan = program.host_plan();
    let expected = plan.expected();
    let id = |leaf: &str| id(&plan, leaf);
    assert_eq!(
        expected.get(&id("pick")),
        Some(&(vec![], Shape::opt(Shape::elem(TY_STR)))),
        "the derived rows carry the ?str shape"
    );
    let mut hosts = rut_vm::interp::HostRegistry::new();
    rut_vm::register!(
        hosts,
        id("pick"),
        () -> f64,
        |_vm: &mut rut_vm::interp::Vm| 0.0,
    );
    let err = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        hosts.verify_against(&expected);
    }))
    .expect_err("a drifted answer lane panics");
    let msg = err
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| err.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default();
    assert!(msg.contains("signature drift"), "{msg}");
    assert!(
        msg.contains("-> ?str"),
        "the pkg side names the lane: {msg}"
    );
    assert!(
        msg.contains("-> f64"),
        "the binding side names the drift: {msg}"
    );
}

/// The registered bodies behind [`DECL`], switchable between the Some
/// and the all-nil flavor (the shared Rc<Cell<bool>>). The User
/// journey's bindings — the Rust shape IS the contract.
fn registry(some: std::rc::Rc<std::cell::Cell<bool>>) -> rut_vm::interp::HostRegistry {
    let plan = rets_plan();
    let id = |leaf: &str| id(&plan, leaf);
    let mut hosts = rut_vm::interp::HostRegistry::new();
    plan.install_engine(&mut hosts);
    let s = some.clone();
    rut_vm::register!(hosts, id("qstr_pick"), () -> Option<String>,
        move |_vm: &mut rut_vm::interp::Vm| {
            Ok(if s.get() { Some("ada".to_string()) } else { None })
        },
    );
    let s = some.clone();
    rut_vm::register!(hosts, id("qbytes_pick"), () -> Option<Vec<u8>>,
        move |_vm: &mut rut_vm::interp::Vm| {
            Ok(if s.get() { Some(vec![9u8, 8]) } else { None })
        },
    );
    let s = some.clone();
    rut_vm::register!(hosts, id("qopaque_pick"), () -> Option<rut_vm::Opaque<i64>>,
        move |vm: &mut rut_vm::interp::Vm| {
            Ok(if s.get() { Some(rut_vm::Opaque::alloc(vm, 7i64)?) } else { None })
        },
    );
    rut_vm::register!(hosts, id("bytes_give"), () -> Vec<u8>,
        move |_vm: &mut rut_vm::interp::Vm| Ok(vec![1u8, 2, 3]),
    );
    let s = some.clone();
    rut_vm::register!(hosts, id("qi32_pick"), () -> Option<i32>,
        move |_vm: &mut rut_vm::interp::Vm| Ok(if s.get() { Some(7) } else { None }),
    );
    rut_vm::register!(hosts, id("qi32_give"), (Option<i32>,) -> i64,
        move |_vm: &mut rut_vm::interp::Vm, v: Option<i32>| Ok(i64::from(v.unwrap_or(-1))),
    );
    rut_vm::register!(hosts, id("pair_give"), () -> (i32, i64),
        move |_vm: &mut rut_vm::interp::Vm| Ok((3i32, 9i64)),
    );
    let s = some.clone();
    rut_vm::register!(hosts, id("qpair_pick"), () -> Option<(i32, i64)>,
        move |_vm: &mut rut_vm::interp::Vm| {
            Ok(if s.get() { Some((7i32, 4i64)) } else { None })
        },
    );
    rut_vm::register!(hosts, id("pair_take"), ((i32, i64),) -> i64,
        move |_vm: &mut rut_vm::interp::Vm, p: (i32, i64)| Ok(p.1),
    );
    hosts
}

/// Mount the host pkg + its consumer, run `main`, answer the result and
/// the heap balance (the answers must release exactly with the frame).
fn run_app(src: &str, some: bool) -> (i64, u64) {
    let program = rut_driver::Bundle::builder()
        .pkg(rets_pkg(DECL))
        // the consumer declares the host rows it names (the
        // nameability law — mounted-but-undeclared is D5)
        .pkg(
            rut_driver::Pkg::builder("app", src)
                .manifest(rut_driver::Manifest::lib("app", &["rets"]))
                .build(),
        )
        .root("app")
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .unwrap();
    assert!(
        compiled.graph.diags.is_empty(),
        "the answer-lane consumer compiles: {:?}",
        compiled.graph.diags
    );
    let prog = compiled.graph.program.expect("linked program");
    let flat = prog;
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let hosts = registry(std::rc::Rc::new(std::cell::Cell::new(some)));
    // the load-time contract: the lanes verify by SHAPE (the rets rows
    // are declared by the offered pkg)
    let expected = rut_driver::Bundle::builder()
        .pkg(rets_pkg(DECL))
        .build()
        .expected_host_fns();
    hosts.verify_against(&expected);
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm");
    let base = vm.heap_usage();
    let answer: i64 = vm.call("main", ()).expect("run");
    (answer, vm.heap_usage() - base)
}

#[test]
fn the_some_shapes_cross_back_through_compiled_rut() {
    // every lane answers Some: the nil tests fall through and the plain
    // bytes answer's length rides home (3 octets)
    let (answer, delta) = run_app(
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
    assert_eq!(delta, 0, "the answers release exactly with the frame");
}

#[test]
fn the_nil_shapes_answer_the_flat_nil_through_compiled_rut() {
    // every lane answers None: the first `== nil` test takes the early
    // return — the flat nil is what the caller's test reads
    let (answer, delta) = run_app(
        "import { qstr_pick, qbytes_pick, qopaque_pick, bytes_give } from \"rets\";\n\
         offer function main() -> i64 {\n\
         \x20   let s = qstr_pick();\n\
         \x20   if (s == nil) { return 1; }\n\
         \x20   return 0;\n\
         }\n",
        false,
    );
    assert_eq!(answer, 1, "the miss crossed as the flat nil");
    assert_eq!(delta, 0);
}

#[test]
fn the_qi32_shapes_cross_back_through_compiled_rut() {
    // the `?i32` lane: the Some answer rides home (7), the nil answer
    // takes the early return
    let (answer, delta) = run_app(
        "import { qi32_pick } from \"rets\";\n\
         offer function main() -> i64 {\n\
         \x20   let v = qi32_pick();\n\
         \x20   if (v == nil) { return -1; }\n\
         \x20   return v! as i64;\n\
         }\n",
        true,
    );
    assert_eq!(answer, 7, "the ?i32 Some crossed back");
    assert_eq!(delta, 0, "the opt box released exactly with the frame");

    let (answer, delta) = run_app(
        "import { qi32_pick } from \"rets\";\n\
         offer function main() -> i64 {\n\
         \x20   let v = qi32_pick();\n\
         \x20   if (v == nil) { return -1; }\n\
         \x20   return v! as i64;\n\
         }\n",
        false,
    );
    assert_eq!(answer, -1, "the nil answer is the flat nil");
    assert_eq!(delta, 0);
}

#[test]
fn the_qi32_param_crosses_both_ways_through_compiled_rut() {
    // `v: ?i32` — the rut caller hands the present box (7) and the
    // flat nil; the binding's `v.unwrap_or(-1)` reads them
    // nil-flattened: 7 + (-1) = 6
    let (answer, delta) = run_app(
        "import { qi32_give } from \"rets\";\n\
         offer function main() -> i64 {\n\
         \x20   let a = qi32_give(7);\n\
         \x20   let b = qi32_give(nil);\n\
         \x20   return a + b;\n\
         }\n",
        true,
    );
    assert_eq!(answer, 6, "the ?i32 param crossed both ways");
    assert_eq!(delta, 0, "the opt boxes released exactly with the frame");
}

#[test]
fn a_pair_answer_reads_both_fields_home() {
    // `-> (i32, i64)` — the pair answered field by field, `.0` + `.1`
    let (answer, delta) = run_app(
        "import { pair_give } from \"rets\";\n\
         offer function main() -> i64 {\n\
         \x20   let p = pair_give();\n\
         \x20   return p.0 as i64 + p.1;\n\
         }\n",
        true,
    );
    assert_eq!(answer, 12, "3 + 9 — both fields read home");
    assert_eq!(delta, 0, "the record released exactly with the frame");
}

#[test]
fn the_nil_qpair_answers_the_flat_nil() {
    // `-> ?(i32, i64)` — a None answer is the flat nil; the caller's
    // `== nil` test reads it without a box ever existing
    let (answer, delta) = run_app(
        "import { qpair_pick } from \"rets\";\n\
         offer function main() -> i64 {\n\
         \x20   let p = qpair_pick();\n\
         \x20   if (p == nil) { return 42; }\n\
         \x20   return 0;\n\
         }\n",
        false,
    );
    assert_eq!(answer, 42, "the nil ?pair is the flat nil");
    assert_eq!(delta, 0);
}

#[test]
fn the_some_qpair_answer_boxes_the_pair() {
    // `-> ?(i32, i64)` — the Some answer mints the opt box over the
    // pair; the deref reads both fields home
    let (answer, delta) = run_app(
        "import { qpair_pick } from \"rets\";\n\
         offer function main() -> i64 {\n\
         \x20   let p = qpair_pick();\n\
         \x20   if (p == nil) { return -1; }\n\
         \x20   return p!.0 as i64 + p!.1;\n\
         }\n",
        true,
    );
    assert_eq!(answer, 11, "7 + 4 — the boxed pair flattened on the deref");
    assert_eq!(delta, 0, "box + record released exactly with the frame");
}

#[test]
fn a_pair_param_crosses_into_the_binding() {
    // `p: (i32, i64)` — the rut caller's tuple literal crosses field
    // by field; the binding answers field 1 (4)
    let (answer, delta) = run_app(
        "import { pair_take } from \"rets\";\n\
         offer function main() -> i64 {\n\
         \x20   return pair_take((3, 4));\n\
         }\n",
        true,
    );
    assert_eq!(answer, 4, "the pair param read home field by field");
    assert_eq!(delta, 0);
}

#[test]
fn verify_against_names_the_shape_on_drift() {
    // a `-> (i32, i64)` row against a `() -> f64` binding panics
    // naming BOTH shapes — the structural spelling is the drift text
    let program = rut_driver::Bundle::builder()
        .pkg(rets_pkg("export host function f() -> (i32, i64);"))
        .build();
    let plan = program.host_plan();
    let expected = plan.expected();
    let mut hosts = rut_vm::interp::HostRegistry::new();
    rut_vm::register!(hosts, id(&plan, "f"), () -> f64, |_vm: &mut rut_vm::interp::Vm| 0.0);
    let err = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        hosts.verify_against(&expected);
    }))
    .expect_err("a drifted tuple row panics");
    let msg = err
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| err.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default();
    assert!(
        msg.contains("the pkg declares () -> (i32, i64), the binding is () -> f64"),
        "the drift names both shapes: {msg}"
    );
}

#[test]
fn the_shape_refusals_name_the_row() {
    // a struct leaf, an array, a nested `?`, and a 9-tuple refuse —
    // each naming the row's fn
    let diags = compile_diags(rets_pkg("export host function f() -> (i32, Point);"));
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`f`") && d.contains("not a crossing type")),
        "a struct leaf refuses: {diags:?}"
    );
    let diags = compile_diags(rets_pkg("export host function f() -> [i32];"));
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`f`") && d.contains("not a crossing type")),
        "an array refuses: {diags:?}"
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
    // the 16-node budget is a REFUSAL, never a const-eval abort: the
    // spelled type is counted before any `Shape` constructor runs (L5b).
    // Eight nesting levels — 8 tuple nodes over 9 leaves + the `?`-free
    // innermost pair — spell 17 nodes, reachable from source.
    let diags = compile_diags(rets_pkg(
        "export host function f() -> (i32, (i32, (i32, (i32, (i32, (i32, (i32, (i32, i32))))))));",
    ));
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`f`") && d.contains("at most 16 nodes")),
        "a 17-node shape refuses naming the row: {diags:?}"
    );
    // the cap through the `?` arm: `?` over a 16-node shape is 17
    let diags = compile_diags(rets_pkg(
        "export host function f() -> ?(i32, i32, i32, i32, i32, i32, (i32, i32, i32, i32, i32, i32, i32, \
         i32));",
    ));
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`f`") && d.contains("at most 16 nodes")),
        "a `?` over a 16-node shape refuses: {diags:?}"
    );
    // the cap edge is LEGAL at exactly 16: `?` over a 15-node shape is
    // 16 nodes — `?` is one node too (L5b: at most 16) — so the
    // compile carries no refusal
    let diags = compile_diags(rets_pkg(
        "export host function f() -> ?(i32, i32, i32, i32, i32, (i32, i32, i32, i32, i32, i32, i32, i32));",
    ));
    assert!(diags.is_empty(), "16 nodes is the legal edge: {diags:?}");
}

#[test]
fn a_call_tuple_argument_crosses_the_offer_lane() {
    // `vm.call` with `((3.0, 4.0),)` into an offer function taking
    // `(f64, f64)` — the tuple argument encodes field by field under
    // the offer's own record row
    let program = rut_driver::Bundle::builder()
        .pkg(
            rut_driver::Pkg::builder(
                "app",
                "offer function add(p: (f64, f64)) -> f64 {\n\
                 \x20   return p.0 + p.1;\n\
                 }\n",
            )
            .build(),
        )
        .root("app")
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .unwrap();
    assert!(
        compiled.graph.diags.is_empty(),
        "{:?}",
        compiled.graph.diags
    );
    let prog = compiled.graph.program.expect("linked");
    let hosts = common::engine_hosts(&prog);
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .hosts(hosts)
        .build()
        .expect("vm");
    let answer: f64 = vm.call("add", ((3.0, 4.0),)).expect("the crossing");
    assert_eq!(answer, 7.0, "the tuple argument read home field by field");
}

#[test]
fn a_call_option_argument_boxes_under_the_q_row() {
    // `vm.call` with `(Some(21i32),)` into an offer function taking `?i32` —
    // the argument boxes under the declared `?i32` row; `None` reads
    // the flat nil
    let program = rut_driver::Bundle::builder()
        .pkg(
            rut_driver::Pkg::builder(
                "app",
                "offer function double(v: ?i32) -> i64 {\n\
                 \x20   if (v == nil) { return -1; }\n\
                 \x20   return (v! * 2) as i64;\n\
                 }\n",
            )
            .build(),
        )
        .root("app")
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .unwrap();
    assert!(
        compiled.graph.diags.is_empty(),
        "{:?}",
        compiled.graph.diags
    );
    let prog = compiled.graph.program.expect("linked");
    let hosts = common::engine_hosts(&prog);
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .hosts(hosts)
        .build()
        .expect("vm");
    let answer: i64 = vm.call("double", (Some(21i32),)).expect("the crossing");
    assert_eq!(answer, 42, "the Some boxed and read home");
    let answer: i64 = vm.call("double", (None::<i32>,)).expect("the crossing");
    assert_eq!(answer, -1, "the flat nil is None");
}

#[test]
fn a_downcast_alias_read_through_call_decodes_its_payload() {
    // the phase-0 probe's program: an offer fn RETURNS a downcast
    // alias (`?str` whose slot IS the opaque box) and the typed call
    // reads it — the ONE payload reader decodes the alias, no
    // misaligned deref
    let program = rut_driver::Bundle::builder()
        .pkg(
            rut_driver::Pkg::builder(
                "app",
                "offer function main() -> ?str {\n\
                 \x20   let s: str = \"ada\";\n\
                 \x20   let b = opaque(s);\n\
                 \x20   return opaque::downcast<str>(b);\n\
                 }\n",
            )
            .build(),
        )
        .root("app")
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .unwrap();
    assert!(
        compiled.graph.diags.is_empty(),
        "{:?}",
        compiled.graph.diags
    );
    let prog = compiled.graph.program.expect("linked");
    let hosts = common::engine_hosts(&prog);
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .hosts(hosts)
        .build()
        .expect("vm");
    let answer: Option<String> = vm.call("main", ()).expect("the crossing");
    assert_eq!(
        answer,
        Some("ada".to_string()),
        "the alias's payload decoded through the one reader"
    );
}

#[test]
fn the_boot_rows_keep_their_positions() {
    // guard of the boot table's shape: the named rows land at their
    // documented ids (the table is dense; the VERSION gate carries
    // cross-artifact stability)
    assert_eq!(TY_I64.as_bits(), 8);
    assert_eq!(TY_BYTES.as_bits(), 14);
    let opt_str = rut_ir::types::TY_OPT_STR;
    assert_eq!(opt_str.as_bits(), 15);
    // the one-lane table's lanes: the crossing `?prim` rows append
    // after the Err row, in the primitive order
    let opt_i32 = rut_ir::types::TY_OPT_I32;
    assert_eq!(opt_i32.as_bits(), 25);
    let opt_bool = rut_ir::types::TY_OPT_BOOL;
    assert_eq!(opt_bool.as_bits(), 29);
}
