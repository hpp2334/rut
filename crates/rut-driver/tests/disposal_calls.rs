//! The engine-only disposal law: `[disposal]` designates the cell-death
//! hook, so no source method-call target exists; direct calls and calls
//! inside a dispose body are refused naming the hook, while the engine's
//! refcount-zero disposal still runs each hook exactly once.

mod common;
use common as rut_vm;
use std::cell::RefCell;
use std::rc::Rc;

fn compile_bundle(bundle: rut_driver::Bundle) -> common::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(bundle)
        .build()
        .compile()
    {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.msg)],
            program: None,
        },
    }
}

fn compile(src: &str) -> common::GraphOutput {
    compile_bundle(rut_driver::BundleBuilder::module("app_main", src).build())
}

fn run_logged(src: &str) -> (rut_vm::interp::Vm, Vec<String>) {
    let combined = format!("{src}\nimport {{Logger}} from \"ink\";\n");
    let world: Vec<rut_driver::Pkg> = common::zip_pkgs("ink");
    let program = world
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p))
        .pkg(
            rut_driver::Pkg::builder("app_main", &combined)
                .manifest(rut_driver::Manifest::lib("app_main", &["ink"]))
                .build(),
        )
        .root("app_main")
        .build();
    let lines: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut vm = common::boot_program(program, limits, Some(lines.clone()));
    vm.call::<_, i32>("main", ()).expect("run");
    let out_lines = lines.borrow().clone();
    (vm, out_lines)
}

const HOOK: &str = "`release` is the engine's cell-death hook — a `[disposal]` member runs at refcount zero and cannot be called";

const CHILD: &str = r#"
import { DisposalContext } from "builtin";
struct Child {
    public n: i32 = 0;
    [disposal] function release(self, cx: DisposalContext) { }
}
"#;

#[test]
fn direct_method_call_to_a_disposal_hook_is_refused() {
    let src = format!(
        r#"{CHILD}
function misuse(c: Child, cx: DisposalContext) {{
    c.release(cx);
}}
offer function main() -> i32 {{ return 0; }}
"#
    );
    let out = compile(&src);
    let msgs: Vec<String> = out.diags.iter().map(|d| d.msg.clone()).collect();
    assert_eq!(msgs, vec![HOOK.to_string()], "diags: {msgs:?}");
    assert!(out.program.is_none(), "the refused call must not compile");
}

#[test]
fn same_package_static_disposal_hook_call_is_refused() {
    let src = format!(
        r#"{CHILD}
function misuse(c: Child, cx: DisposalContext) {{
    Child::release(c, cx);
}}
offer function main() -> i32 {{ return 0; }}
"#
    );
    let out = compile(&src);
    let msgs: Vec<String> = out.diags.iter().map(|d| d.msg.clone()).collect();
    assert_eq!(msgs, vec![HOOK.to_string()], "diags: {msgs:?}");
    assert!(out.program.is_none(), "the refused call must not compile");
}

#[test]
fn a_dispose_body_calling_a_child_hook_is_refused() {
    let src = format!(
        r#"{CHILD}
struct Parent {{
    public child: Child;
    public n: i32 = 0;
    [disposal] function release(self, cx: DisposalContext) {{
        self.child.release(cx);
    }}
}}
offer function main() -> i32 {{ return 0; }}
"#
    );
    let out = compile(&src);
    let msgs: Vec<String> = out.diags.iter().map(|d| d.msg.clone()).collect();
    assert_eq!(msgs, vec![HOOK.to_string()], "diags: {msgs:?}");
    assert!(out.program.is_none(), "the refused call must not compile");
}

#[test]
fn imported_struct_disposal_hook_calls_are_refused() {
    let lib = r#"
import { DisposalContext } from "builtin";
export struct Child {
    public n: i32 = 0;
    [disposal] public function release(self, cx: DisposalContext) { }
}
"#;
    let receiver_call = r#"
import { Child } from "lib";
import { DisposalContext } from "builtin";
function misuse(c: Child, cx: DisposalContext) { c.release(cx); }
offer function main() -> i32 { return 0; }
"#;
    let static_call = r#"
import { Child } from "lib";
import { DisposalContext } from "builtin";
function misuse(c: Child, cx: DisposalContext) { Child::release(c, cx); }
offer function main() -> i32 { return 0; }
"#;
    for app in [receiver_call, static_call] {
        let bundle = rut_driver::Bundle::builder()
            .pkg(rut_driver::Pkg::builder("lib", lib).build())
            .pkg(
                rut_driver::Pkg::builder("app", app)
                    .manifest(rut_driver::Manifest::lib("app", &["lib"]))
                    .build(),
            )
            .root("app")
            .build();
        let out = compile_bundle(bundle);
        let msgs: Vec<String> = out.diags.iter().map(|d| d.msg.clone()).collect();
        assert_eq!(msgs, vec![HOOK.to_string()], "diags: {msgs:?}");
        assert!(out.program.is_none(), "the refused call must not compile");
    }
}

#[test]
fn valid_disposal_hooks_still_run_once() {
    let src = r#"
import { DisposalContext } from "builtin";
struct Child {
    public n: i32 = 0;
    [disposal] function release(self, cx: DisposalContext) {
        let n2 = self.n; Logger::new("t").info(f"child {n2}");
    }
}
struct Parent {
    public child: Child;
    public n: i32 = 0;
    [disposal] function release(self, cx: DisposalContext) {
        let n3 = self.n; Logger::new("t").info(f"parent {n3}");
    }
}
offer function main() -> i32 {
    let p = Parent { child: Child { n: 2 }, n: 1 };
    return p.n;
}
"#;
    let (mut vm, lines) = run_logged(src);
    let mut sorted = lines.clone();
    sorted.sort();
    assert_eq!(
        sorted,
        vec!["child 2".to_string(), "parent 1".to_string()],
        "each hook runs exactly once: {lines:?}"
    );
    assert!(vm.heap_peak() > 0, "the drain ran on a real heap");
}
