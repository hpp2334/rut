//! Raw string literals are ordinary `str` module-const initializers; a
//! call or operator in a module const is still refused with the existing
//! load-time sentence.

mod common;

fn compile(src: &str) -> rut_driver::CompiledRun {
    rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src).build())
        .build()
        .compile()
        .expect("the module composes")
}

fn msgs(c: &rut_driver::CompiledRun) -> Vec<String> {
    c.diags().iter().map(|d| d.msg.clone()).collect()
}

#[test]
fn raw_string_module_consts_compile_and_run() {
    let src = r##"const A: str = r"x";
const B: str = r#"y"#;
offer function main() -> i32 {
    if (A == "x" && B == "y") { return 42; }
    return 0;
}
"##;
    let compiled = compile(src);
    let ms = msgs(&compiled);
    assert!(ms.is_empty(), "unexpected diagnostics: {ms:?}");
    let program = common::TestProgram::from_compiled(compiled).expect("linked program");
    let mut vm = common::TestVm::builder()
        .program(program)
        .build()
        .expect("vm");
    assert_eq!(vm.call::<_, i32>("main", ()).expect("run"), 42);
}

#[test]
fn non_literal_module_consts_keep_the_load_time_refusal() {
    for src in [
        "function f() -> str { return \"x\"; }\n\
         const C: str = f();\n\
         offer function main() -> nil {}\n",
        "const C: i32 = 1 + 2;\n\
         offer function main() -> nil {}\n",
    ] {
        let compiled = compile(src);
        let ms = msgs(&compiled);
        assert!(
            ms.iter().any(|m| m
                == "module `const` initializers must be load-time expressions — literals only in this build"),
            "want the load-time sentence for {src:?}: {ms:?}"
        );
    }
}
