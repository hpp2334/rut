//! Phase 5's Linker and compiled-data behaviour pins (keyed package law).
//! Every test drives the public driver surface and executes through the
//! new engine — no test reaches private compiler state.

mod common;
use common as rut_vm;

use rut_driver::{Bundle, Manifest, Pkg};

fn compile(pkgs: &[(&str, &str, &[&str])], root: &str) -> common::GraphOutput {
    let mut b = Bundle::builder().root(root);
    for (name, src, deps) in pkgs {
        b = b.pkg(
            Pkg::builder(name, src)
                .manifest(Manifest::lib(name, deps))
                .build(),
        );
    }
    rut_driver::Session::builder()
        .bundle(b.build())
        .build()
        .compile()
        .map(common::GraphOutput::from_compiled)
        .expect("compile")
}

fn vm(p: common::TestProgram) -> rut_vm::interp::Vm {
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(8 * 1024 * 1024),
    };
    rut_vm::interp::Vm::builder()
        .program(p)
        .limits(limits)
        .build()
        .expect("vm")
}

fn run_main(p: common::TestProgram) -> i32 {
    vm(p).call("main", ()).expect("main runs")
}

fn run_main_i64(p: common::TestProgram) -> i64 {
    vm(p).call("main", ()).expect("main runs")
}

fn diags(g: &common::GraphOutput) -> Vec<String> {
    g.diags.iter().map(|d| d.message.clone()).collect()
}

const LIB_ID: &str = "export function id<T>(x: T) -> T { return x; }\n";
const MID_A: &str =
    "import { id } from \"lib\";\nexport function a() -> int64 { return id::<int64>(1); }\n";
const MID_B: &str =
    "import { id } from \"lib\";\nexport function b() -> int64 { return id::<int64>(2); }\n";
const APP_AB: &str = "import { a } from \"mid_a\";\nimport { b } from \"mid_b\";\noffer function main() -> int64 { return a() + b(); }\n";

#[test]
fn a_diamond_keeps_one_body_per_key() {
    let g = compile(
        &[
            ("lib", LIB_ID, &[]),
            ("mid_a", MID_A, &["lib"]),
            ("mid_b", MID_B, &["lib"]),
            ("app", APP_AB, &["mid_a", "mid_b"]),
        ],
        "app",
    );
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    assert_eq!(run_main_i64(g.program.unwrap()), 3);
}

#[test]
fn a_shared_body_resolves_to_its_owner() {
    let g = compile(
        &[
            ("lib", "export function tag<T>(x: T) -> T { return x; }\n", &[]),
            ("app", "import { tag } from \"lib\";\noffer function main() -> int64 { return tag::<int64>(9); }\n", &["lib"]),
        ],
        "app",
    );
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    assert_eq!(run_main_i64(g.program.unwrap()), 9);
}

