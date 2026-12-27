//! The scope-roots pins (Phase A1 + A3): a free function, a field
//! initializer and an `async { }` block are each their own body, so their
//! own names resolve where they are written, never in the caller's frame.

use std::cell::RefCell;
use std::rc::Rc;

mod common;

use common::empty;
use rut_driver::Pkg;
use rut_vm::interp::{HostRegistry, Limits, Vm};

/// Compile a bundle and run its `main` returning i32.
fn run_bundle(bundle: rut_driver::Bundle) -> i32 {
    let compiled = rut_driver::Session::builder()
        .bundle(bundle)
        .build()
        .compile()
        .expect("compile");
    assert!(
        compiled.graph.diags.is_empty(),
        "diags: {:?}",
        compiled.graph.diags
    );
    let mut vm = Vm::new_from_compiled(compiled)
        .expect("compiled parts")
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("run")
}

/// compile + run `main` returning i32
fn run_main(src: &str) -> i32 {
    run_bundle(rut_driver::BundleBuilder::module("app", src).build())
}

/// compile one module, returning the compiled parts for program-table
/// assertions.
fn compile_main(src: &str) -> rut_driver::Compiled {
    let compiled = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", src).build())
        .build()
        .compile()
        .expect("compile");
    assert!(
        compiled.graph.diags.is_empty(),
        "diags: {:?}",
        compiled.graph.diags
    );
    compiled
}

/// E3: `f` returns the module const `k`; `g`'s parameter `k` is not in
/// `f`'s scope, so `f() + k` is 100 + 5.
#[test]
fn a_free_fn_does_not_see_its_callers_locals() {
    let src = "const k: i32 = 100;\n\
               function f() -> i32 { return k; }\n\
               function g(k: i32) -> i32 { return f() + k; }\n\
               offer function main() -> i32 { return g(5); }\n";
    assert_eq!(run_main(src), 105);
}

