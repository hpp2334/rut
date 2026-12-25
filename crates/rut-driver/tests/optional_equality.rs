//! The optional compare — the lift's run-time pins. `?T` is exactly
//! `T | nil`: `nil` equals only `nil`, and two present values compare
//! by `T`'s law (primitives by value, `str`/`bytes` by content, every
//! other type by cell identity). The guard (`== nil`), the aliased
//! binding, and the nil matrix hold before and after; the lift's rows
//! flip to the law, and the dump spells `optcmp` instead of `refeq`.

use std::rc::Rc;

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compiled(spec: &str, src: &str) -> rut_compiler::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src).build())
            .build()
            .compile(),
    )
}

fn graph_of(c: Result<rut_driver::Compiled, rut_driver::RunError>) -> rut_compiler::GraphOutput {
    match c {
        Ok(c) => c.graph,
        Err(e) => rut_compiler::GraphOutput {
            diags: vec![rut_ast::lexer::diag::Diag::new(
                rut_ast::lexer::span::Span::new(0, 0),
                e.msg,
            )],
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
            .map(|d| d.msg.clone())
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
    public x: i64;
}

function bit(x: bool) -> i64 {
    if (x) {
        return 1;
    }
    return 0;
}
";

#[test]
fn the_guard_holds_for_every_payload_kind() {
    let body = r#"
offer function main() -> i64 {
    let a: ?i64 = 5;
    let s: ?str = "x";
    let by: ?bytes = bytes::from([1, 2]);
    let arr: [i64] = [1];
    let ar: ?[i64] = arr;
    let g: ?Light = Light::Green;
    let inner: ?i64 = 5;
    let n: ??i64 = inner;
    let f: Foo = Foo { x: 1 };
    let p: ?Foo = f;
    let na: ?i64 = nil;
    let ns: ?str = nil;
    let nby: ?bytes = nil;
    let nar: ?[i64] = nil;
    let ng: ?Light = nil;
    let nn: ??i64 = nil;
    let np: ?Foo = nil;
    let r: i64 = 0;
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
offer function main() -> i64 {
    let a: ?i64 = 5;
    let a2 = a;
    let s: ?str = "x";
    let s2 = s;
    let by: ?bytes = bytes::from([1, 2]);
    let by2 = by;
    let arr: [i64] = [1];
    let ar: ?[i64] = arr;
    let ar2 = ar;
    let g: ?Light = Light::Green;
    let g2 = g;
    let inner: ?i64 = 5;
    let n: ??i64 = inner;
    let n2 = n;
    let o = opaque(5);
    let op: ?opaque = o;
    let op2 = op;
    let f: Foo = Foo { x: 1 };
    let p: ?Foo = f;
    let p2 = p;
    let r: i64 = 0;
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
offer function main() -> i64 {
    let a: ?i64 = 5;
    let n: ?i64 = nil;
    let m: ?i64 = nil;
    let r: i64 = 0;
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
function prim_value(x: i64, y: i64) -> i64 {
    let a: ?i64 = x;
    let b: ?i64 = y;
    return bit(a == b);
}

function widths() -> i64 {
    let u: ?u8 = 200;
    let u2: ?u8 = 200;
    let u3: ?u8 = 201;
    let i: ?i8 = -1;
    let i2: ?i8 = -1;
    let f: ?f64 = 0.0;
    let g: ?f64 = -0.0;
    let h: ?f64 = 1.5;
    let h2: ?f64 = 1.5;
    let t: ?bool = true;
    let t2: ?bool = true;
    let r: i64 = 0;
    r = r.wrapping_add(bit(u == u2));
    r = r.wrapping_add(bit(u == u3).wrapping_mul(2));
    r = r.wrapping_add(bit(i == i2).wrapping_mul(4));
    r = r.wrapping_add(bit(f == g).wrapping_mul(8));
    r = r.wrapping_add(bit(h == h2).wrapping_mul(16));
    r = r.wrapping_add(bit(t == t2).wrapping_mul(32));
    return r;
}

function content() -> i64 {
    let s: ?str = "x";
    let s2: ?str = "x";
    let t: ?str = "y";
    let b: ?bytes = bytes::from([1, 2]);
    let b2: ?bytes = bytes::from([1, 2]);
    let b3: ?bytes = bytes::from([1, 3]);
    let n: ?str = nil;
    let r: i64 = 0;
    r = r.wrapping_add(bit(s == s2));
    r = r.wrapping_add(bit(s == t).wrapping_mul(2));
    r = r.wrapping_add(bit(b == b2).wrapping_mul(4));
    r = r.wrapping_add(bit(b == b3).wrapping_mul(8));
    r = r.wrapping_add(bit(s == n).wrapping_mul(16));
    return r;
}

function identity_kinds() -> i64 {
    let arr: [i64] = [1];
    let p: ?[i64] = arr;
    let q: ?[i64] = arr;
    let other: [i64] = [1];
    let r2: ?[i64] = other;
    let g: ?Light = Light::Green;
    let h: ?Light = Light::Green;
    let y: ?Light = Light::Yellow;
    let o = opaque(1);
    let op: ?opaque = o;
    let op2: ?opaque = o;
    let o3: ?opaque = opaque(1);
    let r: i64 = 0;
    r = r.wrapping_add(bit(p == q));
    r = r.wrapping_add(bit(p == r2).wrapping_mul(2));
    r = r.wrapping_add(bit(g == h).wrapping_mul(4));
    r = r.wrapping_add(bit(g == y).wrapping_mul(8));
    // opaque is by reference, under an optional too: the same box, never
    // two boxes over equal contents
    r = r.wrapping_add(bit(op == op2).wrapping_mul(16));
    r = r.wrapping_add(bit(op == o3).wrapping_mul(32));
    return r;
}

function chained() -> i64 {
    let i1: ?i64 = 5;
    let i2: ?i64 = 5;
    let a: ??i64 = i1;
    let b: ??i64 = i2;
    let z: ??i64 = nil;
    let z2: ??i64 = nil;
    let n1: ?i64 = nil;
    let n2: ?i64 = nil;
    let c: ??i64 = n1;
    let d: ??i64 = n2;
    let e: ??i64 = i1;
    let r: i64 = 0;
    r = r.wrapping_add(bit(a == b));
    r = r.wrapping_add(bit(a == z).wrapping_mul(2));
    r = r.wrapping_add(bit(z == z2).wrapping_mul(4));
    r = r.wrapping_add(bit(c == d).wrapping_mul(8));
    r = r.wrapping_add(bit(c == e).wrapping_mul(16));
    r = r.wrapping_add(bit(a != b).wrapping_mul(32));
    return r;
}

function array_reads() -> i64 {
    let a: [?i64] = [nil; 4];
    a[0] = 5;
    a[1] = 5;
    a[2] = 6;
    let s: [?str] = ["x", "x", "y"];
    let r: i64 = 0;
    r = r.wrapping_add(bit(a[0] == a[0]));
    r = r.wrapping_add(bit(a[0] == a[1]).wrapping_mul(2));
    r = r.wrapping_add(bit(a[0] == a[2]).wrapping_mul(4));
    r = r.wrapping_add(bit(a[3] == a[3]).wrapping_mul(8));
    r = r.wrapping_add(bit(s[0] == s[1]).wrapping_mul(16));
    r = r.wrapping_add(bit(s[0] == s[2]).wrapping_mul(32));
    return r;
}

function alias() -> i64 {
    let a = opaque::downcast<i64>(opaque(5i64));
    let b = opaque::downcast<i64>(opaque(5i64));
    let c = opaque::downcast<i64>(opaque(6i64));
    let n = opaque::downcast<i64>(opaque("s"));
    let r: i64 = 0;
    r = r.wrapping_add(bit(a == b));
    r = r.wrapping_add(bit(a == c).wrapping_mul(2));
    r = r.wrapping_add(bit(a == n).wrapping_mul(4));
    r = r.wrapping_add(bit(a != nil).wrapping_mul(8));
    return r;
}

function orec() -> i64 {
    let f: Foo = Foo { x: 1 };
    let p: ?Foo = f;
    let q: ?Foo = f;
    let other: ?Foo = Foo { x: 1 };
    let n: ?Foo = nil;
    let out: i64 = 0;
    out = out.wrapping_add(bit(p == q));
    out = out.wrapping_add(bit(p == other).wrapping_mul(2));
    out = out.wrapping_add(bit(p == n).wrapping_mul(4));
    out = out.wrapping_add(bit(p != nil).wrapping_mul(8));
    return out;
}
"#;

#[test]
fn two_present_primitives_compare_by_value() {
    let body = r#"
offer function main() -> i64 {
    return prim_value(5, 5).wrapping_add(prim_value(5, 6).wrapping_mul(2));
}
"#;
    assert_eq!(run_main(&format!("{HEAD}\n{BODIES}\n{body}")), 1);
}

#[test]
fn narrow_float_and_bool_payloads_keep_their_law() {
    let body = "\noffer function main() -> i64 { return widths(); }\n";
    assert_eq!(run_main(&format!("{HEAD}\n{BODIES}\n{body}")), 61);
}

#[test]
fn optional_str_and_bytes_compare_by_content() {
    let body = "\noffer function main() -> i64 { return content(); }\n";
    assert_eq!(run_main(&format!("{HEAD}\n{BODIES}\n{body}")), 5);
}

#[test]
fn optional_identity_kinds_compare_the_payload_cell() {
    let body = "\noffer function main() -> i64 { return identity_kinds(); }\n";
    assert_eq!(run_main(&format!("{HEAD}\n{BODIES}\n{body}")), 21);
}

#[test]
fn a_chained_optional_compares_layer_by_layer() {
    let body = "\noffer function main() -> i64 { return chained(); }\n";
    assert_eq!(run_main(&format!("{HEAD}\n{BODIES}\n{body}")), 13);
}

#[test]
fn array_reads_compare_by_value() {
    let body = "\noffer function main() -> i64 { return array_reads(); }\n";
    assert_eq!(run_main(&format!("{HEAD}\n{BODIES}\n{body}")), 27);
}

#[test]
fn a_downcast_alias_compares_by_its_payload() {
    let body = "\noffer function main() -> i64 { return alias(); }\n";
    assert_eq!(run_main(&format!("{HEAD}\n{BODIES}\n{body}")), 9);
}

#[test]
fn optional_records_compare_by_reference() {
    let body = "\noffer function main() -> i64 { return orec(); }\n";
    assert_eq!(run_main(&format!("{HEAD}\n{BODIES}\n{body}")), 9);
}

#[test]
fn the_dump_spells_the_optional_compare() {
    let src = "\
offer function main() -> i64 {
    let a: ?i64 = 5;
    let b: ?i64 = 6;
    if (a == b) { return 1; }
    return 0;
}
";
    let compiled = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app_main", src).build())
        .build()
        .compile()
        .expect("compose");
    assert!(
        compiled.graph.diags.is_empty(),
        "{:?}",
        compiled.graph.diags
    );
    let dump = compiled.ir_dump();
    let lines: Vec<&str> = dump.lines().collect();
    let start = lines
        .iter()
        .position(|l| l.starts_with("function #") && l.contains(" main("))
        .expect("main in the dump");
    let end = lines[start + 1..]
        .iter()
        .position(|l| l.starts_with("function #"))
        .map(|i| start + 1 + i)
        .unwrap_or(lines.len());
    let main_body = lines[start..end].join("\n");
    assert!(
        main_body
            .lines()
            .any(|l| l.contains("optcmp true r") && l.ends_with(":i64")),
        "the optional compare lowers to one optcmp over the payload law:\n{main_body}"
    );
    assert!(
        !main_body.contains("refeq"),
        "the optional compare is not a refeq:\n{main_body}"
    );
}