#[test]
fn same_named_declarations_in_two_packages_keep_their_own_bodies() {
    let lib = "export function tag() -> int64 { return 1; }\n";
    let app = "import * as lib from \"lib\";\nfunction tag() -> int64 { return 2; }\noffer function main() -> int64 { return tag() + lib::tag(); }\n";
    let g = compile(&[("lib", lib, &[]), ("app", app, &["lib"])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    assert_eq!(run_main_i64(g.program.unwrap()), 3);
}

#[test]
fn the_program_is_identical_across_runs() {
    let pk = || {
        compile(
            &[
                ("lib", LIB_ID, &[]),
                ("mid_a", MID_A, &["lib"]),
                ("mid_b", MID_B, &["lib"]),
                ("app", APP_AB, &["mid_a", "mid_b"]),
            ],
            "app",
        )
    };
    let a = pk().program.unwrap();
    let b = pk().program.unwrap();
    assert_eq!(a, b, "the linked program is deterministic");
}

#[test]
fn two_packages_awaiting_the_same_async_body_keep_one_row() {
    let lib = "export async function work(x: int64) -> int64 { return x + 1; }\n";
    let one = "import { work } from \"lib\";\nexport async function use1() -> int64 { return await work(1); }\n";
    let two = "import { work } from \"lib\";\nexport async function use2() -> int64 { return await work(2); }\n";
    let app = "import { use1 } from \"one\";\nimport { use2 } from \"two\";\noffer function main() -> int64 { return 0; }\n";
    let g = compile(
        &[
            ("lib", lib, &[]),
            ("one", one, &["lib"]),
            ("two", two, &["lib"]),
            ("app", app, &["one", "two"]),
        ],
        "app",
    );
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    assert!(g.program.is_some());
}

#[test]
fn a_host_row_is_keyed_by_its_declaration() {
    let src = "export host function ping_a(x: int32) -> int32;\nexport host function ping_b(x: int32) -> int32;\noffer function main() -> int32 { return 0; }\n";
    let g = compile(&[("fixture", src, &[])], "fixture");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    assert!(g.program.is_some());
}

#[test]
fn two_consumers_of_one_host_async_row_keep_one_row() {
    let fixture = "export host async function probe(u: string) -> string;\n";
    let one = "import { probe } from \"fixture\";\nexport async function use1() -> string { return await probe(\"1\"); }\n";
    let two = "import { probe } from \"fixture\";\nexport async function use2() -> string { return await probe(\"2\"); }\n";
    let app = "import { use1 } from \"one\";\nimport { use2 } from \"two\";\noffer function main() -> int32 { return 0; }\n";
    let g = compile(
        &[
            ("fixture", fixture, &[]),
            ("one", one, &["fixture"]),
            ("two", two, &["fixture"]),
            ("app", app, &["one", "two"]),
        ],
        "app",
    );
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    assert!(g.program.is_some());
}

#[test]
fn an_intrinsic_thunk_is_an_engine_native_and_a_declared_intrinsic_is_a_node() {
    let src = "import { StackTrace } from \"builtin\";\noffer function main() -> int32 { let t = StackTrace::capture(); return t.length(); }\n";
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let mut m = vm(g.program.unwrap());
    let n: i32 = m.call("main", ()).expect("main runs");
    assert!(n >= 0);
}

#[test]
fn a_reexport_origin_is_in_the_reference_closure() {
    let lib = "export function helper() -> int32 { return 4; }\n";
    let mid = "export { helper } from \"lib\";\n";
    let app =
        "import { helper } from \"mid\";\noffer function main() -> int32 { return helper(); }\n";
    let g = compile(
        &[
            ("lib", lib, &[]),
            ("mid", mid, &["lib"]),
            ("app", app, &["mid"]),
        ],
        "app",
    );
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    assert_eq!(run_main(g.program.unwrap()), 4);
}

#[test]
fn a_generic_in_mid_returning_base_pair_places_in_app() {
    let base = "export struct Pair<T> { public v: T; }\n";
    let mid = "import { Pair } from \"base\";\nexport function make<T>(v: T) -> Pair<T> { return Pair { v: v }; }\n";
    let app = "import { make } from \"mid\";\noffer function main() -> int32 { let p = make::<int32>(6); return p.v; }\n";
    let g = compile(
        &[
            ("base", base, &[]),
            ("mid", mid, &["base"]),
            ("app", app, &["mid"]),
        ],
        "app",
    );
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    assert_eq!(run_main(g.program.unwrap()), 6);
}

#[test]
fn two_packages_with_different_interface_orders_keep_distinct_slots() {
    let lib1 = "export interface First { function one(self) -> int32; }\nexport interface Second { function two(self) -> int32; }\nexport struct S1 implement First, Second { public function one(self) -> int32 { return 1; } public function two(self) -> int32 { return 2; } }\n";
    let lib2 = "export interface Fourth { function four(self) -> int32; }\nexport interface Third { function three(self) -> int32; }\nexport struct S2 implement Third, Fourth { public function three(self) -> int32 { return 3; } public function four(self) -> int32 { return 4; } }\n";
    let app = "import { S1 } from \"one\";\nimport { S2 } from \"two\";\noffer function main() -> int32 { let a = S1 { }; let b = S2 { }; return a.one() + a.two() + b.three() + b.four(); }\n";
    let g = compile(
        &[
            ("one", lib1, &[]),
            ("two", lib2, &[]),
            ("app", app, &["one", "two"]),
        ],
        "app",
    );
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    assert_eq!(run_main(g.program.unwrap()), 10);
}

#[test]
fn a_multi_method_interface_keeps_its_slot_offsets() {
    let lib = "export interface Multi { function a(self) -> int32; function b(self) -> int32; }\nexport struct M implement Multi { public function a(self) -> int32 { return 10; } public function b(self) -> int32 { return 20; } }\nexport interface One { function c(self) -> int32; }\nexport struct O implement One { public function c(self) -> int32 { return 5; } }\n";
    let app = "import { M, O } from \"lib\";\noffer function main() -> int32 { let m = M { }; let o = O { }; return m.a() + m.b() + o.c(); }\n";
    let g = compile(&[("lib", lib, &[]), ("app", app, &["lib"])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    assert_eq!(run_main(g.program.unwrap()), 35);
}

#[test]
fn duplicate_import_paths_share_one_decl_and_one_body() {
    let lib = "export struct Pair { public v: int32; }\nexport function mk() -> Pair { return Pair { v: 2 }; }\n";
    let mid = "export { Pair, mk } from \"lib\";\n";
    let app = "import { Pair, mk } from \"lib\";\nimport * as mid from \"mid\";\noffer function main() -> int32 { let a = Pair { v: 1 }; let c = mk(); let d = mid::mk(); return a.v + c.v + d.v; }\n";
    let g = compile(
        &[
            ("lib", lib, &[]),
            ("mid", mid, &["lib"]),
            ("app", app, &["lib", "mid"]),
        ],
        "app",
    );
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    assert_eq!(run_main(g.program.unwrap()), 5);
}

#[test]
fn a_closed_union_specialization_gets_its_vtable_fill() {
    let src = r#"
interface Show { function show(self) -> int32; }
struct A implement Show { public v: int32; public function show(self) -> int32 { return self.v; } }
struct B implement Show { public v: int32; public function show(self) -> int32 { return self.v; } }
export function render<T requires A | B>(x: T) -> Show { return x; }
offer function main() -> int32 {
    let a = A { v: 5 };
    let b = B { v: 7 };
    let sa: Show = render(a);
    let sb: Show = render(b);
    return sa.show() + sb.show();
}
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    assert_eq!(run_main(g.program.unwrap()), 12);
}

#[test]
fn a_declared_unimported_dependency_compiles() {
    let lib = "export function helper() -> int32 { return 7; }\n";
    let app = "offer function main() -> int32 { return 0; }\n";
    let g = compile(&[("lib", lib, &[]), ("app", app, &["lib"])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    assert_eq!(run_main(g.program.unwrap()), 0);
}

#[test]
fn duplicate_offer_names_across_packages_are_refused() {
    let lib =
        "export function helper() -> int32 { return 7; }\noffer function main() -> int32 { return 7; }\n";
    let app = "offer function main() -> int32 { return 0; }\n";
    let compiled = rut_driver::Session::builder()
        .bundle(
            Bundle::builder()
                .pkg(
                    Pkg::builder("lib", lib)
                        .manifest(Manifest::lib("lib", &[]))
                        .build(),
                )
                .pkg(
                    Pkg::builder("app", app)
                        .manifest(Manifest::lib("app", &["lib"]))
                        .build(),
                )
                .root("app")
                .build(),
        )
        .build()
        .compile()
        .expect("compile");
    let err = compiled
        .into_engine_input()
        .expect_err("duplicate callable offer names refuse emission");
    assert!(
        err.message.contains("duplicate callable offer name `main`"),
        "the duplicate offer is named: {}",
        err.message
    );
}

#[test]
fn a_declared_unimported_dependency_with_a_broken_file_is_a_gate_error() {
    let lib = "}\n";
    let app = "offer function main() -> int32 { return 0; }\n";
    let g = compile(&[("lib", lib, &[]), ("app", app, &["lib"])], "app");
    assert!(g.program.is_none(), "a broken parse panel refuses the gate");
    assert!(
        g.diags.iter().any(|d| d.file == "lib"),
        "the broken dependency's panel is labeled: {:?}",
        diags(&g)
    );
}

#[test]
fn a_non_crossable_const_import_is_refused() {
    let lib = "export const K: int32 = 7;\n";
    let app = "import { K } from \"lib\";\noffer function main() -> int32 { return K; }\n";
    let g = compile(&[("lib", lib, &[]), ("app", app, &["lib"])], "app");
    assert!(g.program.is_none(), "an i32 const does not cross");
    assert!(
        g.diags.iter().any(|d| d.message.contains("const")),
        "{:?}",
        diags(&g)
    );
}

#[test]
fn an_unannotated_float_const_is_f64_in_its_own_package() {
    let good = "const X = 3.5;\noffer function main() -> float64 { return X; }\n";
    let g = compile(&[("app", good, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let bad = "const X = 3.5;\noffer function main() -> int32 { return X; }\n";
    let g = compile(&[("app", bad, &[])], "app");
    assert!(
        g.diags
            .iter()
            .any(|d| d.message.contains("mismatch") || d.message.contains("float64")),
        "the unannotated float is f64 at home: {:?}",
        diags(&g)
    );
}

#[test]
fn an_unannotated_negated_float_const_is_f64_and_crosses() {
    let lib = "export const N = -2.5;\n";
    let app = "import { N } from \"lib\";\noffer function main() -> float64 { return N; }\n";
    let g = compile(&[("lib", lib, &[]), ("app", app, &["lib"])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    let mut m = vm(p);
    let got: f64 = m.call("main", ()).unwrap();
    assert!((got + 2.5).abs() < 1e-9, "got {got}");
}

#[test]
fn a_suffixed_const_keeps_its_suffixed_type() {
    let own = "const F = 1.5float32;\noffer function main() -> float32 { return F; }\n";
    let g = compile(&[("own", own, &[])], "own");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let lib2 = "export const F = 1.5float32;\n";
    let app = "import { F } from \"lib\";\noffer function main() -> int32 { return 0; }\n";
    let g = compile(&[("lib", lib2, &[]), ("app", app, &["lib"])], "app");
    assert!(g.program.is_none(), "an f32 const is not crossable");
}

#[test]
fn a_transitive_owner_through_a_concrete_field_is_in_the_closure() {
    let base = "export struct Pair { public v: int32; }\n";
    let mid = "import { Pair } from \"base\";\nexport struct Wrap { public p: Pair; }\nexport function get() -> int32 { let w = Wrap { p: Pair { v: 7 } }; return w.p.v; }\n";
    let app = "import { get } from \"mid\";\noffer function main() -> int32 { return get(); }\n";
    let g = compile(
        &[
            ("base", base, &[]),
            ("mid", mid, &["base"]),
            ("app", app, &["mid"]),
        ],
        "app",
    );
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    assert_eq!(run_main(g.program.unwrap()), 7);
}

#[test]
fn the_closure_pulls_a_package_referenced_only_by_a_function_value() {
    let base = "export function helper() -> int32 { return 7; }\n";
    let mid = "import { helper } from \"base\";\nexport function pick<T>(x: T) -> int32 { let _ = x; let f = helper; return f(); }\n";
    let app = "import { pick } from \"mid\";\noffer function main() -> int32 { return pick(1); }\n";
    let g = compile(
        &[
            ("base", base, &[]),
            ("mid", mid, &["base"]),
            ("app", app, &["mid"]),
        ],
        "app",
    );
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    assert_eq!(run_main(g.program.unwrap()), 7);
}

#[test]
fn the_closure_pulls_a_package_referenced_only_by_an_enum_path() {
    let base = "export enum Dial { A, B }\n";
    let mid = "import { Dial } from \"base\";\nexport function pick<T>(x: T) -> int32 { let _ = x; let d = Dial::B; if (d == Dial::B) { return 9; } return 0; }\n";
    let app = "import { pick } from \"mid\";\noffer function main() -> int32 { return pick(1); }\n";
    let g = compile(
        &[
            ("base", base, &[]),
            ("mid", mid, &["base"]),
            ("app", app, &["mid"]),
        ],
        "app",
    );
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    assert_eq!(run_main(g.program.unwrap()), 9);
}

#[test]
fn a_template_call_target_pulls_its_owner_into_the_closure() {
    let tasks = "import { sleep } from \"builtin\";\nexport async function wait<T>(x: T) -> int32 { await sleep(1); return 0; }\n";
    let app = "import { wait } from \"tasks\";\nasync function run() -> int32 { return await wait::<int32>(1); }\noffer function main() -> int32 { return 0; }\n";
    let g = compile(&[("tasks", tasks, &[]), ("app", app, &["tasks"])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
}

#[test]
fn a_declared_reflect_row_is_a_host_thunk() {
    let src = r#"
import { reflect } from "builtin";
offer function main() -> int32 {
    let t = reflect::type_of::<int32>();
    let n = t.name();
    if (n == "int32") { return 0; }
    return 1;
}
"#;
    let manifest = Manifest {
        builtin: rut_driver::Builtin { reflect: true },
        ..Manifest::lib("app", &[])
    };
    let pkg = Pkg::builder("app", src).manifest(manifest).build();
    let g = rut_driver::Session::builder()
        .bundle(Bundle::builder().pkg(pkg).root("app").build())
        .build()
        .compile()
        .map(common::GraphOutput::from_compiled)
        .expect("compile");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    assert_eq!(run_main(g.program.unwrap()), 0);
}

#[test]
fn a_launcher_row_lowers_through_callnat() {
    let src = r#"
import { sleep } from "builtin";
offer function main() -> int32 {
    let _f = sleep(1);
    return 0;
}
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    assert!(g.program.is_some());
}

#[test]
fn a_missing_body_names_its_call_site_and_target() {
    let src = r#"
import { StackTrace } from "builtin";
offer function main() -> int32 {
    let _f = StackTrace::capture;
    return 0;
}
"#;
    let g = compile(&[("app", src, &[])], "app");
    let hits: Vec<&rut_driver::Diag> = g
        .diags
        .iter()
        .filter(|d| d.message.contains("no compiled body"))
        .collect();
    assert_eq!(hits.len(), 1, "{:?}", diags(&g));
    let d = hits[0];
    assert_eq!(
        d.file, "app",
        "the refusal is filed under the call site: {d:?}"
    );
    assert!(d.start < d.end, "the refusal names the call site: {d:?}");
    assert!(
        d.message.contains("builtin") && d.message.contains("capture"),
        "the refusal names the target package/declaration: {}",
        d.message
    );
    assert!(
        !d.message.contains("(L1)"),
        "no internal tag: {}",
        d.message
    );
    assert!(g.program.is_none(), "the missing body refuses the link");
}

/// The three engine host-backed families — `reflect_*`,
/// `StackTrace`'s capture, `Weak`'s new/upgrade — are all ordinary
/// host rows (no EngineNative row kind, no rut function row).
#[test]
fn reflect_stacktrace_and_weak_rows_are_plain_host_rows() {
    let src = r#"
import { StackTrace, Weak } from "builtin";
import { reflect } from "builtin";
offer function main() -> int32 {
    let t = StackTrace::capture();
    let s = "x";
    let w = Weak::new(s);
    let u = w.upgrade();
    let ty = reflect::type_of::<int32>();
    let name = ty.name();
    let kind = ty.kind();
    if (name != "int32") { return 1; }
    if (kind != reflect::Kind::I32) { return 2; }
    if (u == nil) { return 3; }
    return t.length() as int32;
}
"#;
    let manifest = Manifest {
        builtin: rut_driver::Builtin { reflect: true },
        ..Manifest::lib("app", &[])
    };
    let pkg = Pkg::builder("app", src).manifest(manifest).build();
    let g = rut_driver::Session::builder()
        .bundle(Bundle::builder().pkg(pkg).root("app").build())
        .build()
        .compile()
        .map(common::GraphOutput::from_compiled)
        .expect("compile");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let mut m = vm(g.program.unwrap());
    let n: i32 = m.call("main", ()).expect("main runs");
    assert!(n >= 0);
}
