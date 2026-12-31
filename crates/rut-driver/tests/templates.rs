//! Phase 5 Part B: templates, specializations, owner-labelled diagnostics
//! and the field-initializer closure, driven through the public driver.

#![allow(unused_variables, dead_code, unused_imports)]
mod common;
use common as rut_vm;
use std::rc::Rc;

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

fn diags(g: &common::GraphOutput) -> Vec<String> {
    g.diags.iter().map(|d| d.message.clone()).collect()
}

fn vm(p: common::TestProgram, fuel: u64) -> rut_vm::interp::Vm {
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
function tag_for<U>() -> int32 { if (is_same_type::<U, int32>()) { return 1; } return 2; }
export struct Holder<T> {
    public v: T;
    public tag: int32 = tag_for::<T>();
}
export function make<T>(v: T) -> Holder<T> { return Holder { v: v }; }
"#;

#[test]
fn a_field_initializer_lambda_specializes_per_struct_args() {
    let app = r#"import { make } from "lib";
offer function main() -> int32 {
    let a = make::<int32>(3);
    let b = make::<string>("x");
    return a.tag * 10 + b.tag;
}
"#;
    let g = compile(&[("lib", HOLDER, &[]), ("app", app, &["lib"])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    assert_eq!(vm(p, 1_000_000).call::<_, i32>("main", ()).unwrap(), 12);
}

#[test]
fn a_field_initializer_calls_an_owner_private_generic_helper() {
    let lib = r#"
function helper<U>(u: U) -> U { return u; }
export struct Style {
    public n: int32 = 7;
    public make: function() -> int32 = function() -> int32 { return helper::<int32>(3); };
}
"#;
    let app = r#"import { Style } from "lib";
offer function main() -> int32 {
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
struct Inner { public n: int32 = 5; }
function inner_n() -> int32 { let i = Inner { }; return i.n; }
export struct Outer { public n: int32 = inner_n(); }
"#;
    let app = r#"import { Outer } from "lib";
offer function main() -> int32 { let o = Outer { }; return o.n; }
"#;
    let g = compile(&[("lib", lib, &[]), ("app", app, &["lib"])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    assert_eq!(vm(p, 1_000_000).call::<_, i32>("main", ()).unwrap(), 5);
}

#[test]
fn a_broken_exported_generic_is_refused_by_its_owner_with_no_consumer() {
    let lib = "struct Wob { n: int32; }\nexport function bad<T>(x: T) -> int32 { let w = Wob { n: 0 }; return w.add2(1); }\n";
    let app = "import { bad } from \"lib\";\noffer function main() -> int32 { return 0; }\n";
    let g = compile(&[("lib", lib, &[]), ("app", app, &["lib"])], "app");
    assert!(g.program.is_none(), "the broken template refuses the world");
    assert!(
        g.diags.iter().any(|d| d.message.contains("add2")),
        "{:?}",
        diags(&g)
    );
    assert_eq!(g.diags[0].file, "lib");
}

#[test]
fn a_lambda_inside_a_generic_specializes_per_enclosing_substitution() {
    let src = r#"
export function apply<T>(x: T) -> T {
    let f = function(y: T) -> T { return y; };
    return f(x);
}
offer function main() -> int32 { return apply::<int32>(7) + apply::<string>("a").length() as int32; }
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    assert_eq!(vm(p, 1_000_000).call::<_, i32>("main", ()).unwrap(), 8);
}

#[test]
fn an_async_block_inside_a_generic_body_specializes_with_the_enclosing_substitution() {
    let src = r#"
import { Future } from "builtin";
export function make<T>(x: T) -> Future<T> {
    return async { return x; };
}
offer function main() -> int32 {
    let a = make::<int32>(1);
    let b = make::<string>("x");
    return 0;
}
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
}

#[test]
fn a_private_generic_helper_is_in_the_exported_template_closure() {
    let src = "struct Wob { public x: int64; }\nfunction helper<T>(t: T) -> T { let w = Wob { x: 1 }; w.add2(2); return t; }\nexport function outer<T>(t: T) -> T { return helper::<T>(t); }\noffer function main() -> int32 { return 0; }\n";
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.program.is_none());
    assert!(
        g.diags.iter().any(|d| d.message.contains("add2")),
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
offer function main() -> int32 {
    let s: S<int32> = S { v: 3 };
    let x: int32 = s.get();
    let y: int32 = s.same::<string>("a").length() as int32;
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
interface Show { function show(self) -> int32; }
struct Box<T> implement Show {
    public v: T;
    public(pkg) function show(self) -> int32 { return 7; }
}
function touch(b: Box<int32>) -> int32 { return b.v; }
offer function main() -> int32 {
    let b = Box::<int32> { v: 3 };
    return touch(b);
}
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    assert_eq!(vm(p, 1_000_000).call::<_, i32>("main", ()).unwrap(), 3);
}

#[test]
fn a_package_local_generic_conformance_is_in_the_exported_decl_closure() {
    // `Box<i32>` is mentioned only in an exported declaration row
    // (`Uses.b`'s type), never in a template body; the declared-fill
    // edge still brings `Box::<T>::show` into the closure.
    let src = r#"
interface Show { function show(self) -> int32; }
export struct Box<T> implement Show {
    public v: T;
    public(pkg) function show(self) -> int32 { return 7; }
}
export struct Uses { public b: Box<int32>; }
offer function main() -> int32 { return 0; }
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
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
async function run() -> int64 {
    let h = Holder::<int64> { v: 7 };
    return await h.get();
}
offer function main() -> int32 { return 0; }
"#;
    let g = compile(&[("lib", lib, &[]), ("app", app, &["lib"])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
}

#[test]
fn a_field_initializer_body_and_its_lambda_are_two_bodies() {
    let src = r#"
struct S { public f: function() -> int32 = function() -> int32 { return 4; }; }
offer function main() -> int32 { let s = S { }; let g = s.f; return g(); }
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    assert_eq!(vm(p, 1_000_000).call::<_, i32>("main", ()).unwrap(), 4);
}

#[test]
fn a_recursive_field_initializer_is_ordinary_recursion() {
    let src = r#"
struct Loop { public n: int32 = mk(); }
function mk() -> int32 { let l = Loop { }; return l.n; }
offer function main() -> int32 { let l = Loop { }; return l.n; }
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    let err = vm(p, 5_000).call::<_, i32>("main", ()).unwrap_err();
    assert!(
        matches!(err.name().as_str(), "OutOfFuel" | "ShadowStackOverflow"),
        "{err:?}"
    );
}

#[test]
fn an_instantiation_cycle_is_one_diagnostic_with_the_owner_label() {
    let lib = "export function cyc<T>() -> int32 { return cyc::<[T]>(); }\n";
    let app =
        "import { cyc } from \"lib\";\noffer function main() -> int32 { return cyc::<int32>(); }\n";
    let g = compile(&[("lib", lib, &[]), ("app", app, &["lib"])], "app");
    let ds = diags(&g);
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert!(ds[0].contains("cycle"), "{ds:?}");
    assert_eq!(g.diags[0].file, "lib");
}

#[test]
fn a_template_diagnostic_renders_with_the_owner_label() {
    let lib = "struct Wob { n: int32; public function get(self) -> int32 { return self.n; } }\nexport function bad<T>(x: T) -> int32 { let w = Wob { n: 0 }; return w.add2(1); }\n";
    let app = "import { bad } from \"lib\";\noffer function main() -> int32 { let x = bad::<int32>(1); return x; }\n";
    let g = compile(&[("lib", lib, &[]), ("app", app, &["lib"])], "app");
    assert!(
        g.diags
            .iter()
            .any(|d| d.message.contains("add2") && d.file == ("lib")),
        "{:?}",
        diags(&g)
    );
}

#[test]
fn a_consumer_specialization_compiles_select2() {
    let src = r#"
import { Future, select2, Either2 } from "builtin";
async function one() -> int32 { return 1; }
async function two() -> int32 { return 2; }
async function run() -> int32 {
    let a: Future<int32> = one();
    let b: Future<int32> = two();
    let r: Either2<int32, int32> = await select2::<int32, int32>(a, b);
    return r.a_value();
}
offer function main() -> int32 { return 0; }
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
}

#[test]
fn a_consumer_specialization_compiles_select_all() {
    let src = r#"
import { Future, select_all, completer, Completer } from "builtin";
async function run() -> int32 {
    let (f, done) = completer::<int32>();
    let fs: [Future<int32>] = [f];
    let p: Future<(uint32, int32)> = select_all::<int32>(fs);
    let _ = done.resolve(4);
    let (i, v) = await p;
    return v + i as int32;
}
offer function main() -> int32 { return 0; }
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
}

#[test]
fn a_consumer_specialization_compiles_completer() {
    let src = r#"
import { Future, completer, Completer } from "builtin";
offer function main() -> int32 {
    let (f, done): (Future<int32>, Completer<int32>) = completer::<int32>();
    let _ = f;
    let _ = done.resolve(3);
    return 0;
}
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
}

#[test]
fn a_cross_package_generic_template_calls_a_private_async_helper() {
    let lib = r#"
async function pass<T>(x: T) -> T { return x; }
export async function outer<T>(x: T) -> T { return await pass::<T>(x); }
"#;
    let app = r#"
import { outer } from "lib";
offer function main() -> int32 {
    let _f = outer::<int32>(7);
    return 0;
}
"#;
    let g = compile(&[("lib", lib, &[]), ("app", app, &["lib"])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
}

#[test]
fn an_exported_body_awaiting_a_private_async_helper_compiles_once() {
    let src = r#"
export async function run() -> int64 {
    return await helper();
}
async function helper() -> int64 { return 41; }
offer function main() -> int32 { return 0; }
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
}

#[test]
fn a_recursive_private_async_helper_lowers_once() {
    let src = r#"
async function rec(n: int32) -> int32 {
    if (n <= 0) { return 0; }
    return await rec(n - 1);
}
export async function start() -> int32 { return await rec(3); }
offer function main() -> int32 { return 0; }
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
}

#[test]
fn a_mutually_recursive_private_async_helper_lowers_once() {
    let src = r#"
async function a(n: int32) -> int32 {
    if (n <= 0) { return 0; }
    return await b(n - 1);
}
async function b(n: int32) -> int32 {
    if (n <= 0) { return 1; }
    return await a(n - 1);
}
export async function start() -> int32 { return await a(4); }
offer function main() -> int32 { return 0; }
"#;
    let g = compile(&[("app", src, &[])], "app");
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
}
