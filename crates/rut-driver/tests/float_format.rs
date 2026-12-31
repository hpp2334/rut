//! The float-render law: shortest round-trip decimal digits, plain in the
//! `-6 <= e <= 20` band and scientific with trimmed fractional zeros and
//! no `+`/leading exponent zero outside it. `-0`, `NaN`, and infinities
//! keep their spellings; `f32` and `f64` share the rule.

mod common;
use common as rut_vm;
use rut_host::RutStringHandle;
use std::rc::Rc;

fn run_main(src: &str) -> String {
    let out = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app_main", src).build())
        .build()
        .compile();
    let out = match out {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    };
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("linked program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, RutStringHandle>("main", ())
        .expect("run")
        .to_string()
}

#[test]
fn f64_render_band_and_scientific_spellings() {
    let src = r#"
offer function main() -> string {
    let a: float64 = 3.5float64;
    let b: float64 = 0.1float64;
    let c: float64 = 1e20float64;
    let d: float64 = 1e22float64;
    let e: float64 = 1e300float64;
    let f: float64 = 1e-300float64;
    let g: float64 = 1e-22float64;
    let h: float64 = -0.0float64;
    let i: float64 = nan;
    let j: float64 = inf;
    let k: float64 = -inf;
    let l: float64 = 0.000001float64;
    let m: float64 = 0.0000001float64;
    return f"{a}|{b}|{c}|{d}|{e}|{f}|{g}|{h}|{i}|{j}|{k}|{l}|{m}";
}
"#;
    assert_eq!(
        run_main(src),
        "3.5|0.1|100000000000000000000|1e22|1e300|1e-300|1e-22|-0|NaN|inf|-inf|0.000001|1e-7"
    );
}

#[test]
fn f32_extremes_use_the_same_rule() {
    let src = r#"
offer function main() -> string {
    let a: float32 = 3.5float64 as float32;
    let b: float32 = 1e22float64 as float32;
    let c: float32 = 3.4028235e38float64 as float32;
    let d: float32 = 1.1754944e-38float64 as float32;
    let e: float32 = 1e-45float64 as float32;
    let f: float32 = 1e20float64 as float32;
    let g: float32 = -0.0float64 as float32;
    return f"{a}|{b}|{c}|{d}|{e}|{f}|{g}";
}
"#;
    assert_eq!(
        run_main(src),
        "3.5|1e22|3.4028235e38|1.1754944e-38|1e-45|100000000000000000000|-0"
    );
}
