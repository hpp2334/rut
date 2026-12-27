//! Phase 5 Part B: templates, specializations, owner-labelled diagnostics
//! and the field-initializer closure, driven through the public driver.

use std::rc::Rc;

use rut_driver::{Bundle, Manifest, Pkg};

fn compile(pkgs: &[(&str, &str, &[&str])], root: &str) -> rut_compiler::GraphOutput {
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
        .expect("compile")
        .graph
}

fn diags(g: &rut_compiler::GraphOutput) -> Vec<String> {
    g.diags.iter().map(|d| d.msg.clone()).collect()
}

fn vm(p: rut_ir::program::Program, fuel: u64) -> rut_vm::interp::Vm {
    rut_vm::interp::Vm::builder()
        .program(Rc::new(p))
        .limits(rut_vm::interp::Limits {
            fuel: Some(fuel),
            heap_limit_bytes: Some(8 * 1024 * 1024),
        })
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm")
}

const HOLDER: &str = r#"
import { is_same_type } from "builtin";
function tag_for<U>() -> i32 { if (is_same_type<U, i32>()) { return 1; } return 2; }
export struct Holder<T> {
    public v: T;
    public tag: i32 = tag_for<T>();
}
export function make<T>(v: T) -> Holder<T> { return Holder { v: v }; }
"#;

