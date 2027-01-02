//! Run-level pins for the canonical named-function value: a named function
//! (or member) value is one closure object per function and type
//! instantiation, a closure expression mints a fresh object per evaluation,
//! and `?function(..)` follows `?T`.

mod common;
use common as rut_vm;
use std::rc::Rc;

fn vm_of(src: &str) -> common::TestVm {
    let compiled = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", src).build())
        .build()
        .compile()
        .expect("the module composes");
    let out = common::GraphOutput::from_compiled(compiled);
    assert!(
        out.diags.is_empty(),
        "{}",
        out.diags
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let program = out.program.expect("linked program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(4_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    rut_vm::interp::Vm::builder()
        .program(Rc::new(program))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm")
}

fn run_main(src: &str) -> i32 {
    let mut vm = vm_of(src);
    vm.call::<_, i32>("main", ()).expect("run main")
}

const EXPECTED: &str = "\
function add(x: int32) -> int32 { return x + 1; }
function inc(x: int32) -> int32 { return x + 1; }
function z() -> function() -> int32 { return function () -> int32 { return 1; }; }
function f() -> function() -> function() -> int32 { return z; }
function g() -> function() -> int32 { return z(); }

offer function main() -> int32 {
    let r: int32 = 0;
    if (add == add) { r += 1; }
    let b = add;
    if (b == add) { r += 2; }
    if (add != inc) { r += 4; }
    if (f() == f()) { r += 8; }
    if (g() != g()) { r += 16; }
    if (add != (function (x: int32) -> int32 { return x + 1; })) { r += 32; }
    let a = g();
    if (a == a) { r += 64; }
    let c = a;
    if (a == c) { r += 128; }
    if (a != g()) { r += 256; }
    let x = 5;
    let h = function () -> int32 { return x; };
    let k = h;
    if (h == k) { r += 512; }
    if (h != (function () -> int32 { return x; })) { r += 1024; }
    return r;
}
";

#[test]
fn expected_program_returns_all_identity_bits() {
    assert_eq!(run_main(EXPECTED), 2047);
}

#[test]
fn member_function_value_is_canonical() {
    let src = "\
struct Tally {
    n: int32;
    public function new(n: int32) -> Self { return Self { n: n }; }
    public function plus(self, x: int32) -> int32 { return self.n + x; }
}

offer function main() -> int32 {
    let r: int32 = 0;
    if (Tally::plus == Tally::plus) { r += 1; }
    let h = Tally::plus;
    if (h == h) { r += 2; }
    if (h == Tally::plus) { r += 4; }
    let t = Tally::new(10);
    if (h(t, 5) == 15) { r += 8; }
    if (t != Tally::new(10)) { r += 16; }
    return r;
}
";
    assert_eq!(run_main(src), 31);
}

#[test]
fn generic_function_identity_is_canonical_per_instantiation() {
    let src = "\
function tag<T>() -> int32 { return 0; }
function id<T>(x: T) -> T { return x; }
function apply<U>(x: U) -> U {
    let f = id::<U>;
    return f(x);
}

offer function main() -> int32 {
    let r: int32 = 0;
    if (tag::<int32> == tag::<int32>) { r += 1; }
    if (tag::<int32> != tag::<string>) { r += 2; }
    let a = id::<int32>;
    let b = id::<int32>;
    if (a == b) { r += 4; }
    if (a(5) == 5) { r += 8; }
    if (apply::<int32>(6) == 6) { r += 16; }
    return r;
}
";
    assert_eq!(run_main(src), 31);
}

#[test]
fn generic_member_value_identity_is_per_instantiation() {
    let src = "\
struct Tally {
    n: int32;
    public function of(n: int32) -> Self { return Self { n: n }; }
    public function tag<T>() -> int32 { return 1; }
    public function put<T>(self, v: T) -> int32 { self.n = self.n + 1; return self.n; }
}

offer function main() -> int32 {
    let r: int32 = 0;
    if (Tally::tag::<int32> == Tally::tag::<int32>) { r += 1; }
    if (Tally::tag::<int32> != Tally::tag::<string>) { r += 2; }
    let t = Tally::of(0);
    let f = Tally::put::<int32>;
    if (f(t, 7) == 1) { r += 4; }
    if (t.n == 1) { r += 8; }
    return r;
}
";
    assert_eq!(run_main(src), 15);
}

#[test]
fn optional_function_follows_optional_equality() {
    let src = "\
function add(x: int32) -> int32 { return x + 1; }

offer function main() -> int32 {
    let r: int32 = 0;
    let p: ?function(int32) -> int32 = add;
    let q: ?function(int32) -> int32 = add;
    let n: ?function(int32) -> int32 = nil;
    if (p == p) { r += 1; }
    if (p == q) { r += 2; }
    if (n == nil) { r += 4; }
    if (nil == n) { r += 8; }
    if (p != nil) { r += 16; }
    if (n != p) { r += 32; }
    return r;
}
";
    assert_eq!(run_main(src), 63);
}

#[test]
fn canonical_object_is_per_guest_instance_across_reset() {
    let mut vm = vm_of(EXPECTED);
    assert_eq!(vm.call::<_, i32>("main", ()).expect("first run"), 2047);
    vm.reset().expect("reset rebuilds the guest instance");
    assert_eq!(vm.call::<_, i32>("main", ()).expect("second run"), 2047);
}
