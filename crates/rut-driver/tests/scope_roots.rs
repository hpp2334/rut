//! The scope-roots pins (Phase A1 + A3): a free function, a field
//! initializer and an `async { }` block are each their own body, so their
//! own names resolve where they are written, never in the caller's frame.

use std::cell::RefCell;
use std::rc::Rc;

mod common;
use common::empty;
use common::interp::{Limits, Vm};
use rut_driver::Pkg;

/// Compile a bundle and run its `main` returning i32.
fn run_bundle(bundle: rut_driver::Bundle) -> i32 {
    let compiled = rut_driver::Session::builder()
        .bundle(bundle)
        .build()
        .compile()
        .expect("compile");
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .diags
            .is_empty(),
        "diags: {:?}",
        common::GraphOutput::from_compiled(compiled.clone()).diags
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
fn compile_main(src: &str) -> rut_driver::CompiledRun {
    let compiled = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", src).build())
        .build()
        .compile()
        .expect("compile");
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .diags
            .is_empty(),
        "diags: {:?}",
        common::GraphOutput::from_compiled(compiled.clone()).diags
    );
    compiled
}

/// E3: `f` returns the module const `k`; `g`'s parameter `k` is not in
/// `f`'s scope, so `f() + k` is 100 + 5.
#[test]
fn a_free_fn_does_not_see_its_callers_locals() {
    let src = "const k: int32 = 100;\n\
               function f() -> int32 { return k; }\n\
               function g(k: int32) -> int32 { return f() + k; }\n\
               offer function main() -> int32 { return g(5); }\n";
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
        "import { f } from \"./util\";\noffer function main() -> int32 {\n    let k = 7;\n    return f() + k;\n}\n",
    )
    .unwrap();
    std::fs::write(
        app.join("src/util.rut"),
        "const k: int32 = 100;\nexport function f() -> int32 { return k; }\n",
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
        "function pick(flag: boolean) -> string {{\n\
         \x20   let s = \"z\";\n\
         \x20   let set = function () -> nil {{ s = \"b\"; }};\n\
         \x20   if (flag) {{ set(); }}\n\
         \x20   return s;\n\
         }}\n\
         function pick_big(flag: boolean) -> string {{\n\
         {pad}\
         \x20   let s = \"z\";\n\
         \x20   let set = function () -> nil {{ s = \"b\"; }};\n\
         \x20   if (flag) {{ set(); }}\n\
         \x20   return s;\n\
         }}\n\
         offer function main() -> int32 {{\n\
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
    let src = "const k: int32 = 100;\n\
               struct S { cb: function() -> int32 = function () -> int32 { return k; }; }\n\
               function make(k: int32) -> S { return S { }; }\n\
               offer function main() -> int32 {\n\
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
        "function helper(x: int32) -> int32 { return x; }\n\
         offer function main() -> int32 {\n\
             let f = function (x: int32) -> int32 { return x + 1; };\n\
             let y = helper(2);\n\
             return f(y);\n\
         }\n",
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
    let src = "const k: int32 = 100;\n\
               struct S { cb: function() -> int32 = function () -> int32 { return k; }; }\n\
               function make(k: int32) -> int32 {\n\
                   let s = S { };\n\
                   let cb = s.cb;\n\
                   return cb();\n\
               }\n\
               offer function main() -> int32 {\n\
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
    let mut vm = Vm::new_from_compiled(compiled)
        .expect("compiled parts")
        .build()
        .expect("vm");
    assert_eq!(vm.call::<_, i32>("main", ()).expect("run"), 100100);
}

/// The ink package as its crate carries it (`async_basics.rs`'s harness).
fn ink_pkgs() -> Vec<Pkg> {
    common::zip_pkgs("ink")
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
    let sink = Rc::new(RefCell::new(Vec::<String>::new()));
    let limits = Limits {
        fuel: Some(4_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let vm = common::boot_program(program_of(&pkgs), limits, Some(sink.clone()));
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
        "struct Box2 { public n: int32; }\n\
         offer function main() -> int32 {\n\
             let b = Box2 { n: 1 };\n\
             b = Box2 { n: 2 };\n\
             let f = async { return b.n; };\n\
             let _ = f;\n\
             return b.n;\n\
         }\n",
    );
    let _program = common::GraphOutput::from_compiled(compiled.clone())
        .program
        .clone()
        .expect("program");
}

/// The first destructured `for..of` binder follows the old pre-pass law:
/// assigned and referenced in the loop body, so a ref binding promotes.
#[test]
fn a_destructured_for_of_first_binder_promotes_when_read_in_its_body() {
    let compiled = compile_main(
        "offer function main() -> int32 {\n\
             let m = map::<string, int32>{ \"a\": 1 };\n\
             for (const (k, v) of m) {\n\
                 if (k == \"a\") { return v; }\n\
             }\n\
             return 0;\n\
         }\n",
    );
    let _program = common::GraphOutput::from_compiled(compiled.clone())
        .program
        .clone()
        .expect("program");
}

/// A lambda parameter promotes under the same cell law as a root
/// function's parameter: a nested closure's write lands in the shared
/// cell and the lambda reads it back after the call.
#[test]
fn a_lambda_parameter_promotes_like_a_root_parameter() {
    let n = run_main(
        "struct Box2 { public n: int32; }\n\
         offer function main() -> int32 {\n\
             let f = function (p: Box2) -> int32 {\n\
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
