//! Structural interfaces: the dispatch laws that survived the
//! trait/impl fork, spelled in the new surface. An `interface Name<..>`
//! is an observed capability, satisfied STRUCTURALLY by pub inherent
//! members; `requires` bounds gate generic instantiations and prove the
//! widening; wrapper structs (`struct W<T> { inner: T; .. }`) manufacture
//! capability. The tests here execute: a bound-spelled generic fn whose
//! bound-parameter signature resolves over two satisfying structs, the
//! designated-construction call (`JsonW<i64>::new(t)` — explicit binders, the
//! ordinary method-call law) dispatching per instantiation,
//! per-monomorphization dispatch inside generic fn bodies, the itable
//! fill for a generic-interface instantiation (branch-merged origins),
//! generic INSTANCE-method frames computing like free fns, and
//! deterministic generic-instance emission (four compiles, identical
//! programs).

/// A compile-and-run harness: the test source composed as the root
/// module over the auto core, compiled — the same loop the example
/// suites run.
fn boot(src: &str) -> Result<rut_vm::interp::Vm, String> {
    let compiled = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("testroot", src).build())
        .build()
        .compile()
        .map_err(|e| e.to_string())?;
    if !compiled.graph.diags.is_empty() {
        return Err(compiled
            .graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("; "));
    }
    let prog = compiled.graph.program.as_ref().expect("no program").clone();
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
    };
    rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .map_err(|e| format!("{e:?}"))
}

/// One source pkg over the auto core — the chain's graph. Shape
/// refusals come back as one span-0 diagnostic.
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

fn diags_of(src: &str) -> Vec<String> {
    compile(src).diags.iter().map(|d| d.msg.clone()).collect()
}

// DEAD with parameterized trait impls: the template registry —
// `impl<T> I for T` no longer parses, so nothing registers as a
// dispatch template.

// DEAD with parameterized trait impls: the (trait, type) impl registry —
// structural satisfaction registers nothing, so there are no duplicates
// to diagnose.

// DEAD with parameterized trait impls: concrete-first shadowing of the
// template's instantiation — with no registry there is no template
// instantiation for a concrete impl to shadow.

// DEAD with parameterized trait impls: impl-head trait-argument
// substitution (parameter slots substituting beside concrete ones) —
// the impl head is gone.

// DEAD with parameterized trait impls: the v1 guard diagnosing a
// parameter nested inside an impl-head trait argument — no impl heads,
// no trait arguments.

// DEAD with parameterized trait impls: the impl-head guard diagnosing a
// parameter naming neither the target's parameters nor a type in scope —
// the head it guarded is gone.

// DEAD with parameterized trait impls: repeated impl-head parameters
// (`I<T, T>`) — the impl-head grammar that spelled them is gone.

// DEAD with parameterized trait impls: positional dispatch of repeated
// impl-head parameter spellings — died with the impl-head grammar.

// ---- the surviving dispatch laws (these tests EXECUTE) ----------------

/// a bound-parameter signature resolves: `fn use_it<C requires Calc>`
/// admits two satisfying structs, and the bound proves the widening —
/// the call dispatches to each origin's own member
#[test]
fn trait_parameter_in_the_impl_methods_signature_resolves() {
    let mut vm = boot(
        "interface Calc { function calc(self, v: i32) -> i32; }\n         struct Adder implement Calc { n: i32; \n public function calc(self, v: i32) -> i32 { return self.n + v; } }\n                  struct Multer implement Calc { n: i32; \n public function calc(self, v: i32) -> i32 { return self.n * v; } }\n                  function use_it<C requires Calc>(c: C) -> i32 {\n             let w: Calc = c;\n             return w.calc(3);\n         }\n         offer function main() -> i32 {\n             let a = Adder { n: 4 };\n             let m = Multer { n: 5 };\n             return use_it(a) * 100 + use_it(m);\n         }\n",
    )
    .expect("compiles");
    let r: i32 = vm.call("main", ()).expect("runs");
    assert_eq!(
        r, 715,
        "use_it(Adder)=7 and use_it(Multer)=15 — both dispatch"
    );
}

