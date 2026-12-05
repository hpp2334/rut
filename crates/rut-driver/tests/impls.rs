//! Body members and DECLARED interface conformance: the member-home
//! grammar (fields first, then methods), the head's `impl` clause
//! proved once at the type (missing member, signature differs), and the
//! two dispatch rules — static bind when the call site names exactly one
//! concrete origin, vtable when origins merge. Primitives carry no
//! members: capability on a value type is manufactured by a spelled
//! wrapper (a one-field struct) whose own body carries the members.

use rut_ast::parser::Mode;

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compiled(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src, Mode::Impl).build())
            .build()
            .compile(),
    )
}

fn graph_of(c: Result<rut_driver::Compiled, rut_driver::RunError>) -> rut_driver::GraphOutput {
    match c {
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

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic. These tests
/// exercise impl semantics, not use discipline.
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

/// One world: `root` plus its declared deps, each dep a source pkg —
/// the root's manifest names the heads it uses (the nameability law)
/// and the graph builds each dep's surface from its source, linking
/// internally.
fn world(root: &str, src: &str, deps: &[(&str, &str)]) -> rut_driver::GraphOutput {
    let names: Vec<&str> = deps.iter().map(|(n, _)| *n).collect();
    let mut program = rut_driver::BundleBuilder::module(root, src, Mode::Impl)
        .manifest(rut_driver::Manifest::lib(root, &names));
    for (name, dep_src) in deps {
        program = program.pkg(rut_driver::Pkg::builder(name, dep_src, Mode::Impl).build());
    }
    graph_of(
        rut_driver::Session::builder()
            .bundle(program.build())
            .build()
            .compile(),
    )
}

/// [`compile`] through the run chain's own door — the Compiled, whose
/// `ir_dump` is the IR sites' read (the record's own door, not a reach
/// into `graph.program`).
fn compiled_module(src: &str) -> rut_driver::Compiled {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src, Mode::Impl).build())
        .build()
        .compile()
    {
        Ok(c) => c,
        // these are bare single-module bodies over the auto core: a
        // chain refusal is a suite bug, never a test expectation
        Err(e) => panic!("a bare single-module world composes: {}", e.msg),
    }
}

fn diags_of(src: &str) -> Vec<String> {
    compile(src).diags.iter().map(|d| d.msg.clone()).collect()
}

// The old nominal laws — `impl I for T` coverage/extra-member checks
// and the duplicate (trait, type) pair error — died with the trait
// registry. Conformance is now the head's declared `impl` list, proved
// once at the type (`conformance_is_declared`,
// `declaration_names_the_missing_member`, `signature_differs_at_the_declaration`
// below and in cross_traits.rs), and the duplicate body-member check
// (`duplicate_body_member_diagnoses`) stays.

#[test]
fn duplicate_body_member_diagnoses() {
    // two members spelling the same name in one body: the second is a
    // duplicate-method error (the one-body duplicate check)
    let ds = diags_of(
        "struct S { pub x: i32 ;\n pub fn m(self) -> i32 { return 1; } \n pub fn m(self) -> i32 { return 2; } }\n                           entry fn main() -> i32 { return 0; }\n",
    );
    assert!(
        ds.iter().any(|d| d.contains("duplicate method `m` on `S`")),
        "duplicate member must diagnose: {ds:?}"
    );
}

#[test]
fn conformance_is_declared() {
    // S names I on its head — the widening compiles, dispatches, and the
    // probe folds true. The SAME source without the clause refuses with
    // the head fix (no shape-only admission survives).
    let with = "interface I { fn m(self) -> i32; }\n         struct S impl I { x: i32 ;\n pub fn m(self) -> i32 { return self.x; } }\n                  entry fn main() -> i32 {\n             let s = S { x: 1 };\n             let i: I = s;\n             return i.m();\n         }\n";
    let out = compile(with);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let out = compile(&with.replace("struct S impl I", "struct S"));
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("add `impl I` to `S`'s head")),
        "{:?}",
        out.diags
    );
}

