//! Body members and DECLARED interface conformance: the member-home
//! grammar (fields first, then methods), the head's `impl` clause
//! proved once at the type (missing member, signature differs), and the
//! two dispatch rules — static bind when the call site names exactly one
//! concrete origin, vtable when origins merge. Primitives carry no
//! members: capability on a value type is manufactured by a spelled
//! wrapper (a one-field struct) whose own body carries the members.

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compiled(spec: &str, src: &str) -> rut_compiler::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src).build())
            .build()
            .compile(),
    )
}

fn graph_of(c: Result<rut_driver::Compiled, rut_driver::RunError>) -> rut_compiler::GraphOutput {
    match c {
        Ok(c) => c.graph,
        Err(e) => rut_compiler::GraphOutput {
            diags: vec![rut_ast::lexer::diag::Diag::new(
                rut_ast::lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic. These tests
/// exercise impl semantics, not use discipline.
fn compile(src: &str) -> rut_compiler::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src).build())
        .build()
        .compile()
    {
        Ok(c) => c.graph,
        Err(e) => rut_compiler::GraphOutput {
            diags: vec![rut_ast::lexer::diag::Diag::new(
                rut_ast::lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

/// One world: `root` plus its declared deps, each dep a source pkg —
/// the root's manifest names the heads it uses (the nameability law)
/// and the graph builds each dep's exports from its source, linking
/// internally.
fn world(root: &str, src: &str, deps: &[(&str, &str)]) -> rut_compiler::GraphOutput {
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

/// [`compile`] through the run chain's own door — the Compiled, whose
/// `ir_dump` is the IR sites' read (the record's own door, not a reach
/// into `graph.program`).
fn compiled_module(src: &str) -> rut_driver::Compiled {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src).build())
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
        "struct S { public x: i32 ;\n public function m(self) -> i32 { return 1; } \n public function m(self) -> i32 { return 2; } }\n                           offer function main() -> i32 { return 0; }\n",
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
    let with = "interface I { function m(self) -> i32; }\n         struct S implement I { x: i32 ;\n public function m(self) -> i32 { return self.x; } }\n                  offer function main() -> i32 {\n             let s = S { x: 1 };\n             let i: I = s;\n             return i.m();\n         }\n";
    let out = compile(with);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let out = compile(&with.replace("struct S implement I", "struct S"));
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("add `implement I` to `S`'s head")),
        "{:?}",
        out.diags
    );
}

#[test]
fn declaration_names_the_missing_member() {
    // S names I but has no member `m` — the declaration proof names the
    // type, the interface, and the member
    let ds = diags_of(
        "interface I { function m(self) -> i32; }\n\
         struct S implement I { x: i32 }\n\
         offer function main() -> i32 {\n\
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
        "interface I { function m(self) -> nil; }\n         struct S implement I { x: i32 ;\n public function m(self, v: i32) -> nil { } }\n                  offer function main() -> i32 {\n             let s = S { x: 1 };\n             let i: I = s;\n             return 0;\n         }\n",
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
         struct S implement Mark { x: i32 }\n\
         offer function main() -> i32 {\n\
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
            .any(|d| d.msg.contains("add `implement Mark` to `S`'s head")),
        "{:?}",
        out.diags
    );
}

#[test]
fn static_dispatch_when_the_origin_is_single() {
    // `w` is interface-typed with ONE concrete origin — the call binds
    // statically to the member (no vtable hop)
    let out = compiled_module(
        "interface Get { function get(self) -> i32; }\n         struct B implement Get { v: i32 ;\n\n             public function new(v: i32) -> Self { return Self { v: v }; }\n             public function get(self) -> i32 { return self.v; }\n         }\n                  offer function main() -> i32 {\n             let b = B::new(7);\n             let w: Get = b;\n             return w.get();\n         }\n",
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
        "interface Get { function get(self) -> i32; }\n         struct A implement Get { v: i32 ;\n public function get(self) -> i32 { return self.v; } }\n         struct B implement Get { v: i32 ;\n public function get(self) -> i32 { return self.v; } }\n                           function pick(k: bool) -> Get {\n             if (k) { return A { v: 1 }; }\n             return B { v: 2 };\n         }\n         offer function main() -> i32 {\n             let g: Get = pick(true);\n             return g.get();\n         }\n",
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
        "struct Count { n: i32 ;\n function new() -> Self { return Self { n: 0 }; } }\n                  offer function main() -> i32 {\n             let c = Count::new();\n             for (let v of c) { }\n             return 0;\n         }\n",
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
        "struct P { public x: i32 ;\n\n             function new(x: i32) -> Self { return Self { x: x }; }\n             function bump(self) -> Self { return P { x: self.x + 1 }; }\n         }\n                  offer function main() -> i32 {\n             let p = P::new(1);\n             let q = p.bump();\n             return q.x;\n         }\n",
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
        "interface Get { function get(self) -> i32; }\n         struct A implement Get { v: i32 ;\n public function get(self) -> i32 { return 10; } }\n         struct B implement Get { v: i32 ;\n public function get(self) -> i32 { return 20; } }\n                           offer function main() -> i32 {\n             let w: Get = A { v: 1 };\n             w = B { v: 2 };\n             return w.get();\n         }\n",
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

const WI: &str = "interface Num { function m(self) -> i32; }\n                  struct WI implement Num { inner: i32; \n public function new(v: i32) -> Self { return Self { inner: v }; } \n public function m(self) -> i32 { return self.inner + 100; } }\n";

#[test]
fn prim_capability_rides_a_wrapper_and_dispatches_statically() {
    // the wrapper satisfies; `let w: Num = WI::new(5)` widens at the spelled
    // constructor, and the single-origin call binds statically —
    // the wrapped scalar rides inside the ref-repr wrapper
    let src = &format!(
        "{WI}\
                offer function main() -> i32 {{\n\
                    let w: Num = WI::new(5);\n\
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
fn merged_origins_wrapper_and_struct_emit_calli() {
    // a wrapper struct and a record struct both satisfy Num: the merged-origin
    // call consults the vtable (IR-level — the wrapper fills the same
    // slot as the record)
    let out = compiled_module(
        "interface Num { function m(self) -> i32; }\n         struct WI implement Num { inner: i32; \n public function new(v: i32) -> Self { return Self { inner: v }; } \n public function m(self) -> i32 { return self.inner + 1; } }\n         struct S implement Num { v: i32 ;\n public function m(self) -> i32 { return self.v; } }\n                  function pick(k: bool) -> Num {\n             if (k) { return WI::new(5); }\n             return S { v: 1 };\n         }\n         offer function main() -> i32 {\n             let w: Num = pick(true);\n             let v = w.m();\n             return 0;\n         }\n",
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
        "export struct Tag { inner: str; \n             public function new(v: str) -> Self { return Self { inner: v }; } \n             public function m(self) -> i32 { return 7; }\n         }\n",
    );
    assert!(dep.diags.is_empty(), "{:?}", dep.diags);

    let out = world(
        "app",
        "import { Tag } from \"dep\";\n\
         offer function main() -> i32 { return Tag::new(\"s\").m(); }\n",
        &[(
            "dep",
            "export struct Tag { inner: str; \n                 public function new(v: str) -> Self { return Self { inner: v }; } \n                 public function m(self) -> i32 { return 7; }\n             }\n",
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
    let dep_src = "interface Num { function m(self) -> i32; }\n                   struct WI implement Num { inner: i32; \n public function new(v: i32) -> Self { return Self { inner: v }; } \n public function m(self) -> i32 { return self.inner + 100; } }\n                   export function boxed() -> Num { return WI::new(5); }\n";
    let dep = compiled("dep", dep_src);
    assert!(dep.diags.is_empty(), "{:?}", dep.diags);

    let out = world(
        "app",
        "import { Num, boxed } from \"dep\";\n\
         offer function main() -> i32 {\n\
             let w: Num = boxed();\n\
             return w.m();\n\
         }\n",
        &[("dep", dep_src)],
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let linked = out.program.expect("linked program");

    // the fill survived: the Num iface carries the dep's member
    let gid = linked
        .ifaces
        .iter()
        .position(|t| t.name.text.as_ref() == "Num")
        .expect("one Num iface") as u32;
    let slot = linked.slot_of(gid, 0).expect("global slot");
    // the one table's row walk; a row's id IS its index
    // (`rows[id.as_bits()]`)
    let wi_ty = linked
        .types
        .rows
        .iter()
        .enumerate()
        .find(|(_, row)| row.name.text.as_ref() == "WI")
        .map(|(i, _)| rut_ir::types::TypeId::from_bits(i as u32))
        .expect("WI in the table");
    let fill = linked.vtables[wi_ty.as_bits() as usize][slot as usize];
    assert!(
        fill.is_some(),
        "WI's vtable row must carry the dep's member: {:?}",
        linked.vtables[wi_ty.as_bits() as usize]
    );
    let fname = linked.funcs[fill.unwrap() as usize].name().to_string();
    assert!(fname.contains("m"), "the fill names the member: {fname}");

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
    // the ref-repr slot ABI, over wrappers: interface-typed values
    // survive ref copies and call boundaries, a `Self`-spelled member
    // parameter binds per instantiation (the satisfaction check reads
    // the member under the substitution), and a merged-origin calli
    // dispatches on the carried type. (The prim-slot shapes this test
    // once pinned died with prim satisfaction — wrappers are the
    // surviving manufacture.)
    let src = "interface K { function key(self) -> u64; function same(self, other: Self) -> bool; }\n               struct KI implement K {\n               \x20   inner: i32;\n               \x20   public function new(v: i32) -> Self { return Self { inner: v }; }\n               \x20   public function key(self) -> u64 { return (self.inner as u64).wrapping_mul(7); }\n               \x20   public function same(self, other: KI) -> bool { return self.inner == other.inner; }\n               }\n               struct KU implement K {\n               \x20   inner: u8;\n               \x20   public function new(v: u8) -> Self { return Self { inner: v }; }\n               \x20   public function key(self) -> u64 { return self.inner as u64; }\n               \x20   public function same(self, other: KU) -> bool { return self.inner == other.inner; }\n               }\n               function probe(k: K, h: u64) -> bool {\n               \x20   return k.key() == h && k.same(k);\n               }\n               function pick(k: bool) -> K {\n               \x20   if (k) { return KI::new(5); }\n               \x20   return KU::new(9u8);\n               }\n               offer function main() -> i32 {\n               \x20   let w: K = KI::new(5);\n               \x20   if (!probe(w, 35)) { return -1; }\n               \x20   let v: K = pick(true);\n               \x20   if (!v.same(v)) { return -2; }\n               \x20   if (v.key() != 35) { return -3; }\n               \x20   return 5;\n               }\n";
    assert_eq!(run_main(src), 5);
}

// ---- body-method visibility (the pub law) ---------------------------
// `pub fn` in a struct's body exports cross-module; plain
// `fn` is module-private (the struct rule). Field dials are separate
// — this is about methods only.

const VIS_DEP: &str = "export struct Counter { public n: i32 ;\n\n\x20   public function new() -> Self { return Counter { n: 0 }; }\n\x20   public function bump(self) -> Self { self.n += 1; return self; }\n\x20   function secret(self) -> i32 { return self.n; }\n}\n// same-module: the plain function is right there — the ordinary law\nexport function peek(c: Counter) -> i32 { return c.secret(); }\nexport function fresh() -> Counter { return Counter::new(); }\n";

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
         offer function main() -> i32 {\n\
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
         offer function main() -> i32 {\n\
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

fn run_main_src(p: rut_ir::program::Program) -> i32 {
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
        diags_of("function f(x: Iterable) -> i32 { return 0; }\noffer function main() -> i32 { return 0; }\n");
    assert!(
        ds.iter()
            .any(|d| d.contains("`Iterable` is gone") && d.contains("takes a sequence")),
        "the Iterable hint names the sequence law: {ds:?}"
    );
    let ds =
        diags_of("function f(x: Disposal) -> i32 { return 0; }\noffer function main() -> i32 { return 0; }\n");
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
         \x20   public function new(v: f64) -> Self { return Self { inner: v }; }\n\
         \x20   function doubled(self) -> Meters { return Meters::new(self.inner * 2.0); }\n\
         \x20   function get(self) -> f64 { return self.inner; }\n\
         }\n\
         offer function main() -> i32 {\n\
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
interface Hash { function hash(self) -> u64; }
struct Token implement Hash { v: i32; public function hash(self) -> u64 { return 9; } }
struct Box<K requires Hash> {
    k: K;
    public function new(k: K) -> Self { return Self { k: k }; }
    public function slot(self) -> Hash { let h: Hash = self.k; return h; }
}
";
    let ok = compile(&format!(
        "{shape}offer function main() -> i32 {{\n\
         \x20   let b: Box<Token> = Box::new(Token {{ v: 1 }});\n\
         \x20   return b.slot().hash() as i32;\n\
         }}\n"
    ));
    assert!(ok.diags.is_empty(), "{:?}", ok.diags);

    let bad = diags_of(&format!(
        "{shape}offer function main() -> i32 {{\n\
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
         function pick() -> E { return E::A; }\n\
         offer function main() -> i32 { return E::default(); }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("no member `default` on enum `E`")),
        "{ds:?}"
    );
}

#[test]
fn a_field_after_a_method_diagnoses() {
    let ds = diags_of("struct C { function m(self) { } n: i32; }");
    assert!(ds.iter().any(|d| d.contains("fields come first")), "{ds:?}");
}