/// the wrapper's construction: `JsonW<i64>::new(t)` spells its binders
/// explicitly (the constructor method's own law — no inference from the
/// argument), and each instantiation widens to its own `Src<T>` slot
/// and dispatches there
#[test]
fn widening_dispatches_to_the_instantiated_template() {
    let mut vm = boot(
        "interface Src<T> { function get(self) -> T; }\n         struct JsonW<T> implement Src<T> {\n             inner: T;\n\n             public function new(v: T) -> Self { return Self { inner: v }; }\n             public function get(self) -> T { return self.inner; }\n         \n}\n                  function grab_i(w: Src<i64>) -> i64 { return w.get(); }\n         function grab_s(w: Src<str>) -> i64 { return w.get().len() as i64; }\n         offer function main() -> i64 {\n             let t = 41 as i64;\n             let w = JsonW<i64>::new(t);\n             let s = JsonW<str>::new(\"hi\");\n             return grab_i(w) + grab_s(s);\n         }\n",
    )
    .expect("compiles");
    let r: i64 = vm.call("main", ()).expect("runs");
    assert_eq!(
        r, 43,
        "JsonW<i64>::new(t) is the 41 wrapper; JsonW<str>::new(\"hi\") is the len-2 wrapper"
    );
}

/// the same inside a GENERIC fn body: one body, two monomorphizations,
/// each dispatching to its origin's own member (the fat-ref headline,
/// spelled with interface bounds)
#[test]
fn generic_fn_body_dispatches_per_monomorphization() {
    let mut vm = boot(
        "interface Read { function read_id(self) -> u32; }\n         struct SA implement Read { id: u32; \n public function read_id(self) -> u32 { return self.id; } }\n                  struct SB implement Read { id: u32; \n public function read_id(self) -> u32 { return self.id + 1; } }\n                  function read_of<R requires Read>(a: R) -> u32 {\n             let w: Read = a;\n             return w.read_id();\n         }\n         offer function main() -> u32 {\n             let s = SA { id: 7 };\n             let d = SB { id: 9 };\n             return read_of(s) * 100 + read_of(d);\n         }\n",
    )
    .expect("compiles");
    let r: u32 = vm.call("main", ()).expect("runs");
    assert_eq!(
        r, 710,
        "read_of(s)=7 and read_of(d)=10 — per-instantiation dispatch"
    );
}

/// the itable: an interface-typed binding with TWO possible origins (a
/// runtime branch) cannot bind statically — the call dispatches through
/// the itable rows the boxing sites filled for each concrete origin
#[test]
fn vtable_row_is_filled_for_the_instantiation() {
    let mut vm = boot(
        "interface Src<T> { function get(self) -> T; }\n         struct IntW implement Src<i64> {\n             inner: i64;\n\n             public function new(v: i64) -> Self { return Self { inner: v }; }\n             public function get(self) -> i64 { return self.inner; } \n}\n                  struct AltW implement Src<i64> {\n             inner: i64;\n\n             public function new(v: i64) -> Self { return Self { inner: v }; }\n             public function get(self) -> i64 { return self.inner + 100; } \n}\n                  offer function main() -> i64 {\n             let a: Src<i64> = IntW::new(5);\n             let b: Src<i64> = AltW::new(6);\n             let pick: Src<i64> = a;\n             let pick2: Src<i64> = b;\n             let use_b = 6 == 6;\n             if (use_b) {\n                 pick2 = AltW::new(7);\n             }\n             return pick.get() + pick2.get();\n         }\n",
    )
    .expect("compiles");
    let r: i64 = vm.call("main", ()).expect("runs");
    assert_eq!(
        r, 112,
        "pick via the static bind (5) + pick2 via the itable (107)"
    );
}