/// E4: `f` from `./util` returns util's module const `k` (100); main's
/// local `k` (7) is not in `f`'s scope.
#[test]
fn a_free_fn_from_another_module_keeps_its_own_names() {
    let base = rut_testkit::Scratch::new("scope-roots");
    let app = base.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(app.join("rut.jsonc"), r#"{"name": "app_main"}"#).unwrap();
    std::fs::write(
        app.join("src/index.rut"),
        "import { f } from \"./util\";\noffer function main() -> i32 {\n    let k = 7;\n    return f() + k;\n}\n",
    )
    .unwrap();
    std::fs::write(
        app.join("src/util.rut"),
        "const k: i32 = 100;\nexport function f() -> i32 { return k; }\n",
    )
    .unwrap();

    let loaded = common::load(&app, &empty()).expect("load_dir");
    assert_eq!(run_bundle(loaded), 107);
}

/// E6: `pick`'s closure writes its captured local `s`; `pick_big` (padded
/// past the old inliner's budget) is the control.
#[test]
fn a_free_fns_closure_keeps_its_captured_writes() {
    let pad: String = (0..25).map(|i| format!("    let p{i} = {i};\n")).collect();
    let src = format!(
        "function pick(flag: bool) -> str {{\n\
         \x20   let s = \"z\";\n\
         \x20   let set = function () -> nil {{ s = \"b\"; }};\n\
         \x20   if (flag) {{ set(); }}\n\
         \x20   return s;\n\
         }}\n\
         function pick_big(flag: bool) -> str {{\n\
         {pad}\
         \x20   let s = \"z\";\n\
         \x20   let set = function () -> nil {{ s = \"b\"; }};\n\
         \x20   if (flag) {{ set(); }}\n\
         \x20   return s;\n\
         }}\n\
         offer function main() -> i32 {{\n\
         \x20   if (pick(true) == \"b\") {{\n\
         \x20       if (pick_big(true) == \"b\") {{ return 1; }}\n\
         \x20   }}\n\
         \x20   return 0;\n\
         }}\n"
    );
    assert_eq!(run_main(&src), 1);
}

/// E1: a field-initializer lambda returns the module const `k` (100);
/// the literal site lives inside `make(k: i32)`, whose parameter is not
/// in the initializer body's scope.
#[test]
fn a_field_initializer_resolves_in_its_structs_module() {
    let src = "const k: i32 = 100;\n\
               struct S { cb: function() -> i32 = function () -> i32 { return k; }; }\n\
               function make(k: i32) -> S { return S { }; }\n\
               offer function main() -> i32 {\n\
                   let s = make(5);\n\
                   let cb = s.cb;\n\
                   return cb();\n\
               }\n";
    assert_eq!(run_main(src), 100);
}

/// A lambda created before a later call reserves its fid at the
/// creation site, so the later callee does not take the earlier id.
#[test]
fn a_lambda_before_a_call_keeps_the_base_fid_order() {
    let compiled = compile_main(
        "function helper(x: i32) -> i32 { return x; }\n\
         offer function main() -> i32 {\n\
             let f = function (x: i32) -> i32 { return x + 1; };\n\
             let y = helper(2);\n\
             return f(y);\n\
         }\n",
    );
    let program = compiled.graph.program.as_ref().expect("program");
    let lambda = program
        .funcs
        .iter()
        .position(|f| f.name().starts_with("lambda@"))
        .expect("the lambda body");
    let helper = program
        .funcs
        .iter()
        .position(|f| f.name() == "helper")
        .expect("the helper body");
    assert!(
        lambda < helper,
        "the lambda's creation-site fid precedes the later call: lambda {lambda}, helper {helper}"
    );
    let mut vm = Vm::new_from_compiled(compiled)
        .expect("compiled parts")
        .build()
        .expect("vm");
    assert_eq!(vm.call::<_, i32>("main", ()).expect("run"), 3);
}

/// E2: one initializer body at every literal site — the sites inside
/// `main` (local `k = 0`) and `make(5)` both answer the module const
/// `k` (100 100), and the program names exactly one `S$init.cb` body.
#[test]
fn a_field_initializer_is_one_body_at_every_literal_site() {
    let src = "const k: i32 = 100;\n\
               struct S { cb: function() -> i32 = function () -> i32 { return k; }; }\n\
               function make(k: i32) -> i32 {\n\
                   let s = S { };\n\
                   let cb = s.cb;\n\
                   return cb();\n\
               }\n\
               offer function main() -> i32 {\n\
                   let k = 0;\n\
                   let s = S { };\n\
                   let cb = s.cb;\n\
                   let first = cb();\n\
                   let second = make(5);\n\
                   if (first == 100) {\n\
                       if (second == 100) { return first * 1000 + second; }\n\
                   }\n\
                   return 0;\n\
               }\n";
    let compiled = compile_main(src);
    {
        let program = compiled.graph.program.as_ref().expect("program");
        let inits = program
            .funcs
            .iter()
            .filter(|f| f.name() == "S$init.cb")
            .count();
        assert_eq!(inits, 1, "one initializer body for both literal sites");
    }
    let mut vm = Vm::new_from_compiled(compiled)
        .expect("compiled parts")
        .build()
        .expect("vm");
    assert_eq!(vm.call::<_, i32>("main", ()).expect("run"), 100100);
}

/// The ink package as its crate carries it (`async_basics.rs`'s harness).
fn ink_pkgs() -> Vec<Pkg> {
    rut_driver::Bundle::parse(rut_ink::ZIP)
        .expect("a package crate's zip is the packer's own bytes")
        .pkgs()
        .to_vec()
}

/// The pkgs as one program.
fn program_of(pkgs: &[Pkg]) -> rut_driver::Bundle {
    pkgs.iter()
        .cloned()
        .fold(rut_driver::Bundle::builder().root("app"), |b, p| b.pkg(p))
        .build()
}

/// Build the ink-hosting VM and its log sink.
fn setup(src: &str) -> (Vm, Rc<RefCell<Vec<String>>>) {
    let mut pkgs: Vec<Pkg> = ink_pkgs();
    pkgs.push(
        rut_driver::Pkg::builder("app", src)
            .manifest(rut_driver::Manifest::lib("app", &["ink"]))
            .build(),
    );
    let expected = program_of(&pkgs).expected_host_fns();
    let compiled = rut_driver::Session::builder()
        .bundle(program_of(&pkgs))
        .build()
        .compile()
        .unwrap();
    assert!(
        compiled.graph.diags.is_empty(),
        "diags: {:?}",
        compiled.graph.diags
    );
    let flat = compiled.graph.program.expect("linked program");
    let sink = Rc::new(RefCell::new(Vec::<String>::new()));
    let sink2 = sink.clone();
    let plan = program_of(&pkgs).host_plan();
    let ctx = plan.context();
    let mut hosts = HostRegistry::new();
    plan.install_engine(&mut hosts);
    for h in rut_ink::pkg(move |m| sink2.borrow_mut().push(m.to_string())).hosts {
        plan.install_pkg(&mut hosts, &ctx, h);
    }
    hosts.verify_against(&expected);
    let limits = Limits {
        fuel: Some(4_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let vm = Vm::builder()
        .program(Rc::new(flat))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm");
    (vm, sink)
}

/// The host loop: drain the ready queue, wake timers by advancing the
/// virtual clock. Capped, so a stalled loop fails instead of hanging.
fn run_loop(vm: &mut Vm, cap: usize) {
    for _ in 0..cap {
        vm.run_ready().expect("run_ready");
        match vm.next_deadline() {
            Some(d) => vm.set_now(d),
            None => {
                if vm.pending_tasks() == 0 {
                    return;
                }
            }
        }
    }
    panic!(
        "the driving loop stalled: {} task(s) pending",
        vm.pending_tasks()
    );
}

/// A reassigned ref binding read only inside a top-level async block is
/// not promoted: the block snapshots the value, it does not share a cell.
#[test]
fn a_top_level_async_block_does_not_promote_the_parents_binding() {
    let compiled = compile_main(
        "struct Box2 { public n: i32; }\n\
         offer function main() -> i32 {\n\
             let b = Box2 { n: 1 };\n\
             b = Box2 { n: 2 };\n\
             let f = async { return b.n; };\n\
             let _ = f;\n\
             return b.n;\n\
         }\n",
    );
    let program = compiled.graph.program.as_ref().expect("program");
    assert!(
        !program
            .types
            .rows
            .iter()
            .any(|r| r.name.text.starts_with("#cell@")),
        "no cell row: a top-level async read does not promote: {:?}",
        program
            .types
            .rows
            .iter()
            .map(|r| r.name.text.as_ref())
            .collect::<Vec<_>>()
    );
}

/// The first destructured `for..of` binder follows the old pre-pass law:
/// assigned and referenced in the loop body, so a ref binding promotes.
#[test]
fn a_destructured_for_of_first_binder_promotes_when_read_in_its_body() {
    let compiled = compile_main(
        "offer function main() -> i32 {\n\
             let m = map<str, i32>{ \"a\": 1 };\n\
             for (const (k, v) of m) {\n\
                 if (k == \"a\") { return v; }\n\
             }\n\
             return 0;\n\
         }\n",
    );
    let program = compiled.graph.program.as_ref().expect("program");
    let cells: Vec<&str> = program
        .types
        .rows
        .iter()
        .filter(|r| r.name.text.starts_with("#cell@"))
        .map(|r| r.name.text.as_ref())
        .collect();
    assert!(
        cells.iter().any(|n| n.starts_with("#cell@k@")),
        "the first destructured binder is promoted: {cells:?}"
    );
    assert!(
        !cells.iter().any(|n| n.starts_with("#cell@v@")),
        "the second destructured binder is not: {cells:?}"
    );
}

/// A lambda parameter promotes under the same cell law as a root
/// function's parameter: a nested closure's write lands in the shared
/// cell and the lambda reads it back after the call.
#[test]
fn a_lambda_parameter_promotes_like_a_root_parameter() {
    let n = run_main(
        "struct Box2 { public n: i32; }\n\
         offer function main() -> i32 {\n\
             let f = function (p: Box2) -> i32 {\n\
                 let g = function () -> nil { p = Box2 { n: 9 }; };\n\
                 g();\n\
                 return p.n;\n\
             };\n\
             return f(Box2 { n: 1 });\n\
         }\n",
    );
    assert_eq!(n, 9, "the nested closure's mutation reaches the parameter");
}

/// E5: an `async { }` block's own capture law promotes its block-local
/// binding — the closure's reassign lands in the shared cell, so the
/// block reads 5 after the call.
#[test]
fn an_async_block_promotes_its_own_captured_bindings() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future } from "builtin";

offer function main() -> nil {
    let log = create_logger("t");
    let f = async {
        let r = "1";
        let set = function () -> nil { r = "5"; };
        set();
        logger_log(log, 2, f"r={r}");
    };
    launch_future(f);
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    run_loop(&mut vm, 100);
    assert_eq!(*sink.borrow(), vec!["r=5"]);
}
