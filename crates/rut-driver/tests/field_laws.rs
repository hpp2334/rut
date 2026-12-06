//! The record-literal field laws: every field is covered — spelled in
//! the literal or covered by the field's declared initializer — and no
//! field is spelled twice. Omitted-without-initializer and duplicates
//! diagnose; the zero-fill of yesteryear is gone.
//!
//! The const field law rides the same file: a field spelled `const`
//! is not reassignable after construction — the DIRECT write lane
//! refuses (plain `=` and compound `op=` alike), construction and
//! writes THROUGH the field stay legal, and the gate is absolute
//! (own module, foreign package, generic instantiation).

use rut_ast::parser::Mode;
use rut_ast::Vis;
use rut_driver::mods::ModSource;
use rut_driver::Pkg;

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compile(src: &str) -> rut_driver::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src, Mode::Impl).build())
        .build()
        .compile()
    {
        Ok(c) => c.graph,
        Err(e) => rut_driver::GraphOutput {
            diags: vec![rut_lexer::diag::Diag::new(
                rut_lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

fn diags_of(src: &str) -> Vec<String> {
    compile(src).diags.iter().map(|d| d.msg.clone()).collect()
}

fn one_diag(src: &str) -> String {
    let d = diags_of(src);
    assert_eq!(d.len(), 1, "expected exactly one diagnostic, got {d:?}");
    d[0].clone()
}

/// Compile, flatten, verify, and run a single-module
/// `main` returning i32.
fn run_main(src: &str) -> i32 {
    let out = compile(src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = rut_core::link::flatten(out.program.expect("program"));
    rut_vm::verify::verify(&prog).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("run")
}

// ---- the every-field-covered law -------------------------------------

#[test]
fn omitted_field_without_an_initializer_diagnoses() {
    // `P { a: 1 }` for `{ a: i32, b: str }`: `b` takes no silent zero
    // value — the literal must cover it or the field must declare an
    // initializer
    let msg = one_diag(
        "struct P { pub a: i32; pub b: str; }\n         entry fn main() -> i32 {\n             let p = P { a: 1 };\n             return p.a;\n         }\n",
    );
    assert!(
        msg.contains("missing field `b` in the `P` literal (the every-field-covered law)"),
        "got: {msg}"
    );
}

#[test]
fn missing_struct_literal_field_names_the_field_and_type() {
    // the same law on the struct instance literal: the diag names the
    // uncovered
    // field and the literal's type
    let msg = one_diag(
        "struct Tagged { x: i32; tag: str; }\n\
         entry fn main() -> i32 {\n\
             let t = Tagged { x: 1 };\n\
             return t.x;\n\
         }\n",
    );
    assert!(
        msg.contains("missing field `tag` in the `Tagged` literal"),
        "got: {msg}"
    );
}

#[test]
fn omitted_field_with_a_declared_initializer_takes_it() {
    // the legal omission: the field's initializer covers it — `p.b`
    // observes `"hi"`, not the zero string
    let n = run_main(
        "struct P { pub a: i32; pub b: str = \"hi\"; }\n         entry fn main() -> i32 {\n             let p = P { a: 1 };\n             if (p.b == \"hi\") { return p.a + 10; }\n             return -1;\n         }\n",
    );
    assert_eq!(n, 11);
}

#[test]
fn struct_literal_omission_takes_the_declared_initializer() {
    // the struct instance literal answers to the same law: every field
    // declared an initializer, so the empty spelling is legal — and
    // the initializer's value is what runs
    let n = run_main(
        "struct C { n: i32 = 42; }\n\
         entry fn main() -> i32 {\n\
             let c = C { };\n\
             return c.n;\n\
         }\n",
    );
    assert_eq!(n, 42);
}

// ---- the duplicate-field law ------------------------------------------

#[test]
fn duplicate_record_literal_field_diagnoses() {
    // last-wins is gone: the second spelling of a field is a duplicate
    let msg = one_diag(
        "struct P { pub a: i32; }\n         entry fn main() -> i32 {\n             let p = P { a: 1, a: 2 };\n             return p.a;\n         }\n",
    );
    assert!(
        msg.contains("duplicate field `a` in the `P` literal"),
        "got: {msg}"
    );
}

#[test]
fn duplicate_struct_literal_field_diagnoses() {
    // one record path: the struct literal refuses the
    // second spelling too
    let msg = one_diag(
        "struct Dup { a: i32; }\n\
         entry fn main() -> i32 {\n\
             let d = Dup { a: 1, a: 2 };\n\
             return d.a;\n\
         }\n",
    );
    assert!(
        msg.contains("duplicate field `a` in the `Dup` literal"),
        "got: {msg}"
    );
}

// ---- the const field law: one write gate -------------------------------

/// Two-package shape (`record_literals.rs`'s helpers): `pkgs` linked
/// with lib manifests, `entry` compiled; the diag strings come back.
fn modpkg(spec: &str, root: &str, mods: Vec<(&str, Vis, &str)>) -> Pkg {
    Pkg::builder(spec, root, Mode::Impl)
        .children(
            mods.into_iter()
                .map(|(p, v, t)| {
                    (
                        p.to_string(),
                        ModSource {
                            path: p.to_string(),
                            vis: v,
                            text: t.to_string(),
                            file: format!("{p}/mod.rut"),
                        },
                    )
                })
                .collect(),
        )
        .build()
}

fn pkg_diags(pkgs: &[Pkg], entry: &str) -> Vec<String> {
    let mut program = rut_driver::Bundle::builder();
    for p in pkgs {
        let heads: Vec<&str> = pkgs
            .iter()
            .map(|q| q.name())
            .filter(|s| *s != p.name())
            .collect();
        program = program.pkg(
            p.clone()
                .with_manifest(rut_driver::Manifest::lib(p.name(), &heads)),
        );
    }
    rut_driver::Session::builder()
        .bundle(program.build())
        .entrypoint(entry)
        .build()
        .compile()
        .expect("compile carries the diags")
        .graph
        .diags
        .into_iter()
        .map(|d| d.msg)
        .collect()
}

const MSG: &str = "a `const` field is not reassignable";

/// The itch itself: a compound assign on a const field refuses, with
/// the binding law's message naming the owner type and field.
#[test]
fn const_field_compound_assign_refuses() {
    let msg = one_diag(
        "struct Counter { pub const step: i32 = 1; pub hits: i32 = 0;\n\
         \x20   pub fn bump(self) -> Self { self.step += 1; return self; } }\n\
         entry fn main() -> i32 { return 0; }\n",
    );
    assert!(
        msg.contains(&format!("cannot reassign `Counter.step` — {MSG}")),
        "got: {msg}"
    );
}

/// The direct write lane refuses inside a method AND at an outside
/// site — the gate is absolute, inside and outside.
#[test]
fn const_field_direct_assign_refuses() {
    let msg = one_diag(
        "struct Counter { pub const step: i32 = 1; pub hits: i32 = 0;\n\
         \x20   pub fn bump(self) -> Self { self.step = 5; return self; } }\n\
         entry fn main() -> i32 { return 0; }\n",
    );
    assert!(
        msg.contains(&format!("cannot reassign `Counter.step` — {MSG}")),
        "got: {msg}"
    );
    let msg = one_diag(
        "struct Counter { pub const step: i32 = 1; pub hits: i32 = 0; }\n\
         entry fn main() -> i32 {\n\
         \x20   let c = Counter { };\n\
         \x20   c.step = 5;\n\
         \x20   return c.step;\n\
         }\n",
    );
    assert!(
        msg.contains(&format!("cannot reassign `Counter.step` — {MSG}")),
        "got: {msg}"
    );
}

/// Construction is the one writer: the Usage `Counter` example —
/// `Counter { }` with declared initializers, an ordinary field's
/// outside write, and the method's write of the MUTABLE field — all
/// stay legal.
#[test]
fn const_field_construction_stays_legal() {
    let n = run_main(
        "struct Counter { pub const step: i32 = 1; pub hits: i32 = 0;\n\
         \x20   pub fn bump(self) -> Self { self.hits += self.step; return self; } }\n\
         entry fn main() -> i32 {\n\
         \x20   let c = Counter { };\n\
         \x20   c.hits = 10;\n\
         \x20   return c.bump().hits;\n\
         }\n",
    );
    assert_eq!(n, 11);
}

/// Writes THROUGH a const field stay legal: `push` on the array a
/// const field holds, and an index write through one — the refusal is
/// the reassign of the FIELD, never a write inside its payload.
#[test]
fn const_field_write_through_stays_legal() {
    let n = run_main(
        "struct Log { pub const lines: [str];\n\
         \x20   pub fn add(self, s: str) -> Self { self.lines.push(s); return self; } }\n\
         struct Cells { pub const xs: [i32]; }\n\
         entry fn main() -> i32 {\n\
         \x20   let log = Log { lines: [] };\n\
         \x20   let log = log.add(\"a\").add(\"b\");\n\
         \x20   let cells = Cells { xs: [1, 2] };\n\
         \x20   cells.xs[0] = 9;\n\
         \x20   return log.lines.len() * 10 + cells.xs[0];\n\
         }\n",
    );
    assert_eq!(n, 29);
}

/// A const field on the READ side of a compound assign is an ordinary
/// read: `self.hits += self.step` runs.
#[test]
fn const_field_read_is_ordinary() {
    let n = run_main(
        "struct Counter { pub const step: i32 = 7; pub hits: i32 = 0;\n\
         \x20   pub fn bump(self) -> Self { self.hits += self.step; return self; } }\n\
         entry fn main() -> i32 {\n\
         \x20   let c = Counter { };\n\
         \x20   return c.bump().hits;\n\
         }\n",
    );
    assert_eq!(n, 7);
}

/// The carried half, end-to-end (wire byte included): a foreign
/// package's const field refuses a local write with the same message.
#[test]
fn const_field_foreign_package_refuses() {
    let dep = modpkg(
        "dep",
        "pub mod a;\n",
        vec![("a", Vis::Pub, "pub struct C { pub const x: i32; }\n")],
    );
    let app = modpkg(
        "app",
        "use dep::a::{ C };\nentry fn main() -> i32 {\n    let c = C { x: 1 };\n    c.x = 2;\n    return c.x;\n}\n",
        vec![],
    );
    let ds = pkg_diags(&[dep, app], "app");
    assert!(
        ds.iter()
            .any(|d| d.contains("cannot reassign `C.x` — ") && d.contains(MSG)),
        "got: {ds:?}"
    );
}

/// The generic instantiation's row carries the stamp: the write at the
/// instantiation refuses with the same message.
#[test]
fn const_field_generic_instantiation_refuses() {
    let msg = one_diag(
        "struct Box<T> { const inner: T; }\n\
         entry fn main() -> i32 {\n\
         \x20   let b: Box<i32> = Box { inner: 1 };\n\
         \x20   b.inner = 2;\n\
         \x20   return b.inner;\n\
         }\n",
    );
    assert!(
        msg.contains("`Box<i32>.inner` — ") && msg.contains(MSG),
        "got: {msg}"
    );
}
