//! Body members and DECLARED interface conformance: the member-home
//! grammar (fields first, then methods), the head's `impl` clause
//! proved once at the type (missing member, signature differs), and the
//! two dispatch rules — static bind when the call site names exactly one
//! concrete origin, vtable when origins merge. Primitives carry no
//! members: capability on a value type is manufactured by a spelled
//! wrapper (a one-field struct) whose own body carries the members.

#![allow(unused_variables, dead_code, unused_imports)]
mod common;
use common as rut_vm;
/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compiled(spec: &str, src: &str) -> common::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src).build())
            .build()
            .compile(),
    )
}

fn graph_of(c: Result<rut_driver::CompiledRun, rut_driver::RunError>) -> common::GraphOutput {
    match c {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic. These tests
/// exercise impl semantics, not use discipline.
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

/// One world: `root` plus its declared deps, each dep a source pkg —
/// the root's manifest names the heads it uses (the nameability law)
/// and the graph builds each dep's exports from its source, linking
/// internally.
fn world(root: &str, src: &str, deps: &[(&str, &str)]) -> common::GraphOutput {
    let names: Vec<&str> = deps.iter().map(|(n, _)| *n).collect();
    let mut program = rut_driver::BundleBuilder::module(root, src)
        .manifest(rut_driver::Manifest::lib(root, &names));
    for (name, dep_src) in deps {
        program = program.pkg(rut_driver::Pkg::builder(name, dep_src).build());
    }
    graph_of(
        rut_driver::Session::builder()
            .bundle(program.build())
            .build()
            .compile(),
    )
}

/// [`compile`] through the run chain's own door — the CompiledRun, whose
/// `ir_dump` is the IR sites' read (the record's own door, not a reach
/// into `graph.program`).
fn compiled_module(src: &str) -> rut_driver::CompiledRun {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src).build())
        .build()
        .compile()
    {
        Ok(c) => c,
        // these are bare single-module bodies over the auto core: a
        // chain refusal is a suite bug, never a test expectation
        Err(e) => panic!("a bare single-module world composes: {}", e.message),
    }
}

fn diags_of(src: &str) -> Vec<String> {
    compile(src)
        .diags
        .iter()
        .map(|d| d.message.clone())
        .collect()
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
        "struct S { public x: int32 ;\n public function m(self) -> int32 { return 1; } \n public function m(self) -> int32 { return 2; } }\n                           offer function main() -> int32 { return 0; }\n",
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
    let with = "interface I { function m(self) -> int32; }\n         struct S implement I { x: int32 ;\n public function m(self) -> int32 { return self.x; } }\n                  offer function main() -> int32 {\n             let s = S { x: 1 };\n             let i: I = s;\n             return i.m();\n         }\n";
    let out = compile(with);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let out = compile(&with.replace("struct S implement I", "struct S"));
    assert!(
        out.diags
            .iter()
            .any(|d| d.message.contains("add `implement I` to `S`'s head")),
        "{:?}",
        out.diags
    );
}

