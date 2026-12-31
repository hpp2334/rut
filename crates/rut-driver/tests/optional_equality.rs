//! The optional compare — the lift's run-time pins. `?T` is exactly
//! `T | nil`: `nil` equals only `nil`, and two present values compare
//! by `T`'s law (primitives by value, `str`/`bytes` by content, every
//! other type by cell identity). The guard (`== nil`), the aliased
//! binding, and the nil matrix hold before and after; the lift's rows
//! flip to the law, and the dump spells `optcmp` instead of `refeq`.

mod common;
use common as rut_vm;
use std::rc::Rc;

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compiled(spec: &str, src: &str) -> common::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src).build())
            .build()
            .compile(),
    )
}

fn graph_of(c: Result<rut_driver::CompiledRun, rut_driver::RunError>) -> common::GraphOutput {
    match c {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

/// Compile, verify, and run `main` — the i64 return.
fn run_main(src: &str) -> i64 {
    let out = compiled("app_main", src);
    assert!(
        out.diags.is_empty(),
        "{}",
        out.diags
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let prog = out.program.expect("linked program");
    let flat = prog;
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    rut_vm::interp::Vm::builder()
        .program(Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm")
        .call::<_, i64>("main", ())
        .expect("run")
}

const HEAD: &str = "\
enum Light { Green, Yellow, Red }

struct Foo {
    public x: int64;
}

function bit(x: boolean) -> int64 {
    if (x) {
        return 1;
    }
    return 0;
}
";

#[test]
fn the_guard_holds_for_every_payload_kind() {
    let body = r#"
offer function main() -> int64 {
    let a: ?int64 = 5;
    let s: ?string = "x";
    let by: ?bytes = bytes::from([1, 2]);
    let arr: [int64] = [1];
    let ar: ?[int64] = arr;
    let g: ?Light = Light::Green;
    let inner: ?int64 = 5;
    let n: ??int64 = inner;
    let f: Foo = Foo { x: 1 };
    let p: ?Foo = f;
    let na: ?int64 = nil;
    let ns: ?string = nil;
    let nby: ?bytes = nil;
    let nar: ?[int64] = nil;
    let ng: ?Light = nil;
    let nn: ??int64 = nil;
    let np: ?Foo = nil;
    let r: int64 = 0;
    if (a != nil && s != nil && by != nil && ar != nil && g != nil && n != nil && p != nil) {
        r = r.wrapping_add(1);
    }
    if (na == nil && ns == nil && nby == nil && nar == nil && ng == nil && nn == nil && np == nil) {
        r = r.wrapping_add(2);
    }
    if (!(a == nil) && !(na != nil) && !(np != nil)) {
        r = r.wrapping_add(4);
    }
    return r;
}
"#;
    assert_eq!(run_main(&format!("{HEAD}\n{body}")), 7);
}

#[test]
fn an_aliased_binding_compares_true_for_every_kind() {
    let body = r#"
offer function main() -> int64 {
    let a: ?int64 = 5;
    let a2 = a;
    let s: ?string = "x";
    let s2 = s;
    let by: ?bytes = bytes::from([1, 2]);
    let by2 = by;
    let arr: [int64] = [1];
    let ar: ?[int64] = arr;
    let ar2 = ar;
    let g: ?Light = Light::Green;
    let g2 = g;
    let inner: ?int64 = 5;
    let n: ??int64 = inner;
    let n2 = n;
    let o = opaque(5);
    let op: ?opaque = o;
    let op2 = op;
    let f: Foo = Foo { x: 1 };
    let p: ?Foo = f;
    let p2 = p;
    let r: int64 = 0;
    if (a == a2) { r = r.wrapping_add(1); }
    if (s == s2) { r = r.wrapping_add(10); }
    if (by == by2) { r = r.wrapping_add(100); }
    if (ar == ar2) { r = r.wrapping_add(1000); }
    if (g == g2) { r = r.wrapping_add(10000); }
    if (n == n2) { r = r.wrapping_add(100000); }
    if (op == op2) { r = r.wrapping_add(1000000); }
    if (p == p2) { r = r.wrapping_add(10000000); }
    return r;
}
"#;
    assert_eq!(run_main(&format!("{HEAD}\n{body}")), 11111111);
}

#[test]
fn nil_equals_only_nil() {
    let body = r#"
offer function main() -> int64 {
    let a: ?int64 = 5;
    let n: ?int64 = nil;
    let m: ?int64 = nil;
    let r: int64 = 0;
    r = r.wrapping_add(bit(a == n));
    r = r.wrapping_add(bit(n == a).wrapping_mul(2));
    r = r.wrapping_add(bit(n == m).wrapping_mul(4));
    r = r.wrapping_add(bit(a != n).wrapping_mul(8));
    r = r.wrapping_add(bit(n != m).wrapping_mul(16));
    return r;
}
"#;
    assert_eq!(run_main(&format!("{HEAD}\n{body}")), 12);
}

const BODIES: &str = r#"
function prim_value(x: int64, y: int64) -> int64 {
    let a: ?int64 = x;
    let b: ?int64 = y;
    return bit(a == b);
}

function widths() -> int64 {
    let u: ?uint8 = 200;
    let u2: ?uint8 = 200;
    let u3: ?uint8 = 201;
    let i: ?int8 = -1;
    let i2: ?int8 = -1;
    let f: ?float64 = 0.0;
    let g: ?float64 = -0.0;
    let h: ?float64 = 1.5;
    let h2: ?float64 = 1.5;
    let t: ?boolean = true;
    let t2: ?boolean = true;
    let r: int64 = 0;
    r = r.wrapping_add(bit(u == u2));
    r = r.wrapping_add(bit(u == u3).wrapping_mul(2));
    r = r.wrapping_add(bit(i == i2).wrapping_mul(4));
    r = r.wrapping_add(bit(f == g).wrapping_mul(8));
    r = r.wrapping_add(bit(h == h2).wrapping_mul(16));
    r = r.wrapping_add(bit(t == t2).wrapping_mul(32));
    return r;
}

function content() -> int64 {
    let s: ?string = "x";
    let s2: ?string = "x";
    let t: ?string = "y";
    let b: ?bytes = bytes::from([1, 2]);
    let b2: ?bytes = bytes::from([1, 2]);
    let b3: ?bytes = bytes::from([1, 3]);
    let n: ?string = nil;
    let r: int64 = 0;
    r = r.wrapping_add(bit(s == s2));
    r = r.wrapping_add(bit(s == t).wrapping_mul(2));
    r = r.wrapping_add(bit(b == b2).wrapping_mul(4));
    r = r.wrapping_add(bit(b == b3).wrapping_mul(8));
    r = r.wrapping_add(bit(s == n).wrapping_mul(16));
    return r;
}

function identity_kinds() -> int64 {
    let arr: [int64] = [1];
    let p: ?[int64] = arr;
    let q: ?[int64] = arr;
    let other: [int64] = [1];
    let r2: ?[int64] = other;
    let g: ?Light = Light::Green;
    let h: ?Light = Light::Green;
    let y: ?Light = Light::Yellow;
    let o = opaque(1);
    let op: ?opaque = o;
    let op2: ?opaque = o;
    let o3: ?opaque = opaque(1);
    let r: int64 = 0;
    r = r.wrapping_add(bit(p == q));
    r = r.wrapping_add(bit(p == r2).wrapping_mul(2));
    // each enum literal mints its own cell, so two unit-enum literals are
    // different cells under identity (not deep-equal by variant)
    r = r.wrapping_add(bit(g == h).wrapping_mul(4));
    r = r.wrapping_add(bit(g == y).wrapping_mul(8));
    // opaque is by reference, under an optional too: the same box, never
    // two boxes over equal contents
    r = r.wrapping_add(bit(op == op2).wrapping_mul(16));
    r = r.wrapping_add(bit(op == o3).wrapping_mul(32));
    return r;
}

function chained() -> int64 {
    let i1: ?int64 = 5;
    let i2: ?int64 = 5;
    let a: ??int64 = i1;
    let b: ??int64 = i2;
    let z: ??int64 = nil;
    let z2: ??int64 = nil;
    let n1: ?int64 = nil;
    let n2: ?int64 = nil;
    let c: ??int64 = n1;
    let d: ??int64 = n2;
    let e: ??int64 = i1;
    let r: int64 = 0;
    r = r.wrapping_add(bit(a == b));
    r = r.wrapping_add(bit(a == z).wrapping_mul(2));
    r = r.wrapping_add(bit(z == z2).wrapping_mul(4));
    r = r.wrapping_add(bit(c == d).wrapping_mul(8));
    r = r.wrapping_add(bit(c == e).wrapping_mul(16));
    r = r.wrapping_add(bit(a != b).wrapping_mul(32));
    return r;
}

function array_reads() -> int64 {
    let a: [?int64] = [nil; 4];
    a[0] = 5;
    a[1] = 5;
    a[2] = 6;
    let s: [?string] = ["x", "x", "y"];
    let r: int64 = 0;
    r = r.wrapping_add(bit(a[0] == a[0]));
    r = r.wrapping_add(bit(a[0] == a[1]).wrapping_mul(2));
    r = r.wrapping_add(bit(a[0] == a[2]).wrapping_mul(4));
    r = r.wrapping_add(bit(a[3] == a[3]).wrapping_mul(8));
    r = r.wrapping_add(bit(s[0] == s[1]).wrapping_mul(16));
    r = r.wrapping_add(bit(s[0] == s[2]).wrapping_mul(32));
    return r;
}

function alias() -> int64 {
    let a = opaque::downcast::<int64>(opaque(5int64));
    let b = opaque::downcast::<int64>(opaque(5int64));
    let c = opaque::downcast::<int64>(opaque(6int64));
    let n = opaque::downcast::<int64>(opaque("s"));
    let r: int64 = 0;
    r = r.wrapping_add(bit(a == b));
    r = r.wrapping_add(bit(a == c).wrapping_mul(2));
    r = r.wrapping_add(bit(a == n).wrapping_mul(4));
    r = r.wrapping_add(bit(a != nil).wrapping_mul(8));
    return r;
}

function orec() -> int64 {
    let f: Foo = Foo { x: 1 };
    let p: ?Foo = f;
    let q: ?Foo = f;
    let other: ?Foo = Foo { x: 1 };
    let n: ?Foo = nil;
    let out: int64 = 0;
    out = out.wrapping_add(bit(p == q));
    out = out.wrapping_add(bit(p == other).wrapping_mul(2));
    out = out.wrapping_add(bit(p == n).wrapping_mul(4));
    out = out.wrapping_add(bit(p != nil).wrapping_mul(8));
    return out;
}

function nested_layers() -> int64 {
    let i1: ?int32 = 5;
    let i2: ?int32 = 5;
    let i3: ?int32 = 6;
    let wa: ??int32 = i1;
    let wb: ??int32 = i2;
    let wc: ??int32 = i3;
    let z1: ??int32 = nil;
    let z2: ??int32 = nil;
    let n0: ?int32 = nil;
    let n1: ?int32 = nil;
    let wz1: ??int32 = n0;
    let wz2: ??int32 = n1;
    let t1: ???int32 = wa;
    let t2: ???int32 = wb;
    let t3: ???int32 = wc;
    let tz1: ???int32 = nil;
    let tz2: ???int32 = nil;
    let tn1: ???int32 = wz1;
    let tn2: ???int32 = wz2;
    let s1: ?string = "x";
    let s2: ?string = "x";
    let s3: ?string = "y";
    let ws1: ??string = s1;
    let ws2: ??string = s2;
    let ws3: ??string = s3;
    let wsn1: ??string = nil;
    let wsn2: ??string = nil;
    let arr: [int64] = [1];
    let aar: ?[int64] = arr;
    let bar: ?[int64] = arr;
    let other_arr: [int64] = [1];
    let car: ?[int64] = other_arr;
    let m: map<string, int32> = map::<string, int32>{ "a": 1 };
    let am: ?map<string, int32> = m;
    let bm: ?map<string, int32> = m;
    let other_m: map<string, int32> = map::<string, int32>{ "a": 1 };
    let cm: ?map<string, int32> = other_m;
    let rec: Foo = Foo { x: 1 };
    let ar: ?Foo = rec;
    let br: ?Foo = rec;
    let other_rec: Foo = Foo { x: 1 };
    let cr: ?Foo = other_rec;
    let r: int64 = 0;
    r = r.wrapping_add(bit(wa == wb));
    r = r.wrapping_add(bit(wa == wc).wrapping_mul(2));
    r = r.wrapping_add(bit(t1 == t2).wrapping_mul(4));
    r = r.wrapping_add(bit(t1 == t3).wrapping_mul(8));
    r = r.wrapping_add(bit(wz1 == wz2).wrapping_mul(16));
    r = r.wrapping_add(bit(tn1 == tn2).wrapping_mul(32));
    r = r.wrapping_add(bit(z1 == z2).wrapping_mul(64));
    r = r.wrapping_add(bit(wa == z1).wrapping_mul(128));
    r = r.wrapping_add(bit(t1 == tz1).wrapping_mul(256));
    r = r.wrapping_add(bit(tz1 == tz2).wrapping_mul(512));
    r = r.wrapping_add(bit(tn1 == t3).wrapping_mul(1024));
    r = r.wrapping_add(bit(ws1 == ws2).wrapping_mul(2048));
    r = r.wrapping_add(bit(ws1 == ws3).wrapping_mul(4096));
    r = r.wrapping_add(bit(ws1 == wsn1).wrapping_mul(8192));
    r = r.wrapping_add(bit(wsn1 == wsn2).wrapping_mul(16384));
    r = r.wrapping_add(bit(aar == bar).wrapping_mul(32768));
    r = r.wrapping_add(bit(aar == car).wrapping_mul(65536));
    r = r.wrapping_add(bit(am == bm).wrapping_mul(131072));
    r = r.wrapping_add(bit(am == cm).wrapping_mul(262144));
    r = r.wrapping_add(bit(ar == br).wrapping_mul(524288));
    r = r.wrapping_add(bit(ar == cr).wrapping_mul(1048576));
    return r;
}
"#;

#[test]
fn two_present_primitives_compare_by_value() {
    let body = r#"
offer function main() -> int64 {
    return prim_value(5, 5).wrapping_add(prim_value(5, 6).wrapping_mul(2));
}
"#;
    assert_eq!(run_main(&format!("{HEAD}\n{BODIES}\n{body}")), 1);
}

#[test]
fn narrow_float_and_bool_payloads_keep_their_law() {
    let body = "\noffer function main() -> int64 { return widths(); }\n";
    assert_eq!(run_main(&format!("{HEAD}\n{BODIES}\n{body}")), 61);
}

#[test]
fn optional_str_and_bytes_compare_by_content() {
    let body = "\noffer function main() -> int64 { return content(); }\n";
    assert_eq!(run_main(&format!("{HEAD}\n{BODIES}\n{body}")), 5);
}

#[test]
fn optional_identity_kinds_compare_the_payload_cell() {
    let body = "\noffer function main() -> int64 { return identity_kinds(); }\n";
    // arrays alias the same cell (1), opaques alias the same box (16); the
    // two separately minted enum literals are distinct cells (not 4)
    assert_eq!(run_main(&format!("{HEAD}\n{BODIES}\n{body}")), 17);
}

#[test]
fn a_chained_optional_compares_layer_by_layer() {
    let body = "\noffer function main() -> int64 { return chained(); }\n";
    assert_eq!(run_main(&format!("{HEAD}\n{BODIES}\n{body}")), 13);
}

#[test]
fn nested_optionals_compare_layer_by_layer() {
    let body = "\noffer function main() -> int64 { return nested_layers(); }\n";
    assert_eq!(run_main(&format!("{HEAD}\n{BODIES}\n{body}")), 707189);
}

#[test]
fn array_reads_compare_by_value() {
    let body = "\noffer function main() -> int64 { return array_reads(); }\n";
    assert_eq!(run_main(&format!("{HEAD}\n{BODIES}\n{body}")), 27);
}

#[test]
fn a_downcast_alias_compares_by_its_payload() {
    let body = "\noffer function main() -> int64 { return alias(); }\n";
    assert_eq!(run_main(&format!("{HEAD}\n{BODIES}\n{body}")), 9);
}

#[test]
fn optional_records_compare_by_reference() {
    let body = "\noffer function main() -> int64 { return orec(); }\n";
    assert_eq!(run_main(&format!("{HEAD}\n{BODIES}\n{body}")), 9);
}
