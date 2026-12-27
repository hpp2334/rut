//! Phase 2's public-driver pins: eight fixtures compile and run
//! through the typed IR's compiler (binary, method call, lambda
//! capture, for-of, when, f-string, a generic body with open dispatch
//! and `postfix e!` / Assert).

use std::rc::Rc;

fn compiled(spec: &str, src: &str) -> rut_compiler::GraphOutput {
    rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module(spec, src).build())
        .build()
        .compile()
        .map(|c| c.graph)
        .unwrap_or_else(|e| rut_compiler::GraphOutput {
            diags: vec![rut_ast::lexer::diag::Diag::new(
                rut_ast::lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        })
}

fn run_main(src: &str) -> i32 {
    let out = compiled("app_main", src);
    assert!(
        out.diags.is_empty(),
        "{}",
        out.diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let prog = out.program.expect("linked program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm")
        .call::<_, i32>("main", ())
        .expect("run")
}

#[test]
fn binary() {
    assert_eq!(
        run_main("offer function main() -> i32 { let x = 6; return x * 7; }"),
        42
    );
}

#[test]
fn method_call() {
    let v = run_main(
        "struct S { public n: i32; public function add(self, x: i32) -> i32 { return self.n + x; } }\n\
         offer function main() -> i32 { let s = S { n: 40 }; return s.add(2); }",
    );
    assert_eq!(v, 42);
}

#[test]
fn lambda_capture_ancestor_refs() {
    let v = run_main(
        "offer function main() -> i32 {\n\
             let x = 40;\n\
             let f = function () -> i32 { return x + 2; };\n\
             return f();\n\
         }",
    );
    assert_eq!(v, 42);
}

#[test]
fn for_of() {
    let v = run_main(
        "offer function main() -> i32 {\n\
             let acc = 0;\n\
             for (let x of [10, 12, 20]) { acc += x; }\n\
             return acc;\n\
         }",
    );
    assert_eq!(v, 42);
}

#[test]
fn when() {
    let v = run_main(
        "offer function main() -> i32 {\n\
             let x = 2;\n\
             let y = when (x) { 1 -> 10, 2 -> 42, else -> 0 };\n\
             return y;\n\
         }",
    );
    assert_eq!(v, 42);
}

#[test]
fn f_string() {
    let v = run_main(
        "offer function main() -> i32 {\n\
             let n = 42;\n\
             let s = f\"{n}\";\n\
             return s.len();\n\
         }",
    );
    assert_eq!(v, 2);
}

#[test]
fn generic_body_with_open_dispatch() {
    let v = run_main(
        "interface Has { function get(self) -> i32; }\n\
         struct Box implement Has { public v: i32; public function get(self) -> i32 { return self.v; } }\n\
         function read<B requires Has>(b: B) -> i32 { return b.get(); }\n\
         offer function main() -> i32 { let b = Box { v: 42 }; return read<Box>(b); }",
    );
    assert_eq!(v, 42);
}

#[test]
fn postfix_assert() {
    let v = run_main("offer function main() -> i32 { let x: ?i32 = 42; return x!; }");
    assert_eq!(v, 42);
}
