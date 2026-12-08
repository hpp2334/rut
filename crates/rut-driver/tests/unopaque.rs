//! `unopaque<T>(b) -> T` — the erasure box's inverse: every kind's
//! round-trip (`opaque(x)` → `unopaque<T>` → x), the alias law through
//! the recovery, and the mismatch discipline (the recovery is the
//! seal's exact inversion — an interface spelling recovers a box
//! sealed AS that interface, the reflect plan's seal amendment; every
//! other mismatch is the `BadUnbox` trap naming both types).

/// Compile, flatten, verify, and run a single-module `main` returning i32.
use rut_ast::parser::Mode;

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compile(src: &str) -> rut_driver::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src, Mode::Impl).build())
        .build()
        .compile()
    {
        Ok(c) => c.graph,
        Err(e) => rut_driver::GraphOutput {
            diags: vec![rut_lexer::diag::Diag::new(
                rut_lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

fn run_main(src: &str) -> i32 {
    let out = compile(src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = rut_core::link::flatten(out.program.expect("program"));
    rut_vm::verify::verify(&prog).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("run")
}

/// Compile and return the diagnostics (the refusal lane).
fn diags_of(src: &str) -> Vec<String> {
    let out = compile(src);
    out.diags.iter().map(|d| d.msg.clone()).collect()
}

#[test]
fn every_kind_round_trips_through_the_box() {
    // i32, f64, bool, str, bytes, a record, a tuple — box, recover,
    // compare: the recovered value IS the sealed one
    let src = "struct Point { pub x: i32; pub y: i32; }\nentry fn main() -> i32 {\n    let bi = opaque(7);\n    let vi: i32 = unopaque<i32>(bi);\n    let bf = opaque(2.5f64);\n    let vf: f64 = unopaque<f64>(bf);\n    let bb = opaque(true);\n    let vb: bool = unopaque<bool>(bb);\n    let bs = opaque(\"hi\");\n    let vs: str = unopaque<str>(bs);\n    let bz = opaque(bytes::from([1u8, 2u8, 3u8]));\n    let vz: bytes = unopaque<bytes>(bz);\n    let bp = opaque(Point { x: 3, y: 4 });\n    let vp: Point = unopaque<Point>(bp);\n    let bt = opaque((1, 2));\n    let vt: (i32, i32) = unopaque<(i32, i32)>(bt);\n    let acc: i32 = vi + (vf as i32) + (vb as i32) + (vs == \"hi\") as i32\n        + (vz.len() as i32) + vp.x + vp.y + (vt.0 + vt.1);\n    return acc;\n}\n";
    assert_eq!(run_main(src), 7 + 2 + 1 + 1 + 3 + 3 + 4 + 3);
}

#[test]
fn a_record_recovery_shares_the_source_cell() {
    // the alias law through the inverse: the recovery writes through
    // to the source (one cell, everywhere), like downcast's
    let src = "struct Point { pub x: i32; pub y: i32; }\nentry fn main() -> i32 {\n    let p = Point { x: 1, y: 2 };\n    let b = opaque(p);\n    let back: Point = unopaque<Point>(b);\n    back.x = 99;\n    return p.x;\n}\n";
    assert_eq!(run_main(src), 99);
}

#[test]
fn a_mismatch_is_the_bad_unbox_trap() {
    // the erased content is a runtime fact: the box holds i32, f64 is
    // recovered — the trap names both types
    let src = "\
entry fn main() -> i32 {
    let b = opaque(7);
    let v: f64 = unopaque<f64>(b);
    return v as i32;
}
";
    let out = compile(src);
    assert!(
        out.diags.is_empty(),
        "the mismatch is a runtime fact: {:?}",
        out.diags
    );
    let prog = rut_core::link::flatten(out.program.expect("program"));
    rut_vm::verify::verify(&prog).expect("verify");
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    let err = vm
        .call::<_, i32>("main", ())
        .expect_err("the mismatch traps");
    let msg = format!("{err:?}");
    assert!(msg.contains("BadUnbox"), "{msg}");
    assert!(
        msg.contains("i32") && msg.contains("f64"),
        "the trap names both types: {msg}"
    );
}

#[test]
fn an_interface_spelling_recovers_its_own_seal_at_runtime() {
    // the seal amendment (the reflect plan's): a box may carry an
    // interface object, and the recovery is the seal's exact inversion
    // — `unopaque<Shape>` on a box sealed AS `Shape` recovers the
    // object (the old Future-only exception, now general); on anything
    // else the mismatch is the runtime BadUnbox naming both types
    let round_trip = "\
interface Shape { fn area(self) -> f64; }
struct Sq impl Shape { s: f64;
    pub fn new(s: f64) -> Sq { return Sq { s: s }; }
    pub fn area(self) -> f64 { return self.s * self.s; }
}
entry fn main() -> i32 {
    let sq: Shape = Sq::new(3.0);
    let b = opaque(sq);
    let back: Shape = unopaque<Shape>(b);
    return back.area() as i32;
}
";
    assert_eq!(run_main(round_trip), 9);
    let mismatch = "\
interface Shape { fn area(self) -> f64; }
struct Sq impl Shape { s: f64;
    pub fn area(self) -> f64 { return self.s * self.s; }
}
entry fn main() -> i32 {
    let b = opaque(5);
    let s: Shape = unopaque<Shape>(b);
    return 0;
}
";
    let out = compile(mismatch);
    assert!(
        out.diags.is_empty(),
        "the mismatch is a runtime fact: {:?}",
        out.diags
    );
    let prog = rut_core::link::flatten(out.program.expect("program"));
    rut_vm::verify::verify(&prog).expect("verify");
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    let err = vm
        .call::<_, i32>("main", ())
        .expect_err("the mismatch traps");
    let msg = format!("{err:?}");
    assert!(msg.contains("BadUnbox"), "{msg}");
    assert!(
        msg.contains("Shape") && msg.contains("i32"),
        "the trap names both types: {msg}"
    );
}

#[test]
fn unopaque_takes_an_opaque_box_only() {
    // a non-box operand diagnoses — the erasure is a spelled value
    let ds = diags_of(
        "entry fn main() -> i32 {\n    let v: i32 = unopaque<i32>(7);\n    return v;\n}\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("unopaque takes an `opaque` box")),
        "{ds:?}"
    );
}