/// The stale-frame repro, minimized: the same generic body must compute
/// identically as a FREE fn and as an INSTANCE method of a struct. The
/// method's own type arguments — spelled (`s.get<i64>(..)`) or inferred
/// from an interface-typed argument's instantiation (`s.get(boxed)`) —
/// join the struct instantiation to key the frame, so the callee frame's
/// parameters and the interface call inside it type per instantiation.
/// The spelled lambda argument types its parameter from the BOUND part
/// of the expected fn shape (the placeholder hint).
#[test]
fn generic_instance_method_frames_compute_like_free_fns() {
    let mut vm = boot(
        "interface Read<T> { function peek(self) -> u32; }\n         struct Src2<T> implement Read<T> { id: u32; \n\n             public function peek(self) -> u32 { return self.id; }\n         }\n                  struct Ctx2 { x: i32 }\n         struct Store { cell: opaque; \n\n             public function get<T>(self, a: Read<T>) -> T {\n                 let _ = a.peek();\n                 return opaque::downcast<T>(self.cell)!;\n             }\n             public function lift<T>(self, f: function(Ctx2) -> T) -> T {\n                 return f(Ctx2 { x: 6 });\n             }\n         }\n                  export function get_free<T>(st: Store, a: Read<T>) -> T {\n             let _ = a.peek();\n             return opaque::downcast<T>(st.cell)!;\n         }\n         offer function main() -> i64 {\n             let s = Store { cell: opaque(41 as i64) };\n             let src = Src2<i64> { id: 3 };\n             let boxed: Read<i64> = src;\n             let m_i = s.get<i64>(src);\n             let m_infer = s.get(boxed);\n             let f_i = get_free<i64>(s, src);\n             let f_infer = get_free(s, boxed);\n             let lifted = s.lift(function (c) -> i64 { return c.x as i64; });\n             return m_i + m_infer + f_i + f_infer + lifted;\n         }\n",
    )
    .expect("compiles");
    let r: i64 = vm.call("main", ()).expect("runs");
    assert_eq!(
        r, 170,
        "method and free-fn frames answer 41 each; the spelled lambda lifts 6"
    );
}

/// the method-generic arity guard: a call spelling more type arguments
/// than the method declares diagnoses once, cleanly
#[test]
fn method_generic_arity_mismatch_is_one_clean_diagnostic() {
    let ds = diags_of(
        "struct Store { n: u32 = 0; \n\n             public function get<T>(self, k: u32) -> u32 { return self.n; }\n         }\n                  offer function main() -> u32 {\n             let s = Store { n: 1 };\n             return s.get<i64, str>(1);\n         }\n",
    );
    assert_eq!(ds.len(), 1, "one diagnostic, not a cascade: {ds:?}");
    assert!(
        ds[0].contains("takes 1 type argument(s), 2 given"),
        "{ds:?}"
    );
}

