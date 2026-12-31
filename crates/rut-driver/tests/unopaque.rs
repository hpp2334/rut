//! `unopaque::<T>(b) -> T` — the erasure box's inverse: every kind's
//! round-trip (`opaque(x)` → `unopaque::<T>` → x), the alias law through
//! the recovery, and the mismatch discipline (the recovery is the
//! seal's exact inversion — an interface spelling recovers a box
//! sealed AS that interface, the reflect plan's seal amendment; every
//! other mismatch is the `BadUnbox` trap naming both types).

mod common;
use common as rut_vm;
/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compile(src: &str) -> common::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src).build())
        .build()
        .compile()
    {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

fn run_main(src: &str) -> i32 {
    let out = compile(src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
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
    out.diags.iter().map(|d| d.message.clone()).collect()
}

#[test]
fn every_kind_round_trips_through_the_box() {
    // i32, f64, bool, str, bytes, a record, a tuple — box, recover,
    // compare: the recovered value IS the sealed one
    let src = "struct Point { public x: int32; public y: int32; }\noffer function main() -> int32 {\n    let bi = opaque(7);\n    let vi: int32 = unopaque::<int32>(bi);\n    let bf = opaque(2.5float64);\n    let vf: float64 = unopaque::<float64>(bf);\n    let bb = opaque(true);\n    let vb: boolean = unopaque::<boolean>(bb);\n    let bs = opaque(\"hi\");\n    let vs: string = unopaque::<string>(bs);\n    let bz = opaque(bytes::from([1uint8, 2uint8, 3uint8]));\n    let vz: bytes = unopaque::<bytes>(bz);\n    let bp = opaque(Point { x: 3, y: 4 });\n    let vp: Point = unopaque::<Point>(bp);\n    let bt = opaque((1, 2));\n    let vt: (int32, int32) = unopaque::<(int32, int32)>(bt);\n    let acc: int32 = vi + (vf as int32) + (if (vb) { 1 } else { 0 }) + (if (vs == \"hi\") { 1 } else { 0 })\n        + (vz.length() as int32) + vp.x + vp.y + (vt.0 + vt.1);\n    return acc;\n}\n";
    assert_eq!(run_main(src), 7 + 2 + 1 + 1 + 3 + 3 + 4 + 3);
}

#[test]
fn a_record_recovery_shares_the_source_cell() {
    // the alias law through the inverse: the recovery writes through
    // to the source (one cell, everywhere), like downcast's
    let src = "struct Point { public x: int32; public y: int32; }\noffer function main() -> int32 {\n    let p = Point { x: 1, y: 2 };\n    let b = opaque(p);\n    let back: Point = unopaque::<Point>(b);\n    back.x = 99;\n    return p.x;\n}\n";
    assert_eq!(run_main(src), 99);
}

#[test]
fn a_mismatch_is_the_bad_unbox_trap() {
    // the erased content is a runtime fact: the box holds i32, str is
    // recovered — the trap names both the requested and actual types
    let src = "\
offer function main() -> int32 {
    let b = opaque(7);
    let v: string = unopaque::<string>(b);
    return v.length();
}
";
    let out = compile(src);
    assert!(
        out.diags.is_empty(),
        "the mismatch is a runtime fact: {:?}",
        out.diags
    );
    let prog = out.program.expect("program");
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    let err = vm
        .call::<_, i32>("main", ())
        .expect_err("the mismatch traps");
    assert_eq!(err.kind, rut_vm::TrapKind::BadUnbox);
    assert_eq!(
        err.message,
        "BadUnbox: cannot recover `string` from erased box holding `int32`"
    );
}

#[test]
fn an_interface_spelling_recovers_its_own_seal_at_runtime() {
    // the opaque-seal law: a box may carry an interface object, and both
    // `downcast::<Draw>` and `unopaque::<Draw>` recover a box sealed AS
    // `Draw`; on anything else the mismatch is the runtime BadUnbox
    // naming both the requested interface and the actual type
    let round_trip = "\
interface Draw { function draw(self) -> int32; }
struct Dot implement Draw { n: int32;
    public function new(n: int32) -> Dot { return Dot { n: n }; }
    public function draw(self) -> int32 { return self.n; }
}
offer function main() -> int32 {
    let d: Draw = Dot::new(7);
    let b = opaque(d);
    let down = opaque::downcast::<Draw>(b);
    let back: Draw = unopaque::<Draw>(b);
    return down!.draw() * 10 + back.draw();
}
";
    assert_eq!(run_main(round_trip), 77);
    let mismatch = "\
interface Draw { function draw(self) -> int32; }
struct Dot implement Draw { n: int32;
    public function draw(self) -> int32 { return self.n; }
}
offer function main() -> int32 {
    let b = opaque(5);
    let d: Draw = unopaque::<Draw>(b);
    return d.draw();
}
";
    let out = compile(mismatch);
    assert!(
        out.diags.is_empty(),
        "the mismatch is a runtime fact: {:?}",
        out.diags
    );
    let prog = out.program.expect("program");
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    let err = vm
        .call::<_, i32>("main", ())
        .expect_err("the mismatch traps");
    assert_eq!(err.kind, rut_vm::TrapKind::BadUnbox);
    assert!(
        err.message.contains("Draw") && err.message.contains("int32"),
        "the trap names both types: {}",
        err.message
    );
}

#[test]
fn unopaque_takes_an_opaque_box_only() {
    // a non-box operand diagnoses — the erasure is a spelled value
    let ds = diags_of(
        "offer function main() -> int32 {\n    let v: int32 = unopaque::<int32>(7);\n    return v;\n}\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("unopaque takes an `opaque` box")),
        "{ds:?}"
    );
}
