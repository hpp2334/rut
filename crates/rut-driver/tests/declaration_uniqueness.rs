//! The declaration-uniqueness law: every declaration owns a namespace for
//! its own name list (generic parameters, parameters, struct fields, struct
//! and interface methods, enum variants), and a repeated name is a compile
//! error at the second (and each later) occurrence — before any declaration
//! table is built, so no duplicate row reaches the checker or emit.

mod common;

struct Outcome {
    msgs: Vec<String>,
    diags: Vec<rut_driver::Diag>,
    rendered: String,
    program: Option<common::TestProgram>,
}

fn compile(src: &str) -> Outcome {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src).build())
        .build()
        .compile()
    {
        Ok(c) => {
            let rendered = c.render_diags();
            let diags = c.diags().to_vec();
            let msgs = diags.iter().map(|d| d.message.clone()).collect();
            let program = if diags.is_empty() {
                common::TestProgram::from_compiled(c)
            } else {
                None
            };
            Outcome {
                msgs,
                diags,
                rendered,
                program,
            }
        }
        Err(e) => Outcome {
            msgs: vec![e.message.clone()],
            rendered: String::new(),
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

fn run_main(src: &str) -> i32 {
    let out = compile(src);
    assert!(out.msgs.is_empty(), "unexpected diags: {:?}", out.msgs);
    let program = out.program.expect("linked program");
    let mut vm = common::TestVm::builder()
        .program(program)
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("main runs")
}

fn assert_duplicate_field(src: &str, field: &str, owner: &str) {
    let out = compile(src);
    let want = format!("duplicate field `{field}` on `{owner}`");
    assert!(
        out.msgs.iter().any(|m| m == &want),
        "expected {want:?}, got {:?}",
        out.msgs
    );
    assert!(
        !out.msgs
            .iter()
            .any(|m| m.contains("emit:") || m.contains("missing field")),
        "no emit/missing-field cascade: {:?}",
        out.msgs
    );
    assert!(out.program.is_none(), "a duplicate declaration never emits");
    assert!(
        out.rendered.contains("--> test:3:"),
        "the diagnostic points at the second field line: {}",
        out.rendered
    );
}

#[test]
fn duplicate_struct_fields_diagnose_before_tables_are_built() {
    // initializer on the second field + an empty literal
    assert_duplicate_field(
        "struct S {\n    public a: int32;\n    public a: int32 = 7;\n}\noffer function main() {\n    let s = S {};\n}\n",
        "a",
        "S",
    );
    // a literal naming the duplicated field
    assert_duplicate_field(
        "struct S {\n    public a: int32;\n    public a: int32;\n}\noffer function main() {\n    let s = S { a: 1 };\n}\n",
        "a",
        "S",
    );
    // unused struct
    assert_duplicate_field(
        "struct S {\n    public a: int32;\n    public a: int32;\n}\noffer function main() { }\n",
        "a",
        "S",
    );
    // generic template
    assert_duplicate_field(
        "struct Box<T> {\n    public v: T;\n    public v: T;\n}\noffer function main() { }\n",
        "v",
        "Box",
    );
}

#[test]
fn duplicate_function_parameter_diagnoses_at_the_second_occurrence() {
    let src = "function f(\n    a: int32,\n    a: int32\n) -> int32 { return a; }\noffer function main() -> int32 { return f(1, 2); }\n";
    let out = compile(src);
    assert_eq!(
        out.msgs,
        vec!["duplicate parameter `a` on `f`".to_string()],
        "{:?}",
        out.msgs
    );
    let second = src.match_indices("a: int32").nth(1).expect("second a").0 as u32;
    assert_eq!(
        (out.diags[0].start, out.diags[0].end),
        (second, second + 1),
        "{:?}",
        out.diags
    );
    assert!(
        out.rendered.contains("--> test:3:"),
        "the diagnostic points at the second parameter line: {}",
        out.rendered
    );
}

#[test]
fn duplicate_method_interface_and_lambda_parameters_diagnose() {
    let method = compile(
        "struct S {\n    public function m(self, a: int32, a: int32) { }\n}\noffer function main() { }\n",
    );
    assert_eq!(
        method.msgs,
        vec!["duplicate parameter `a` on `S.m`".to_string()],
        "{:?}",
        method.msgs
    );
    let iface = compile(
        "interface I {\n    function m(self, a: int32, a: int32) -> nil;\n}\noffer function main() { }\n",
    );
    assert_eq!(
        iface.msgs,
        vec!["duplicate parameter `a` on `I.m`".to_string()],
        "{:?}",
        iface.msgs
    );
    let lambda = compile(
        "offer function main() -> nil {\n    let f = function (a: int32, a: int32) -> int32 { return a; };\n    return;\n}\n",
    );
    assert_eq!(
        lambda.msgs,
        vec!["duplicate parameter `a` on `lambda`".to_string()],
        "{:?}",
        lambda.msgs
    );
}

#[test]
fn every_duplicate_occurrence_is_reported() {
    let out = compile(
        "function g(a: int32, a: int32, a: int32) -> int32 { return a; }\noffer function main() { }\n",
    );
    assert_eq!(
        out.msgs,
        vec![
            "duplicate parameter `a` on `g`".to_string(),
            "duplicate parameter `a` on `g`".to_string(),
        ],
        "{:?}",
        out.msgs
    );
}

#[test]
fn duplicate_generic_parameters_diagnose_per_owner() {
    let cases = [
        (
            "struct Dup<T, T> {\n    public x: T;\n}\noffer function main() { }\n",
            "duplicate generic parameter `T` on `Dup`",
        ),
        (
            "function f<T, T>(x: T) -> T { return x; }\noffer function main() { }\n",
            "duplicate generic parameter `T` on `f`",
        ),
        (
            "interface I<T, T> {\n    function m(self) -> nil;\n}\noffer function main() { }\n",
            "duplicate generic parameter `T` on `I`",
        ),
        (
            "struct S {\n    function m<T, T>(self) { }\n}\noffer function main() { }\n",
            "duplicate generic parameter `T` on `S.m`",
        ),
    ];
    for (src, want) in cases {
        let out = compile(src);
        assert_eq!(out.msgs, vec![want.to_string()], "{want}: {:?}", out.msgs);
    }
}

#[test]
fn duplicate_enum_variants_diagnose() {
    let out = compile("enum E {\n    A,\n    B,\n    A\n}\noffer function main() { }\n");
    assert_eq!(
        out.msgs,
        vec!["duplicate enum variant `A` on `E`".to_string()],
        "{:?}",
        out.msgs
    );
    assert!(
        out.rendered.contains("--> test:4:"),
        "the diagnostic points at the second variant: {}",
        out.rendered
    );
}

#[test]
fn duplicate_interface_methods_diagnose_identical_and_conflicting() {
    let identical = compile(
        "interface I {\n    function f(self) -> nil;\n    function f(self) -> nil;\n}\noffer function main() { }\n",
    );
    assert_eq!(
        identical.msgs,
        vec!["duplicate method `f` on `I`".to_string()],
        "{:?}",
        identical.msgs
    );

    let conflicting = compile(
        "interface J {\n    function g(self) -> int32;\n    function g(self, x: int32) -> int32;\n}\n\
         struct S implement J {\n    v: int32;\n    public function g(self) -> int32 { return self.v; }\n}\n\
         offer function main() { }\n",
    );
    assert!(
        conflicting
            .msgs
            .iter()
            .any(|m| m == "duplicate method `g` on `J`"),
        "{:?}",
        conflicting.msgs
    );
    assert!(
        !conflicting
            .msgs
            .iter()
            .any(|m| m.contains("signature differs")),
        "the gate stops before implementer conformance: {:?}",
        conflicting.msgs
    );
    assert!(
        !conflicting
            .msgs
            .iter()
            .any(|m| m.contains("emit:") || m.contains("missing field")),
        "no cascade: {:?}",
        conflicting.msgs
    );
    assert!(
        conflicting.rendered.contains("--> test:3:"),
        "the diagnostic points at the second interface method: {}",
        conflicting.rendered
    );
}

#[test]
fn duplicate_struct_methods_diagnose_via_the_gate() {
    let src = "struct S { public x: int32 ;\n public function m(self) -> int32 { return 1; } \n public function m(self) -> int32 { return 2; } }\n                           offer function main() -> int32 { return 0; }\n";
    let out = compile(src);
    assert_eq!(
        out.msgs,
        vec!["duplicate method `m` on `S`".to_string()],
        "{:?}",
        out.msgs
    );
}

#[test]
fn local_shadowing_is_not_a_declaration_duplicate() {
    let src = "function shadow(p: int32) -> int32 {\n\
               \x20   let x = 1;\n\
               \x20   let x = x + 1;\n\
               \x20   let p = p + 10;\n\
               \x20   return p + x;\n\
               }\n\
               offer function main() -> int32 { return shadow(3); }\n";
    assert_eq!(run_main(src), 15);
}
