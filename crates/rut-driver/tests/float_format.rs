//! The float-render law: shortest round-trip decimal digits, plain in the
//! `-6 <= e <= 20` band and scientific with trimmed fractional zeros and
//! no `+`/leading exponent zero outside it. `-0`, `NaN`, and infinities
//! keep their spellings; `f32` and `f64` share the rule.

mod common;
use common as rut_vm;
use rut_host::RutStrHandle;
use std::rc::Rc;

fn run_main(src: &str) -> String {
    let out = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app_main", src).build())
        .build()
        .compile();
    let out = match out {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.msg)],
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
    vm.call::<_, RutStrHandle>("main", ())
        .expect("run")
        .to_string()
}

#[test]
fn f64_render_band_and_scientific_spellings() {
    let src = r#"
offer function main() -> str {
    let a: f64 = 3.5f64;
    let b: f64 = 0.1f64;
    let c: f64 = 1e20f64;
    let d: f64 = 1e22f64;
    let e: f64 = 1e300f64;
    let f: f64 = 1e-300f64;
    let g: f64 = 1e-22f64;
    let h: f64 = -0.0f64;
    let i: f64 = nan;
    let j: f64 = inf;
    let k: f64 = -inf;
    let l: f64 = 0.000001f64;
    let m: f64 = 0.0000001f64;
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
offer function main() -> str {
    let a: f32 = 3.5f64 as f32;
    let b: f32 = 1e22f64 as f32;
    let c: f32 = 3.4028235e38f64 as f32;
    let d: f32 = 1.1754944e-38f64 as f32;
    let e: f32 = 1e-45f64 as f32;
    let f: f32 = 1e20f64 as f32;
    let g: f32 = -0.0f64 as f32;
    return f"{a}|{b}|{c}|{d}|{e}|{f}|{g}";
}
"#;
    assert_eq!(
        run_main(src),
        "3.5|1e22|3.4028235e38|1.1754944e-38|1e-45|100000000000000000000|-0"
    );
}
