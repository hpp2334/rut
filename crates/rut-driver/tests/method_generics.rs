//! Method-call generic args validate (the `ExprRef::Method` lane): the
//! site's explicit list answers to the RESOLVED method's declared
//! binders — more args than binders is the arity error (the house
//! text, at the list's own span: first spelled arg through last), and
//! every spelled arg resolves as a TYPE through the same lanes an
//! `x: T` slot rides (the unknown-name family, at the arg's own
//! span). The under-spelled call keeps its inference, the bare call
//! on a non-generic method stays silent, and the named regression —
//! `log.warn::<T>("hi")` on the tree ink pkg's non-generic `Logger`
//! method — used to run clean through the foreign-struct lane.

mod common;
use common as rut_vm;
use rut_driver::Diag;
use rut_vm::interp::{HostRegistry, Limits, Vm};

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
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

/// The app compiled over the crate's ink pkg: diags only — the arity
/// refusal needs no host.
fn ink_diags(app_src: &str) -> Vec<Diag> {
    let mounted = rut_driver::Bundle::parse(&rut_testkit::package_zip("ink"))
        .expect("the ink package zip parses");
    let program = mounted
        .pkgs()
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p));
    let program = program
        .pkg(
            rut_driver::Pkg::builder("app", app_src)
                .manifest(rut_driver::Manifest::lib("app", &["ink"]))
                .build(),
        )
        .root("app");
    match rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
    {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()).diags,
        Err(e) => vec![common::test_diag(e.message)],
    }
}

/// compile + run: the offer function hands an i32 back through the typed
/// host boundary (the return-value pin).
fn run_returns(src: &str) -> Result<i32, String> {
    let out = compile(src);
    if !out.diags.is_empty() {
        return Err(out
            .diags
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
            .join("; "));
    }
    let prog = out.program.expect("linked program");
    let limits = Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
    };
    let mut vm = Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(HostRegistry::new())
        .build()
        .map_err(|e| format!("{e:?}"))?;
    vm.call::<_, i32>("main", ()).map_err(|e| format!("{e:?}"))
}

/// `recv.meth::<T>(..)` on a non-generic LOCAL method: the arity error,
/// exact house text, one diagnostic, at the generic-list span (the
/// spelled arg node's own span).
#[test]
fn non_generic_method_type_args_are_the_arity_error() {
    let src = "struct Box2 {\n               \x20   v: int32 = 0;\n               \n\n               \x20   function bump(self) -> int32 { return self.v; }\n               }\n               offer function main() -> int32 {\n               \x20   let b = Box2 {};\n               \x20   return b.bump::<int64>();\n               }\n";
    let ds = compile(src).diags;
    assert_eq!(ds.len(), 1, "one diagnostic, not a cascade: {ds:?}");
    assert_eq!(
        ds[0].message, "`bump` takes 0 type argument(s), 1 given",
        "{ds:?}"
    );
    // the list's own span: the spelled arg (`i64` inside `b.bump::<i64>()`)
    let lo = src.find("bump::<int64>").expect("spelled list") as u32 + 7;
    assert_eq!((ds[0].start, ds[0].end), (lo, lo + 3), "{ds:?}");
}

/// THE NAMED REGRESSION (the foreign-struct lane): `log.warn::<T>("hi")`
/// on the tree ink pkg's non-generic `Logger::warn` used to run clean
/// — the site's list rode along silently and the program printed. It
/// is the arity error now, same house text, at the list's own span.
#[test]
fn foreign_method_type_args_are_the_arity_error() {
    let src = "import { Logger } from \"ink\";\n\
               \n\
               offer function main() {\n\
               \x20   let log = Logger::new(\"app\");\n\
               \x20   log.warn::<T>(\"hi\");\n\
               }\n";
    let ds = ink_diags(src);
    assert_eq!(ds.len(), 1, "one diagnostic, not a cascade: {ds:?}");
    assert_eq!(
        ds[0].message, "`warn` takes 0 type argument(s), 1 given",
        "{ds:?}"
    );
    let lo = src.find("warn::<T>").expect("spelled list") as u32 + 7;
    assert_eq!((ds[0].start, ds[0].end), (lo, lo + 1), "{ds:?}");
}

/// A genuinely generic method called with an unresolvable arg: the
/// resolution error — the unknown-name family — at the ARG's own
/// span (the same lanes an `x: T` slot rides).
#[test]
fn unknown_type_argument_errs_at_the_arg_span() {
    let src = "struct Ctx2 {\n               \x20   n: int32 = 0;\n               \n\n               \x20   function get<T, A>(self, a: A) -> int32 { let _ = a; return self.n; }\n               }\n               offer function main() -> int32 {\n               \x20   let c = Ctx2 {};\n               \x20   return c.get::<Bogus>(1);\n               }\n";
    let ds = compile(src).diags;
    assert_eq!(ds.len(), 1, "one diagnostic, not a cascade: {ds:?}");
    assert_eq!(ds[0].message, "unknown type `Bogus`", "{ds:?}");
    let lo = src.find("get::<Bogus>").expect("spelled arg") as u32 + 6;
    assert_eq!((ds[0].start, ds[0].end), (lo, lo + 5), "{ds:?}");
}

/// The LEGAL shapes stay legal and run: the exact spelling on a
/// generic method, the under-spelled call riding inference, and the
/// bare call on a non-generic method (zero args on zero params,
/// silent) — one program, one return-value pin.
#[test]
fn legal_spelled_inferred_and_bare_calls_compile_and_run() {
    let v = run_returns(
        "struct Store2 {\n         \x20   n: int32 = 7;\n         \n\n         \x20   function get<T>(self, a: T) -> int32 { let _ = a; return self.n; }\n         \x20   function one(self) -> int32 { return 1; }\n         }\n         offer function main() -> int32 {\n         \x20   let s = Store2 { n: 7 };\n         \x20   let exact = s.get::<uint32>(1);\n         \x20   let inferred = s.get(\"two\");\n         \x20   let bare = s.one();\n         \x20   return exact + inferred + bare;\n         }\n",
    )
    .expect("runs");
    assert_eq!(v, 15, "7 + 7 + 1 — every legal shape answered");
}