/// deterministic generic-instance emission: the same source compiled
/// four times — fresh contexts in this process — must compile the
/// identical program. `build_vtables` used to walk `inst_data`
/// (a std HashMap) in RandomState order, so the generic-target arm's
/// `mk_iface_inst` calls interned interface ids in a per-context random
/// order and the two compiles diverged (swapped dense receiver-type
/// ids / itable rows). The walk is canonicalized on the dense type id.
///
/// The harness choice: an in-process double compile is the strongest
/// guard available in this layout — each `Ctx` builds its own HashMaps
/// with independent hasher seeds, so the two compiles here really do
/// iterate `inst_data` in different orders.
#[test]
fn double_compile_of_one_source_emits_identical_program() {
    // four instantiations of one generic interface — the multi-entry
    // `inst_data` shape that makes the (pre-fix) HashMap walk order
    // observable in the emitted interface ids, function ids, and itable
    // rows
    let src = "interface Read<T> { function peek(self) -> u32; }\n               struct Src2<T> implement Read<T> { id: u32; \n\n                   public function peek(self) -> u32 { return self.id; }\n               }\n                              export function read_id<T>(a: Read<T>) -> u32 {\n                   return a.peek();\n               }\n               struct W {\n                   a$: Src2<i64>;\n                   b$: Src2<str>;\n                   c$: Src2<f64>;\n                   d$: Src2<bool>;\n               }\n               offer function main() -> u32 {\n                   let w = W { a$: Src2 { id: 1 }, b$: Src2 { id: 2 }, c$: Src2 { id: 3 }, d$: Src2 { id: 4 } };\n                   let a: Read<i64> = w.a$;\n                   let b: Read<str> = w.b$;\n                   let c: Read<f64> = w.c$;\n                   let d: Read<bool> = w.d$;\n                   let total: u32 = 0;\n                   total = total + read_id(a);\n                   total = total + read_id(b);\n                   total = total + read_id(c);\n                   total = total + read_id(d);\n                   return total;\n               }\n";
    let first = compile(src);
    assert!(first.diags.is_empty(), "{:?}", first.diags);
    let prog1 = first.program.expect("first program");
    for round in 2..=4 {
        let again = compile(src);
        assert!(again.diags.is_empty(), "round {round}: {:?}", again.diags);
        assert_eq!(
            prog1,
            again.program.expect("program"),
            "compile #{round} diverged from compile #1"
        );
    }
    // canonicalization must not move semantics: the dispatch still runs
    let mut vm = boot(src).expect("compiles");
    let r: u32 = vm.call("main", ()).expect("runs");
    assert_eq!(r, 10, "1 + 2 + 3 + 4 through the itable rows");
}

// ---- the declared-conformance law (phase 2) -------------------------

#[test]
fn conformance_is_declared_not_shaped() {
    let with = "interface I { function m(self) -> i32; }\nstruct S implement I { x: i32; public function m(self) -> i32 { return self.x; } }\noffer function main() -> i32 { let s = S { x: 1 }; let i: I = s; return i.m(); }\n";
    let out = compile(with);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let without = with.replace("struct S implement I", "struct S");
    let ds = diags_of(&without);
    assert!(
        ds.iter()
            .any(|d| d.contains("does not implement `I` — add `implement I` to `S`'s head")),
        "{ds:?}"
    );
}

#[test]
fn declaration_names_the_missing_member() {
    let ds = diags_of(
        "interface I { function m(self) -> i32; }\nstruct S implement I { x: i32 }\noffer function main() -> i32 { return 0; }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("`S` implements `I` but has no member `m`")),
        "{ds:?}"
    );
}

#[test]
fn declaration_names_the_private_member() {
    let ds = diags_of(
        "interface I { function m(self) -> i32; }\nstruct S implement I { x: i32; function m(self) -> i32 { return 1; } }\noffer function main() -> i32 { return 0; }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d
                .contains("`S` implements `I` but member `m` is not `public` — mark it `public`")),
        "{ds:?}"
    );
}

#[test]
fn declaration_names_the_receiver_mismatch() {
    // the receiver IS the signature's first parameter (the
    // one-signature law): a member missing it is a signature mismatch
    // against the receiver-counted shape
    let ds = diags_of(
        "interface I { function m(self) -> i32; }\nstruct S implement I { public function m() -> i32 { return 1; } }\noffer function main() -> i32 { return 0; }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("member `m`'s signature differs")),
        "{ds:?}"
    );
}

#[test]
fn declaration_names_the_async_mismatch() {
    let ds = diags_of(
        "interface I { async function m(self) -> i32; }\nstruct S implement I { public function m(self) -> i32 { return 1; } }\noffer function main() -> i32 { return 0; }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("member `m`'s signature differs")),
        "{ds:?}"
    );
}