#[test]
fn declaration_names_the_missing_member() {
    // S names I but has no member `m` — the declaration proof names the
    // type, the interface, and the member
    let ds = diags_of(
        "interface I { fn m(self) -> i32; }\n\
         struct S impl I { x: i32 }\n\
         entry fn main() -> i32 {\n\
             let s = S { x: 1 };\n\
             let i: I = s;\n\
             return i.m();\n\
         }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("`S` implements `I` but has no member `m`")),
        "the declaration must name the missing member: {ds:?}"
    );
}

#[test]
fn signature_differs_at_the_declaration() {
    // the member is there but shaped differently (an extra parameter) —
    // the declaration proof reports it at the head.
    let ds = diags_of(
        "interface I { fn m(self) -> nil; }\n         struct S impl I { x: i32 ;\n pub fn m(self, v: i32) -> nil { } }\n                  entry fn main() -> i32 {\n             let s = S { x: 1 };\n             let i: I = s;\n             return 0;\n         }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("`S` implements `I`") && d.contains("signature differs")),
        "signature mismatch must diagnose at the declaration: {ds:?}"
    );
}

#[test]
fn empty_interface_needs_the_clause() {
    // an empty interface is a MARKER: a type opts in by naming it on its
    // head, and a type without the clause refuses.
    let with = "interface Mark { }\n\
         struct S impl Mark { x: i32 }\n\
         entry fn main() -> i32 {\n\
             let s = S { x: 1 };\n\
             let m: Mark = s;\n\
             return 0;\n\
         }\n";
    let out = compile(with);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let out = compile(&with.replace("struct S impl Mark", "struct S"));
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("add `impl Mark` to `S`'s head")),
        "{:?}",
        out.diags
    );
}

#[test]
fn static_dispatch_when_the_origin_is_single() {
    // `w` is interface-typed with ONE concrete origin — the call binds
    // statically to the member (no vtable hop)
    let out = compiled_module(
        "interface Get { fn get(self) -> i32; }\n         struct B impl Get { v: i32 ;\n\n             pub fn new(v: i32) -> Self { return Self { v: v }; }\n             pub fn get(self) -> i32 { return self.v; }\n         }\n                  entry fn main() -> i32 {\n             let b = B::new(7);\n             let w: Get = b;\n             return w.get();\n         }\n",
    );
    assert!(out.graph.diags.is_empty(), "{:?}", out.graph.diags);
    let ir = out.ir_dump();
    assert!(
        !ir.contains("calli"),
        "single origin must bind statically:\n{ir}"
    );
}

#[test]
fn vtable_dispatch_when_origins_merge() {
    // branch-merged origins: the compiler cannot name one concrete
    // receiver, so the call consults the descriptor (CallI)
    let out = compiled_module(
        "interface Get { fn get(self) -> i32; }\n         struct A impl Get { v: i32 ;\n pub fn get(self) -> i32 { return self.v; } }\n         struct B impl Get { v: i32 ;\n pub fn get(self) -> i32 { return self.v; } }\n                           fn pick(k: bool) -> Get {\n             if (k) { return A { v: 1 }; }\n             return B { v: 2 };\n         }\n         entry fn main() -> i32 {\n             let g: Get = pick(true);\n             return g.get();\n         }\n",
    );
    assert!(out.graph.diags.is_empty(), "{:?}", out.graph.diags);
    let ir = out.ir_dump();
    assert!(
        ir.contains("calli"),
        "merged origins must go through the vtable:\n{ir}"
    );
}

#[test]
fn for_of_without_a_member_names_the_missing_contract() {
    let ds = diags_of(
        "struct Count { n: i32 ;\n fn new() -> Self { return Self { n: 0 }; } }\n                  entry fn main() -> i32 {\n             let c = Count::new();\n             for (let v of c) { }\n             return 0;\n         }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("`for (let .. of ..)` needs a sequence")
                && d.contains("`Count` is not one")
                && d.contains("marks no `[iterable]` member")),
        "missing iterable member must diagnose: {ds:?}"
    );
}

