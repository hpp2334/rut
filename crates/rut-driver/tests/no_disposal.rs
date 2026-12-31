//! The no-disposal law's negative pins: the source-level destructor hook
//! and its context type are gone. Bracket marker words are parse errors,
//! `DisposalContext` is neither a builtin export nor an in-scope type,
//! `Disposal` carries no `[disposal]` hint, and an ordinary `release`
//! method stays an ordinary method.

mod common;
use common as rut_vm;
use std::rc::Rc;

/// One source pkg over the auto core — the chain's graph.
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

fn diags(src: &str) -> Vec<String> {
    compile(src)
        .diags
        .iter()
        .map(|d| d.message.clone())
        .collect()
}

fn parse_errors(src: &str) -> Vec<String> {
    let p = rut_ast::parser::parse_with_recover(src.to_string(), &mut rut_ast::Interner::new());
    assert!(!p.ast().is_clean(), "source must be a parse error: {src}");
    let errors: Vec<String> = p.ast().errors().iter().map(|d| d.message.clone()).collect();
    assert!(
        !errors.is_empty(),
        "parse error must carry a message: {src}"
    );
    errors
}

#[test]
fn bracket_disposal_marker_is_a_parse_error_everywhere() {
    let cases = [
        (
            "struct member",
            "struct C { public n: int32; [disposal] public function release(self) -> int32 { return self.n; } }\noffer function main() -> int32 { return 0; }\n",
        ),
        (
            "interface member",
            "interface I { [disposal] function release(self) -> nil; }\noffer function main() -> int32 { return 0; }\n",
        ),
        (
            "free function",
            "[disposal] function release() -> nil { }\noffer function main() -> int32 { return 0; }\n",
        ),
    ];
    for (what, src) in cases {
        let errors = parse_errors(src);
        assert!(
            errors
                .iter()
                .all(|msg| !msg.contains("not a designated surface")),
            "{what}: the marker is a parse error, not the old checker marker: {errors:?}"
        );
    }
}

#[test]
fn disposal_context_is_not_a_builtin_export_or_an_in_scope_type() {
    let ds = diags(
        "import { DisposalContext } from \"builtin\";\noffer function main() -> int32 { return 0; }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("`DisposalContext` is not exported by `builtin`")),
        "importing DisposalContext fails unresolved: {ds:?}"
    );
    let ds = diags(
        "function f(x: DisposalContext) -> int32 { return 0; }\noffer function main() -> int32 { return 0; }\n",
    );
    assert!(
        ds.iter().any(|d| {
            d.contains("DisposalContext")
                && (d.contains("unknown type") || d.contains("not in scope"))
        }),
        "DisposalContext is not in scope in type position: {ds:?}"
    );
    assert!(
        !ds.iter().any(|d| d.contains("import { DisposalContext }")),
        "no ghost import hint: {ds:?}"
    );
}

#[test]
fn disposal_is_an_ordinary_unknown_type_with_no_hook_hint() {
    let ds = diags(
        "function f(x: Disposal) -> int32 { return 0; }\noffer function main() -> int32 { return 0; }\n",
    );
    let other = diags(
        "function f(x: NotAType) -> int32 { return 0; }\noffer function main() -> int32 { return 0; }\n",
    );
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(other.len(), 1, "{other:?}");
    assert_eq!(
        ds[0].replace("Disposal", "NotAType"),
        other[0],
        "`Disposal` is an ordinary unknown type"
    );
    assert!(
        !ds[0].contains("[disposal]"),
        "no `[disposal]` hint: {ds:?}"
    );
}

#[test]
fn ordinary_release_method_compiles_and_calls_normally() {
    let src = r#"
struct C {
    public n: int32;
    public function release(self) -> int32 { return self.n; }
}
offer function main() -> int32 {
    let c = C { n: 41 };
    return c.release() + 1;
}
"#;
    let out = compile(src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("linked program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    assert_eq!(vm.call::<_, i32>("main", ()).expect("run"), 42);
}