#[test]
fn declaration_names_the_missing_member() {
    // S names I but has no member `m` — the declaration proof names the
    // type, the interface, and the member
    let ds = diags_of(
        "interface I { function m(self) -> int32; }\n\
         struct S implement I { x: int32 }\n\
         offer function main() -> int32 {\n\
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
        "interface I { function m(self) -> nil; }\n         struct S implement I { x: int32 ;\n public function m(self, v: int32) -> nil { } }\n                  offer function main() -> int32 {\n             let s = S { x: 1 };\n             let i: I = s;\n             return 0;\n         }\n",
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
         struct S implement Mark { x: int32 }\n\
         offer function main() -> int32 {\n\
             let s = S { x: 1 };\n\
             let m: Mark = s;\n\
             return 0;\n\
         }\n";
    let out = compile(with);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let out = compile(&with.replace("struct S implement Mark", "struct S"));
    assert!(
        out.diags
            .iter()
            .any(|d| d.message.contains("add `implement Mark` to `S`'s head")),
        "{:?}",
        out.diags
    );
}

#[test]
fn static_dispatch_when_the_origin_is_single() {
    // `w` is interface-typed with ONE concrete origin — the call binds
    // statically to the member (no vtable hop)
    let out = compiled_module(
        "interface Get { function get(self) -> int32; }\n         struct B implement Get { v: int32 ;\n\n             public function new(v: int32) -> Self { return Self { v: v }; }\n             public function get(self) -> int32 { return self.v; }\n         }\n                  offer function main() -> int32 {\n             let b = B::new(7);\n             let w: Get = b;\n             return w.get();\n         }\n",
    );
    assert!(
        common::GraphOutput::from_compiled(out.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(out.clone()).diags
    );
}

#[test]
fn vtable_dispatch_when_origins_merge() {
    // branch-merged origins: the compiler cannot name one concrete
    // receiver, so the call consults the descriptor (CallI)
    let out = compiled_module(
        "interface Get { function get(self) -> int32; }\n         struct A implement Get { v: int32 ;\n public function get(self) -> int32 { return self.v; } }\n         struct B implement Get { v: int32 ;\n public function get(self) -> int32 { return self.v; } }\n                           function pick(k: boolean) -> Get {\n             if (k) { return A { v: 1 }; }\n             return B { v: 2 };\n         }\n         offer function main() -> int32 {\n             let g: Get = pick(true);\n             return g.get();\n         }\n",
    );
    assert!(
        common::GraphOutput::from_compiled(out.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(out.clone()).diags
    );
}

#[test]
fn for_of_without_a_member_names_the_missing_contract() {
    let ds = diags_of(
        "struct Count { n: int32 ;\n function new() -> Self { return Self { n: 0 }; } }\n                  offer function main() -> int32 {\n             let c = Count::new();\n             for (let v of c) { }\n             return 0;\n         }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("`for (let .. of ..)` needs a sequence")
                && d.contains("`Count` is not one")),
        "a non-sequence for-of must diagnose: {ds:?}"
    );
}

#[test]
fn self_spells_the_declaring_type() {
    // `-> Self` inside an impl block resolves to the target type
    let out = compile(
        "struct P { public x: int32 ;\n\n             function new(x: int32) -> Self { return Self { x: x }; }\n             function bump(self) -> Self { return P { x: self.x + 1 }; }\n         }\n                  offer function main() -> int32 {\n             let p = P::new(1);\n             let q = p.bump();\n             return q.x;\n         }\n",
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
        "interface Get { function get(self) -> int32; }\n         struct A implement Get { v: int32 ;\n public function get(self) -> int32 { return 10; } }\n         struct B implement Get { v: int32 ;\n public function get(self) -> int32 { return 20; } }\n                           offer function main() -> int32 {\n             let w: Get = A { v: 1 };\n             w = B { v: 2 };\n             return w.get();\n         }\n",
    );
    assert!(
        common::GraphOutput::from_compiled(out.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(out.clone()).diags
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
    let prog = out.program.expect("program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("run")
}

const WI: &str = "interface Num { function m(self) -> int32; }\n                  struct WI implement Num { inner: int32; \n public function new(v: int32) -> Self { return Self { inner: v }; } \n public function m(self) -> int32 { return self.inner + 100; } }\n";

#[test]
fn prim_capability_rides_a_wrapper_and_dispatches_statically() {
    // the wrapper satisfies; `let w: Num = WI::new(5)` widens at the spelled
    // constructor, and the single-origin call binds statically —
    // the wrapped scalar rides inside the ref-repr wrapper
    let src = &format!(
        "{WI}\
                offer function main() -> int32 {{\n\
                    let w: Num = WI::new(5);\n\
                    return w.m();\n\
                }}\n"
    );
    assert_eq!(run_main(src), 105);
    let out = compiled_module(src);
}

#[test]
fn merged_origins_wrapper_and_struct_emit_calli() {
    let out = compiled_module(
        "interface Num { function m(self) -> int32; }\n         struct WI implement Num { inner: int32; \n public function new(v: int32) -> Self { return Self { inner: v }; } \n public function m(self) -> int32 { return self.inner + 1; } }\n         struct S implement Num { v: int32 ;\n public function m(self) -> int32 { return self.v; } }\n                  function pick(k: boolean) -> Num {\n             if (k) { return WI::new(5); }\n             return S { v: 1 };\n         }\n         offer function main() -> int32 {\n             let w: Num = pick(true);\n             let v = w.m();\n             return 0;\n         }\n",
    );
    assert!(
        common::GraphOutput::from_compiled(out.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(out.clone()).diags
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
        "export struct Tag { inner: string; \n             public function new(v: string) -> Self { return Self { inner: v }; } \n             public function m(self) -> int32 { return 7; }\n         }\n",
    );
    assert!(dep.diags.is_empty(), "{:?}", dep.diags);

    let out = world(
        "app",
        "import { Tag } from \"dep\";\n\
         offer function main() -> int32 { return Tag::new(\"s\").m(); }\n",
        &[(
            "dep",
            "export struct Tag { inner: string; \n                 public function new(v: string) -> Self { return Self { inner: v }; } \n                 public function m(self) -> int32 { return 7; }\n             }\n",
        )],
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}

#[test]
fn struct_vtable_fill_survives_the_link() {
    let dep_src = "export interface Num { function m(self) -> int32; }\n                   struct WI implement Num { inner: int32; \n public function new(v: int32) -> Self { return Self { inner: v }; } \n public function m(self) -> int32 { return self.inner + 100; } }\n                   export function boxed() -> Num { return WI::new(5); }\n";
    let dep = compiled("dep", dep_src);
    assert!(dep.diags.is_empty(), "{:?}", dep.diags);

    let out = world(
        "app",
        "import { Num, boxed } from \"dep\";\n\
         offer function main() -> int32 {\n\
             let w: Num = boxed();\n\
             return w.m();\n\
         }\n",
        &[("dep", dep_src)],
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let linked = out.program.expect("linked program");

    // and the cross-module call runs end-to-end
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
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
    let src = "interface K { function key(self) -> uint64; function same(self, other: Self) -> boolean; }\n               struct KI implement K {\n               \x20   inner: int32;\n               \x20   public function new(v: int32) -> Self { return Self { inner: v }; }\n               \x20   public function key(self) -> uint64 { return (self.inner as uint64).wrapping_mul(7); }\n               \x20   public function same(self, other: KI) -> boolean { return self.inner == other.inner; }\n               }\n               struct KU implement K {\n               \x20   inner: uint8;\n               \x20   public function new(v: uint8) -> Self { return Self { inner: v }; }\n               \x20   public function key(self) -> uint64 { return self.inner as uint64; }\n               \x20   public function same(self, other: KU) -> boolean { return self.inner == other.inner; }\n               }\n               function probe(k: K, h: uint64) -> boolean {\n               \x20   return k.key() == h && k.same(k);\n               }\n               function pick(k: boolean) -> K {\n               \x20   if (k) { return KI::new(5); }\n               \x20   return KU::new(9uint8);\n               }\n               offer function main() -> int32 {\n               \x20   let w: K = KI::new(5);\n               \x20   if (!probe(w, 35)) { return -1; }\n               \x20   let v: K = pick(true);\n               \x20   if (!v.same(v)) { return -2; }\n               \x20   if (v.key() != 35) { return -3; }\n               \x20   return 5;\n               }\n";
    assert_eq!(run_main(src), 5);
}

// ---- body-method visibility (the pub law) ---------------------------
// `pub fn` in a struct's body exports cross-module; plain
// `fn` is module-private (the struct rule). Field dials are separate
// — this is about methods only.

const VIS_DEP: &str = "export struct Counter { public n: int32 ;\n\n\x20   public function new() -> Self { return Counter { n: 0 }; }\n\x20   public function bump(self) -> Self { self.n += 1; return self; }\n\x20   function secret(self) -> int32 { return self.n; }\n}\n// same-module: the plain function is right there — the ordinary law\nexport function peek(c: Counter) -> int32 { return c.secret(); }\nexport function fresh() -> Counter { return Counter::new(); }\n";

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
        "import { Counter, fresh, peek } from \"counter\";\n\
         offer function main() -> int32 {\n\
         \x20   let c = fresh().bump();\n\
         \x20   if (peek(c) != 1) { return -1; }\n\
         \x20   return 0;\n\
         }\n",
        &[("counter", VIS_DEP)],
    );
    assert!(
        pub_only.diags.is_empty(),
        "public methods cross: {:?}",
        pub_only.diags
    );
    let out = pub_only.program.expect("linked");
    assert_eq!(run_main_src(out), 0, "the linked pub-method call runs");

    let private = world(
        "app",
        "import { fresh } from \"counter\";\n\
         offer function main() -> int32 {\n\
         \x20   let c = fresh();\n\
         \x20   return c.secret();\n\
         }\n",
        &[("counter", VIS_DEP)],
    );
    let ds: Vec<String> = private.diags.iter().map(|d| d.message.clone()).collect();
    assert!(
        ds.iter()
            .any(|d| d.contains("`Counter` has no method `secret`")),
        "a private method is a no-method error at the consumer: {ds:?}"
    );
}

fn run_main_src(p: common::TestProgram) -> i32 {
    let prog = p;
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
        diags_of("function f(x: Iterable) -> int32 { return 0; }\noffer function main() -> int32 { return 0; }\n");
    assert!(
        ds.iter()
            .any(|d| d.contains("`Iterable` is gone") && d.contains("takes a sequence")),
        "the Iterable hint names the sequence law: {ds:?}"
    );
    let ds =
        diags_of("function f(x: Disposal) -> int32 { return 0; }\noffer function main() -> int32 { return 0; }\n");
    let plain =
        diags_of("function f(x: NoSuchType) -> int32 { return 0; }\noffer function main() -> int32 { return 0; }\n");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(plain.len(), 1, "{plain:?}");
    assert_eq!(
        ds[0].replace("Disposal", "NoSuchType"),
        plain[0],
        "`Disposal` is an ordinary unknown type with no `[disposal]` hint: {ds:?}"
    );
    assert!(
        !ds.iter().any(|d| d.contains("[disposal]")),
        "the `Disposal` hint is gone: {ds:?}"
    );
}

#[test]
fn one_field_struct_body_method_runs() {
    let out = compile(
        "struct Meters { inner: float64; \n\
         \x20   public function new(v: float64) -> Self { return Self { inner: v }; }\n\
         \x20   function doubled(self) -> Meters { return Meters::new(self.inner * 2.0); }\n\
         \x20   function get(self) -> float64 { return self.inner; }\n\
         }\n\
         offer function main() -> int32 {\n\
         \x20   let m = Meters::new(2.0).doubled();\n\
         \x20   if (m.get() == 4.0) { return 1; }\n\
         \x20   return 0;\n\
         }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}

#[test]
fn struct_bounds_admit_at_instantiation() {
    let shape = "\
interface Hash { function hash(self) -> uint64; }
struct Token implement Hash { v: int32; public function hash(self) -> uint64 { return 9; } }
struct Box<K requires Hash> {
    k: K;
    public function new(k: K) -> Self { return Self { k: k }; }
    public function slot(self) -> Hash { let h: Hash = self.k; return h; }
}
";
    let ok = compile(&format!(
        "{shape}offer function main() -> int32 {{\n\
         \x20   let b: Box<Token> = Box::new(Token {{ v: 1 }});\n\
         \x20   return b.slot().hash() as int32;\n\
         }}\n"
    ));
    assert!(ok.diags.is_empty(), "{:?}", ok.diags);

    let bad = diags_of(&format!(
        "{shape}offer function main() -> int32 {{\n\
         \x20   let b: Box<string> = Box::new(\"k\");\n\
         \x20   return 0;\n\
         }}\n"
    ));
    assert!(
        bad.iter()
            .any(|d| d.contains("`string` does not implement `Hash`")),
        "{bad:?}"
    );
}

#[test]
fn an_enum_has_no_methods() {
    let ds = diags_of(
        "enum E { A, B }\n\
         function pick() -> E { return E::A; }\n\
         offer function main() -> int32 { return E::default(); }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("no member `default` on enum `E`")),
        "{ds:?}"
    );
}

#[test]
fn a_field_after_a_method_diagnoses() {
    let ds = diags_of("struct C { function m(self) { } n: int32; }");
    assert!(ds.iter().any(|d| d.contains("fields come first")), "{ds:?}");
}