#[test]
fn self_spells_the_declaring_type() {
    // `-> Self` inside an impl block resolves to the target type
    let out = compile(
        "struct P { pub x: i32 ;\n\n             fn new(x: i32) -> Self { return Self { x: x }; }\n             fn bump(self) -> Self { return P { x: self.x + 1 }; }\n         }\n                  entry fn main() -> i32 {\n             let p = P::new(1);\n             let q = p.bump();\n             return q.x;\n         }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}

#[test]
fn reassignment_invalidates_a_stale_origin() {
    // `w` starts as A (single origin → static bind) but is re-assigned to
    // B. The compiler must re-derive the origin at the assignment: the
    // later call must dispatch as B — statically re-bound to B's member
    // (still a single known origin) or through the vtable — never run
    // A's member on a B (a mis-analysis must not be able
    // to produce a wrong call). Runtime-checked in rut-cli's e2e
    // (`reassigned_trait_binding_dispatches_as_the_new_type`).
    let out = compiled_module(
        "interface Get { fn get(self) -> i32; }\n         struct A impl Get { v: i32 ;\n pub fn get(self) -> i32 { return 10; } }\n         struct B impl Get { v: i32 ;\n pub fn get(self) -> i32 { return 20; } }\n                           entry fn main() -> i32 {\n             let w: Get = A { v: 1 };\n             w = B { v: 2 };\n             return w.get();\n         }\n",
    );
    assert!(out.graph.diags.is_empty(), "{:?}", out.graph.diags);
    // whatever call form the origin analysis chose, A's member body must
    // not be the statically bound callee (its id would be `callm f0`,
    // the first compiled fn here)
    let ir = out.ir_dump();
    assert!(
        !ir.contains("callm f0"),
        "A's member must not be the static callee after reassignment:\n{ir}"
    );
}

// ---- primitive capability is wrapper-manufactured --------------------
// (the prim trait-impl rows died with the registry: a primitive takes no
// impl blocks and never satisfies an interface — a one-field wrapper
// struct is the spelled manufacture)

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

const WI: &str = "interface Num { fn m(self) -> i32; }\n                  struct WI impl Num { inner: i32; \n [constructor] pub fn wrap(v: i32) -> Self { return Self { inner: v }; } \n pub fn m(self) -> i32 { return self.inner + 100; } }\n";

#[test]
fn prim_capability_rides_a_wrapper_and_dispatches_statically() {
    // the wrapper satisfies; `let w: Num = WI(5)` widens at the spelled
    // constructor, and the single-origin call binds statically —
    // the wrapped scalar rides inside the ref-repr wrapper
    let src = &format!(
        "{WI}\
                entry fn main() -> i32 {{\n\
                    let w: Num = WI(5);\n\
                    return w.m();\n\
                }}\n"
    );
    assert_eq!(run_main(src), 105);
    let out = compiled_module(src);
    let ir = out.ir_dump();
    assert!(
        !ir.contains("calli"),
        "single origin must bind statically:\n{ir}"
    );
}

#[test]
fn probe_answers_the_declared_conformance() {
    // `is` folds at the exact receiver: true where the type's itable
    // carries a fill for the interface (it was satisfaction-boxed
    // somewhere in the program), false where it did not
    let src = "interface T { fn m(self) -> i32; }\n               struct WI impl T { inner: i32; \n [constructor] pub fn wrap(v: i32) -> Self { return Self { inner: v }; } \n pub fn m(self) -> i32 { return 1; } }\n               struct Plain { inner: i32; }\n               entry fn main() -> i32 {\n                   let acc = 0;\n                   let w: T = WI(5);\n                   if (w is T) { acc = acc + 1; }\n                   let p = Plain { inner: 7 };\n                   if (p is T) { acc = acc + 10; }\n                   return acc;\n               }\n";
    assert_eq!(run_main(src), 1);
}

#[test]
fn merged_origins_wrapper_and_struct_emit_calli() {
    // a wrapper struct and a record struct both satisfy Num: the merged-origin
    // call consults the vtable (IR-level — the wrapper fills the same
    // slot as the record)
    let out = compiled_module(
        "interface Num { fn m(self) -> i32; }\n         struct WI impl Num { inner: i32; \n [constructor] pub fn wrap(v: i32) -> Self { return Self { inner: v }; } \n pub fn m(self) -> i32 { return self.inner + 1; } }\n         struct S impl Num { v: i32 ;\n pub fn m(self) -> i32 { return self.v; } }\n                  fn pick(k: bool) -> Num {\n             if (k) { return WI(5); }\n             return S { v: 1 };\n         }\n         entry fn main() -> i32 {\n             let w: Num = pick(true);\n             let v = w.m();\n             return 0;\n         }\n",
    );
    assert!(out.graph.diags.is_empty(), "{:?}", out.graph.diags);
    let ir = out.ir_dump();
    assert!(
        ir.contains("calli"),
        "merged origins must go through the vtable:\n{ir}"
    );
}

#[test]
fn dep_manufactures_capability_via_a_wrapper() {
    // the old `impl ForeignTrait for str` shape is gone with the
    // registry; the surviving cross-module shape: the dep exports a
    // WRAPPER over the value type, its inherent impl carries the
    // members, and the consumer wraps at the spelled constructor
    let dep = compiled(
        "dep",
        "pub struct Tag { inner: str; \n             [constructor] pub fn wrap(v: str) -> Self { return Self { inner: v }; } \n             pub fn m(self) -> i32 { return 7; }\n         }\n",
    );
    assert!(dep.diags.is_empty(), "{:?}", dep.diags);

    let out = world(
        "app",
        "use dep::{Tag};\n\
         entry fn main() -> i32 { return Tag(\"s\").m(); }\n",
        &[(
            "dep",
            "pub struct Tag { inner: str; \n                 [constructor] pub fn wrap(v: str) -> Self { return Self { inner: v }; } \n                 pub fn m(self) -> i32 { return 7; }\n             }\n",
        )],
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}

#[test]
fn struct_vtable_fill_survives_the_link() {
    // regression (link boot-row merge), restated for the itable: the
    // dep module's fill of its struct's GLOBAL row must not be dropped
    // when the module merges — pre-fix, rows below the boot prefix hit
    // `continue` and the fill was silently lost. The cross-module call
    // then runs end-to-end.
    let dep_src = "interface Num { fn m(self) -> i32; }\n                   struct WI impl Num { inner: i32; \n [constructor] pub fn wrap(v: i32) -> Self { return Self { inner: v }; } \n pub fn m(self) -> i32 { return self.inner + 100; } }\n                   pub fn boxed() -> Num { return WI(5); }\n";
    let dep = compiled("dep", dep_src);
    assert!(dep.diags.is_empty(), "{:?}", dep.diags);

    let out = world(
        "app",
        "use dep::{Num, boxed};\n\
         entry fn main() -> i32 {\n\
             let w: Num = boxed();\n\
             return w.m();\n\
         }\n",
        &[("dep", dep_src)],
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let linked = out.program.expect("linked program");

    // the fill survived: the global WI row carries the dep's member
    let gid = linked
        .ifaces
        .iter()
        .position(|t| linked.name_of(t.name) == "Num")
        .expect("one global Num") as u32;
    let slot = linked.slot_of(gid, 0).expect("global slot");
    let wi_ty = (0..linked.types.types.len() as u32)
        .find(|&i| linked.type_name(i) == "WI")
        .expect("WI in the global table") as usize;
    let fill = linked.vtables[wi_ty][slot as usize];
    assert!(
        fill.is_some(),
        "WI's vtable row must carry the dep's member: {:?}",
        linked.vtables[wi_ty]
    );
    let fname = linked.name_of(linked.funcs[fill.unwrap() as usize].name);
    assert!(fname.contains("m"), "the fill names the member: {fname}");

    // and the cross-module call runs end-to-end
    rut_vm::verify::verify(&linked).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(linked))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    assert_eq!(vm.call::<_, i32>("main", ()).expect("run"), 105);
}

#[test]
fn wrapper_slots_survive_calls_and_vtable_dispatch() {
    // the ref-repr slot ABI, over wrappers: interface-typed values
    // survive ref copies and call boundaries, a `Self`-spelled member
    // parameter binds per instantiation (the satisfaction check reads
    // the member under the substitution), and a merged-origin calli
    // dispatches on the carried type. (The prim-slot shapes this test
    // once pinned died with prim satisfaction — wrappers are the
    // surviving manufacture.)
    let src = "interface K { fn key(self) -> u64; fn same(self, other: Self) -> bool; }\n               struct KI impl K {\n               \x20   inner: i32;\n               \x20   [constructor] pub fn wrap(v: i32) -> Self { return Self { inner: v }; }\n               \x20   pub fn key(self) -> u64 { return (self.inner as u64).wrapping_mul(7); }\n               \x20   pub fn same(self, other: KI) -> bool { return self.inner == other.inner; }\n               }\n               struct KU impl K {\n               \x20   inner: u8;\n               \x20   [constructor] pub fn wrap(v: u8) -> Self { return Self { inner: v }; }\n               \x20   pub fn key(self) -> u64 { return self.inner as u64; }\n               \x20   pub fn same(self, other: KU) -> bool { return self.inner == other.inner; }\n               }\n               fn probe(k: K, h: u64) -> bool {\n               \x20   return k.key() == h && k.same(k);\n               }\n               fn pick(k: bool) -> K {\n               \x20   if (k) { return KI(5); }\n               \x20   return KU(9u8);\n               }\n               entry fn main() -> i32 {\n               \x20   let w: K = KI(5);\n               \x20   if (!probe(w, 35)) { return -1; }\n               \x20   let v: K = pick(true);\n               \x20   if (!v.same(v)) { return -2; }\n               \x20   if (v.key() != 35) { return -3; }\n               \x20   return 5;\n               }\n";
    assert_eq!(run_main(src), 5);
}

// ---- body-method visibility (the pub law) ---------------------------
// `pub fn` in a struct's body exports cross-module; plain
// `fn` is module-private (the struct rule). Field dials are separate
// — this is about methods only.

const VIS_DEP: &str = "pub struct Counter { pub n: i32 ;\n\n\x20   pub fn new() -> Self { return Counter { n: 0 }; }\n\x20   pub fn bump(self) -> Self { self.n += 1; return self; }\n\x20   fn secret(self) -> i32 { return self.n; }\n}\n// same-module: the plain fn is right there — the ordinary law\npub fn peek(c: Counter) -> i32 { return c.secret(); }\npub fn fresh() -> Counter { return Counter::new(); }\n";

#[test]
fn pub_struct_methods_cross_private_ones_stay_home() {
    let dep = compiled("counter", VIS_DEP);
    assert!(
        dep.diags.is_empty(),
        "the plain fn is fine same-module: {:?}",
        dep.diags
    );

    // the consumer calls the pub methods; the private one is a
    // standard no-method error (visibility enforcement is structural)
    let pub_only = world(
        "app",
        "use counter::{Counter, fresh, peek};\n\
         entry fn main() -> i32 {\n\
         \x20   let c = fresh().bump();\n\
         \x20   if (peek(c) != 1) { return -1; }\n\
         \x20   return 0;\n\
         }\n",
        &[("counter", VIS_DEP)],
    );
    assert!(
        pub_only.diags.is_empty(),
        "pub methods cross: {:?}",
        pub_only.diags
    );
    let out = pub_only.program.expect("linked");
    assert_eq!(run_main_src(out), 0, "the linked pub-method call runs");

    let private = world(
        "app",
        "use counter::{fresh};\n\
         entry fn main() -> i32 {\n\
         \x20   let c = fresh();\n\
         \x20   return c.secret();\n\
         }\n",
        &[("counter", VIS_DEP)],
    );
    let ds: Vec<String> = private.diags.iter().map(|d| d.msg.clone()).collect();
    assert!(
        ds.iter()
            .any(|d| d.contains("`Counter` has no method `secret`")),
        "a private method is a no-method error at the consumer: {ds:?}"
    );
}

fn run_main_src(p: rut_core::binary::Program) -> i32 {
    let prog = rut_core::link::flatten(p);
    rut_vm::verify::verify(&prog).expect("verify");
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(rut_vm::interp::Limits::default())
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("run")
}

// ---- the member-home law's driver pins ------------------------------

#[test]
fn engine_contract_hints_spell_the_body_form() {
    let ds =
        diags_of("fn f(x: Iterable) -> i32 { return 0; }\nentry fn main() -> i32 { return 0; }\n");
    assert!(
        ds.iter()
            .any(|d| d.contains("[iterable]") && d.contains("struct T") && !d.contains("impl T")),
        "the Iterable hint names the body form: {ds:?}"
    );
    let ds =
        diags_of("fn f(x: Disposal) -> i32 { return 0; }\nentry fn main() -> i32 { return 0; }\n");
    assert!(
        ds.iter()
            .any(|d| d.contains("[disposal]") && d.contains("struct T") && !d.contains("impl T")),
        "the Disposal hint names the body form: {ds:?}"
    );
}

#[test]
fn one_field_struct_body_method_runs() {
    let out = compile(
        "struct Meters { inner: f64; \n\
         \x20   [constructor] pub fn of(v: f64) -> Self { return Self { inner: v }; }\n\
         \x20   fn doubled(self) -> Meters { return Meters(self.inner * 2.0); }\n\
         \x20   fn get(self) -> f64 { return self.inner; }\n\
         }\n\
         entry fn main() -> i32 {\n\
         \x20   let m = Meters(2.0).doubled();\n\
         \x20   if (m.get() == 4.0) { return 1; }\n\
         \x20   return 0;\n\
         }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}

#[test]
fn struct_bounds_admit_at_instantiation() {
    let shape = "\
interface Hash { fn hash(self) -> u64; }
struct Token impl Hash { v: i32; pub fn hash(self) -> u64 { return 9; } }
struct Box<K requires Hash> {
    k: K;
    pub fn new(k: K) -> Self { return Self { k: k }; }
    pub fn slot(self) -> Hash { let h: Hash = self.k; return h; }
}
";
    let ok = compile(&format!(
        "{shape}entry fn main() -> i32 {{\n\
         \x20   let b: Box<Token> = Box::new(Token {{ v: 1 }});\n\
         \x20   return b.slot().hash() as i32;\n\
         }}\n"
    ));
    assert!(ok.diags.is_empty(), "{:?}", ok.diags);

    let bad = diags_of(&format!(
        "{shape}entry fn main() -> i32 {{\n\
         \x20   let b: Box<str> = Box::new(\"k\");\n\
         \x20   return 0;\n\
         }}\n"
    ));
    assert!(
        bad.iter()
            .any(|d| d.contains("`str` does not implement `Hash`")),
        "{bad:?}"
    );
}

#[test]
fn an_enum_has_no_methods() {
    let ds = diags_of(
        "enum E { A, B }\n\
         fn pick() -> E { return E::A; }\n\
         entry fn main() -> i32 { return E::default(); }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("no member `default` on enum `E`")),
        "{ds:?}"
    );
}

#[test]
fn a_field_after_a_method_diagnoses() {
    let ds = diags_of("struct C { fn m(self) { } n: i32; }");
    assert!(ds.iter().any(|d| d.contains("fields come first")), "{ds:?}");
}