#[test]
fn an_async_interface_member_accepts_either_spelling() {
    let ds = diags_of(
        "import { Future } from \"builtin\";\ninterface I { async function m(self) -> i32; }\nstruct S implement I { public async function m(self) -> i32 { return 1; } }\nstruct T implement I { public function m(self) -> Future<i32> { return async { return 1; }; } }\ninterface J { async function same(self) -> Self; }\nstruct U implement J { public async function same(self) -> Self { return self; } }\noffer function main() -> i32 { return 0; }\n",
    );
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn declaration_names_the_signature_mismatch() {
    let ds = diags_of(
        "interface I { function m(self, v: i32) -> i32; }\nstruct S implement I { public function m(self, v: i64) -> i32 { return 1; } }\noffer function main() -> i32 { return 0; }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("member `m`'s signature differs")),
        "{ds:?}"
    );
}

#[test]
fn declaration_refuses_a_non_interface() {
    let ds =
        diags_of("struct S implement i32 { x: i32 }\noffer function main() -> i32 { return 0; }\n");
    assert!(
        ds.iter().any(|d| d.contains("which is not an interface")),
        "{ds:?}"
    );
}

#[test]
fn declaration_refuses_a_duplicate() {
    let ds = diags_of(
        "interface I { function m(self) -> i32; }\nstruct S implement I, I { public function m(self) -> i32 { return 1; } }\noffer function main() -> i32 { return 0; }\n",
    );
    assert!(ds.iter().any(|d| d.contains("names `I` twice")), "{ds:?}");
}

#[test]
fn empty_interface_is_a_marker() {
    let with = "interface Mark { }\nstruct S implement Mark { x: i32 }\noffer function main() -> i32 { let s = S { x: 1 }; let m: Mark = s; return 0; }\n";
    let out = compile(with);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let ds = diags_of(&with.replace("struct S implement Mark", "struct S"));
    assert!(
        ds.iter()
            .any(|d| d.contains("does not implement `Mark` — add `implement Mark` to `S`'s head")),
        "{ds:?}"
    );
}

#[test]
fn generic_impl_substitutes_per_instantiation() {
    let out = compile(
        "interface IntoFlow<E> { function into(self) -> E; }\nstruct W<T> implement IntoFlow<T> { inner: T; \n public function new(v: T) -> Self { return Self { inner: v }; } \n public function into(self) -> T { return self.inner; } }\nfunction take(w: IntoFlow<i64>) -> i64 { return w.into(); }\noffer function main() -> i32 { let w: IntoFlow<i64> = W<i64>::new(5 as i64); return take(w) as i32; }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}

#[test]
fn bound_admits_only_declared_conformers() {
    let ds = diags_of(
        "interface I { function m(self) -> i32; }\nstruct Good implement I { public function m(self) -> i32 { return 1; } }\nstruct No { public function m(self) -> i32 { return 2; } }\nfunction take<T requires I>(x: T) -> i32 { return 0; }\noffer function main() -> i32 { let _ = take(Good {}); return take(No {}); }\n",
    );
    assert!(
        ds.iter().any(|d| d.contains("`No` does not implement `I`")),
        "{ds:?}"
    );
    assert!(
        !ds.iter().any(|d| d.contains("`Good` does not implement")),
        "{ds:?}"
    );
}

#[test]
fn self_must_name_the_applied_head() {
    // `Self` in the body is the APPLIED head (`Box<#T>`), so the
    // interface's `Self` leaf accepts it.
    let out = compile(
        "interface I { function same(self, other: Self) -> bool; }\nstruct Box<T> implement I { v: T; public function same(self, other: Self) -> bool { return true; } }\noffer function main() -> i32 { let b: I = Box<i32> { v: 1 }; return 0; }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    // `Self` in the CLAUSE is not an interface — spell the head's name.
    let ds = diags_of(
        "struct S implement Self { x: i32 }\noffer function main() -> i32 { return 0; }\n",
    );
    assert!(
        ds.iter().any(|d| d.contains("`Self` is not an interface")),
        "{ds:?}"
    );
}
