//! Naming conventions are advisory style, not compiler laws: the
//! compiler accepts arbitrary identifier casing and attaches no semantics
//! to PascalCase or lower_snake_case.

mod common;
use common as rut_vm;
use rut_vm::interp::Vm;

const SRC: &str = r#"
type BadAlias = i32;

struct lower {
    public x: i32;
    public function new(x: i32) -> Self { return Self { x: x }; }
}

function Upper() -> i32 {
    let alias: BadAlias = 40;
    let s = lower::new(2);
    return alias + s.x;
}

offer function main() -> i32 {
    return Upper();
}
"#;

#[test]
fn arbitrary_identifier_casing_compiles_clean_and_runs() {
    let compiled = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", SRC).build())
        .build()
        .compile()
        .expect("compiles");
    assert!(
        compiled.diags().is_empty(),
        "zero naming diagnostics: {:?}",
        compiled.diags()
    );
    let mut vm = Vm::new_from_compiled(compiled)
        .expect("compiled parts")
        .build()
        .expect("vm");
    let n: i32 = vm.call("main", ()).expect("run");
    assert_eq!(n, 42, "the program's expected output");
}