#[test]
fn a_field_initializer_lambda_specializes_per_struct_args() {
    let app = r#"import { make } from "lib";
offer function main() -> i32 {
    let a = make<i32>(3);
    let b = make<str>("x");
    return a.tag * 10 + b.tag;
}
"#;
    let g = compile(&[("lib", HOLDER, &[]), ("app", app, &["lib"])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    let names: Vec<&str> = p.funcs.iter().map(|f| f.name.as_ref()).collect();
    assert!(names.contains(&"Holder$init.tag<i32>"), "{names:?}");
    assert!(names.contains(&"Holder$init.tag<str>"), "{names:?}");
    assert_eq!(vm(p, 1_000_000).call::<_, i32>("main", ()).unwrap(), 12);
}

#[test]
fn a_field_initializer_calls_an_owner_private_generic_helper() {
    let lib = r#"
function helper<U>(u: U) -> U { return u; }
export struct Style {
    public n: i32 = 7;
    public make: function() -> i32 = function() -> i32 { return helper<i32>(3); };
}
"#;
    let app = r#"import { Style } from "lib";
offer function main() -> i32 {
    let s = Style { };
    let f = s.make;
    return s.n + f();
}
"#;
    let g = compile(&[("lib", lib, &[]), ("app", app, &["lib"])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    assert_eq!(vm(p, 1_000_000).call::<_, i32>("main", ()).unwrap(), 10);
}

#[test]
fn a_field_initializer_pulls_nested_private_struct_initializers() {
    let lib = r#"
struct Inner { public n: i32 = 5; }
function inner_n() -> i32 { let i = Inner { }; return i.n; }
export struct Outer { public n: i32 = inner_n(); }
"#;
    let app = r#"import { Outer } from "lib";
offer function main() -> i32 { let o = Outer { }; return o.n; }
"#;
    let g = compile(&[("lib", lib, &[]), ("app", app, &["lib"])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    assert_eq!(vm(p, 1_000_000).call::<_, i32>("main", ()).unwrap(), 5);
}

#[test]
fn a_broken_exported_generic_is_refused_by_its_owner_with_no_consumer() {
    let lib = "struct Wob { n: i32; }\nexport function bad<T>(x: T) -> i32 { let w = Wob { n: 0 }; return w.add2(1); }\n";
    let app = "import { bad } from \"lib\";\noffer function main() -> i32 { return 0; }\n";
    let g = compile(&[("lib", lib, &[]), ("app", app, &["lib"])], "app");
    assert!(g.program.is_none(), "the broken template refuses the world");
    assert!(
        g.diags.iter().any(|d| d.msg.contains("add2")),
        "{:?}",
        diags(&g)
    );
    assert_eq!(g.diags[0].file.as_deref(), Some("lib"));
}

#[test]
fn a_lambda_inside_a_generic_specializes_per_enclosing_substitution() {
    let src = r#"
export function apply<T>(x: T) -> T {
    let f = function(y: T) -> T { return y; };
    return f(x);
}
offer function main() -> i32 { return apply<i32>(7) + apply<str>("a").len() as i32; }
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    assert_eq!(
        p.funcs
            .iter()
            .filter(|f| f.name.as_ref().starts_with("lambda@"))
            .count(),
        2,
        "one lambda body per enclosing substitution"
    );
    assert_eq!(vm(p, 1_000_000).call::<_, i32>("main", ()).unwrap(), 8);
}

#[test]
fn an_async_block_inside_a_generic_body_specializes_with_the_enclosing_substitution() {
    let src = r#"
import { Future } from "builtin";
export function make<T>(x: T) -> Future<T> {
    return async { return x; };
}
offer function main() -> i32 {
    let a = make<i32>(1);
    let b = make<str>("x");
    return 0;
}
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    assert!(
        p.funcs
            .iter()
            .filter(|f| f.name.as_ref().starts_with("async@"))
            .count()
            >= 1
    );
}

#[test]
fn a_private_generic_helper_is_in_the_exported_template_closure() {
    let src = "struct Wob { public x: i64; }\nfunction helper<T>(t: T) -> T { let w = Wob { x: 1 }; w.add2(2); return t; }\nexport function outer<T>(t: T) -> T { return helper<T>(t); }\noffer function main() -> i32 { return 0; }\n";
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.program.is_none());
    assert!(
        g.diags.iter().any(|d| d.msg.contains("add2")),
        "{:?}",
        diags(&g)
    );
}

#[test]
fn a_shadowed_struct_and_method_generic_do_not_collapse() {
    let src = r#"
struct S<T> {
    public v: T;
    public function same<T>(self, x: T) -> T { let old = self.v; return x; }
    public function get(self) -> T { return self.v; }
}
offer function main() -> i32 {
    let s: S<i32> = S { v: 3 };
    let x: i32 = s.get();
    let y: i32 = s.same<str>("a").len() as i32;
    return x + y;
}
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    assert_eq!(vm(p, 1_000_000).call::<_, i32>("main", ()).unwrap(), 4);
}

#[test]
fn a_package_local_generic_conformance_is_in_the_declared_fill_closure() {
    // `Box<i32>` appears only in a non-template body and helper
    // signature; its `public(pkg)` generic conformance method must
    // still join the template closure so `build_vtables` can fill the
    // local `Show` pair.
    let src = r#"
interface Show { function show(self) -> i32; }
struct Box<T> implement Show {
    public v: T;
    public(pkg) function show(self) -> i32 { return 7; }
}
function touch(b: Box<i32>) -> i32 { return b.v; }
offer function main() -> i32 {
    let b = Box<i32> { v: 3 };
    return touch(b);
}
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    let names: Vec<&str> = p.funcs.iter().map(|f| f.name.as_ref()).collect();
    assert!(names.contains(&"show<i32>"), "{names:?}");
    assert_eq!(vm(p, 1_000_000).call::<_, i32>("main", ()).unwrap(), 3);
}

#[test]
fn a_package_local_generic_conformance_is_in_the_exported_decl_closure() {
    // `Box<i32>` is mentioned only in an exported declaration row
    // (`Uses.b`'s type), never in a template body; the declared-fill
    // edge still brings `Box<T>::show` into the closure.
    let src = r#"
interface Show { function show(self) -> i32; }
export struct Box<T> implement Show {
    public v: T;
    public(pkg) function show(self) -> i32 { return 7; }
}
export struct Uses { public b: Box<i32>; }
offer function main() -> i32 { return 0; }
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    let names: Vec<&str> = p.funcs.iter().map(|f| f.name.as_ref()).collect();
    assert!(names.contains(&"show<i32>"), "{names:?}");
}

#[test]
fn a_cross_package_generic_async_method_specializes() {
    let lib = r#"
export struct Holder<T> {
    public v: T;
    public async function get(self) -> T { return self.v; }
}
"#;
    let app = r#"import { Holder } from "lib";
async function run() -> i64 {
    let h = Holder<i64> { v: 7 };
    return await h.get();
}
offer function main() -> i32 { return 0; }
"#;
    let g = compile(&[("lib", lib, &[]), ("app", app, &["lib"])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    let names: Vec<&str> = p.funcs.iter().map(|f| f.name.as_ref()).collect();
    assert!(names.contains(&"get<i64>"), "{names:?}");
}

#[test]
fn a_field_initializer_body_and_its_lambda_are_two_bodies() {
    let src = r#"
struct S { public f: function() -> i32 = function() -> i32 { return 4; }; }
offer function main() -> i32 { let s = S { }; let g = s.f; return g(); }
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    let names: Vec<&str> = p.funcs.iter().map(|f| f.name.as_ref()).collect();
    assert!(names.iter().any(|n| n.starts_with("S$init.f")), "{names:?}");
    assert!(names.iter().any(|n| n.starts_with("lambda@")), "{names:?}");
    assert_eq!(vm(p, 1_000_000).call::<_, i32>("main", ()).unwrap(), 4);
}

#[test]
fn a_recursive_field_initializer_is_ordinary_recursion() {
    let src = r#"
struct Loop { public n: i32 = mk(); }
function mk() -> i32 { let l = Loop { }; return l.n; }
offer function main() -> i32 { let l = Loop { }; return l.n; }
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    let err = vm(p, 5_000).call::<_, i32>("main", ()).unwrap_err();
    assert_eq!(err.name(), "OutOfFuel", "{err:?}");
}

#[test]
fn an_instantiation_cycle_is_one_diagnostic_with_the_owner_label() {
    let lib = "export function cyc<T>() -> i32 { return cyc<[T]>(); }\n";
    let app = "import { cyc } from \"lib\";\noffer function main() -> i32 { return cyc<i32>(); }\n";
    let g = compile(&[("lib", lib, &[]), ("app", app, &["lib"])], "app");
    let ds = diags(&g);
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert!(ds[0].contains("cycle"), "{ds:?}");
    assert_eq!(g.diags[0].file.as_deref(), Some("lib"));
}

#[test]
fn a_template_diagnostic_renders_with_the_owner_label() {
    let lib = "struct Wob { n: i32; public function get(self) -> i32 { return self.n; } }\nexport function bad<T>(x: T) -> i32 { let w = Wob { n: 0 }; return w.add2(1); }\n";
    let app = "import { bad } from \"lib\";\noffer function main() -> i32 { let x = bad<i32>(1); return x; }\n";
    let g = compile(&[("lib", lib, &[]), ("app", app, &["lib"])], "app");
    assert!(
        g.diags
            .iter()
            .any(|d| d.msg.contains("add2") && d.file.as_deref() == Some("lib")),
        "{:?}",
        diags(&g)
    );
}

#[test]
fn a_consumer_specialization_compiles_select2() {
    let src = r#"
import { Future, select2, Either2 } from "builtin";
async function one() -> i32 { return 1; }
async function two() -> i32 { return 2; }
async function run() -> i32 {
    let a: Future<i32> = one();
    let b: Future<i32> = two();
    let r: Either2<i32, i32> = await select2<i32, i32>(a, b);
    return r.a_value();
}
offer function main() -> i32 { return 0; }
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    let names: Vec<&str> = p.funcs.iter().map(|f| f.name.as_ref()).collect();
    assert!(names.contains(&"select2<i32, i32>"), "{names:?}");
    assert!(
        p.funcs.iter().any(|f| f.code.iter().any(|op| matches!(
            op,
            rut_ir::ops::Op::CallNat {
                nat: rut_ir::ops::Nat::Race2,
                ..
            }
        ))),
        "the specialization lowers through the launcher CallNat"
    );
}

#[test]
fn a_consumer_specialization_compiles_select_all() {
    let src = r#"
import { Future, select_all, completer, Completer } from "builtin";
async function run() -> i32 {
    let (f, done) = completer<i32>();
    let fs: [Future<i32>] = [f];
    let p: Future<(u32, i32)> = select_all<i32>(fs);
    let _ = done.resolve(4);
    let (i, v) = await p;
    return v + i as i32;
}
offer function main() -> i32 { return 0; }
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    let names: Vec<&str> = p.funcs.iter().map(|f| f.name.as_ref()).collect();
    assert!(names.contains(&"select_all<i32>"), "{names:?}");
    assert!(
        p.funcs.iter().any(|f| f.code.iter().any(|op| matches!(
            op,
            rut_ir::ops::Op::CallNat {
                nat: rut_ir::ops::Nat::RaceAll,
                ..
            }
        ))),
        "select_all lowers through the launcher CallNat"
    );
}

#[test]
fn a_consumer_specialization_compiles_completer() {
    let src = r#"
import { Future, completer, Completer } from "builtin";
offer function main() -> i32 {
    let (f, done): (Future<i32>, Completer<i32>) = completer<i32>();
    let _ = f;
    let _ = done.resolve(3);
    return 0;
}
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    let names: Vec<&str> = p.funcs.iter().map(|f| f.name.as_ref()).collect();
    assert!(names.contains(&"completer<i32>"), "{names:?}");
    assert!(
        p.funcs.iter().any(|f| f.code.iter().any(|op| matches!(
            op,
            rut_ir::ops::Op::CallNat {
                nat: rut_ir::ops::Nat::CompleterNew,
                ..
            }
        ))),
        "completer lowers through the launcher CallNat"
    );
}

#[test]
fn a_cross_package_generic_template_calls_a_private_async_helper() {
    let lib = r#"
async function pass<T>(x: T) -> T { return x; }
export async function outer<T>(x: T) -> T { return await pass<T>(x); }
"#;
    let app = r#"
import { outer } from "lib";
offer function main() -> i32 {
    let _f = outer<i32>(7);
    return 0;
}
"#;
    let g = compile(&[("lib", lib, &[]), ("app", app, &["lib"])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    let names: Vec<&str> = p.funcs.iter().map(|f| f.name.as_ref()).collect();
    assert_eq!(
        names.iter().filter(|n| **n == "pass<i32>").count(),
        1,
        "the private async helper specialization lands beside its owner once: {names:?}"
    );
    assert!(
        names.iter().filter(|n| **n == "outer<i32>").count() == 1,
        "{names:?}"
    );
}

#[test]
fn an_exported_body_awaiting_a_private_async_helper_compiles_once() {
    let src = r#"
export async function run() -> i64 {
    return await helper();
}
async function helper() -> i64 { return 41; }
offer function main() -> i32 { return 0; }
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    let names: Vec<&str> = p.funcs.iter().map(|f| f.name.as_ref()).collect();
    assert_eq!(
        names.iter().filter(|n| **n == "helper").count(),
        1,
        "the awaited private helper compiles once: {names:?}"
    );
    assert_eq!(
        names.iter().filter(|n| **n == "run").count(),
        1,
        "{names:?}"
    );
}

#[test]
fn a_recursive_private_async_helper_lowers_once() {
    let src = r#"
async function rec(n: i32) -> i32 {
    if (n <= 0) { return 0; }
    return await rec(n - 1);
}
export async function start() -> i32 { return await rec(3); }
offer function main() -> i32 { return 0; }
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    let names: Vec<&str> = p.funcs.iter().map(|f| f.name.as_ref()).collect();
    assert_eq!(
        names.iter().filter(|n| **n == "rec").count(),
        1,
        "{names:?}"
    );
}

#[test]
fn a_mutually_recursive_private_async_helper_lowers_once() {
    let src = r#"
async function a(n: i32) -> i32 {
    if (n <= 0) { return 0; }
    return await b(n - 1);
}
async function b(n: i32) -> i32 {
    if (n <= 0) { return 1; }
    return await a(n - 1);
}
export async function start() -> i32 { return await a(4); }
offer function main() -> i32 { return 0; }
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    let names: Vec<&str> = p.funcs.iter().map(|f| f.name.as_ref()).collect();
    assert_eq!(names.iter().filter(|n| **n == "a").count(), 1, "{names:?}");
    assert_eq!(names.iter().filter(|n| **n == "b").count(), 1, "{names:?}");
}
