//! Type-union bounds end to end.
//!
//! Three behaviors the phase pins down:
//! - **type unions only** — a union bound takes type NAMES; an interface
//!   member inside a union (all-interface or mixed) diagnoses, while a
//!   single-interface bound (`K requires Enc`) stays
//!   legal;
//! - **admission per member** — each named member instantiates; a
//!   record and a user struct do not, and the failure names the type and
//!   the bound;
//! - **capability resolution through the union** — a method call on a
//!   union-bounded `K` (param, annotated let, a copy, or `self.f`) is
//!   written against the WHOLE bound: every member must provide the
//!   method (its own member surface — the prims' engine primitive impls
//!   included), so the generic body typechecks the same way
//!   for every instantiation; each instantiation still runs the
//!   concrete member's own member (different members → different
//!   engines).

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

fn compile_app(src: &str) -> rut_compiler::GraphOutput {
    compiled("app", src)
}

fn diags_of(src: &str) -> Vec<String> {
    compile_app(src)
        .diags
        .iter()
        .map(|d| d.msg.clone())
        .collect()
}

/// Compile, flatten, verify, and run the named offer — its i64 return.
fn run_offer(src: &str, offer: &str) -> i64 {
    let out = compile_app(src);
    assert!(
        out.diags.is_empty(),
        "unexpected diags:\n{}",
        out.diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let prog = out.program.expect("linked program");
    let flat = prog;
    let limits = rut_vm::interp::Limits {
        fuel: Some(20_000_000),
        heap_limit_bytes: Some(64 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, i64>(offer, ()).expect("run")
}

// ---- admission: accept every member, reject a record and a struct ----

const MULTI_UNION: &str = "function take<K requires i32 | i64 | bool>(k: K) -> i64 { return 0; }\n";

#[test]
fn union_bound_admits_each_member_type() {
    let out = compile_app(&format!(
        "{MULTI_UNION}\
         offer function probe() -> i64 {{\
             let a = take(5);\n\
             let b = take(6i64);\n\
             let c = take(true);\n\
             return a + b + c;\n\
         }}\n"
    ));
    assert!(
        out.diags.is_empty(),
        "every named member admits: {:?}",
        out.diags
    );
}

#[test]
fn union_bound_rejects_record_and_user_struct_naming_the_bound() {
    // a record type is not a member
    let ds = diags_of(&format!(
        "{MULTI_UNION}         struct Pt {{ x: i32; }}\n         offer function probe() -> i64 {{ return take(Pt {{ x: 1 }}); }}\n"
    ));
    assert!(
        ds.iter()
            .any(|d| d.contains("`Pt` does not satisfy `K` requires `i32 | i64 | bool`")),
        "the reject names the record and the bound: {ds:?}"
    );

    // a user struct is not a member either
    let ds = diags_of(&format!(
        "{MULTI_UNION}         struct Tok {{ v: i32; \n public function new() -> Self {{ return Self {{ v: 1 }}; }} }}\n                  offer function probe() -> i64 {{ let t: Tok = Tok::new(); return take(t); }}\n"
    ));
    assert!(
        ds.iter()
            .any(|d| d.contains("`Tok` does not satisfy `K` requires `i32 | i64 | bool`")),
        "the reject names the struct and the bound: {ds:?}"
    );
}

// ---- interfaces admit through a union bound --------------------------
// (the law FLIPPED with the structural fork: a union bound's interface
// members are legal — any-member-suffices, each admitted by the
// structural member-set match; a concrete member admits by TypeId
// membership)

#[test]
fn iface_union_admits_a_satisfying_type_and_fails_outside() {
    // a type carrying `enc` admits through the Enc leg; `str` carries no
    // members and names the whole bound
    let out = compile_app(
        "interface Enc { function enc(self) -> bytes; }\n         interface Shade { function shade(self) -> i32; }\n         struct Token implement Enc { v: i32; \n public function enc(self) -> bytes { return bytes(0); } }\n                  function tag<K requires Enc | Shade>(k: K) -> i64 { return 0; }\n         offer function probe() -> i64 { let t: Token = Token { v: 1 }; return tag(t); }\n",
    );
    assert!(
        out.diags.is_empty(),
        "an Enc-satisfying type admits: {:?}",
        out.diags
    );

    let ds = diags_of(
        "interface Enc { function enc(self) -> bytes; }\n\
         interface Shade { function shade(self) -> i32; }\n\
         function tag<K requires Enc | Shade>(k: K) -> i64 { return 0; }\n\
         offer function probe() -> i64 { return tag(\"s\"); }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("`str` does not satisfy `K` requires `Enc | Shade`")),
        "the failure names the whole bound: {ds:?}"
    );
}

#[test]
fn mixed_union_admits_concrete_and_iface_members() {
    // the union spans a concrete member and an interface member: i32
    // admits by id, a member-carrying type admits by the member-set
    // match
    let out = compile_app(
        "interface Enc { function enc(self) -> bytes; }\n         struct Token implement Enc { v: i32; \n public function enc(self) -> bytes { return bytes(0); } }\n                  function tag<K requires i32 | Enc>(k: K) -> i64 { return 0; }\n         offer function probe() -> i64 {\n             let a = tag(5);\n             let t: Token = Token { v: 1 };\n             let b = tag(t);\n             return a + b;\n         }\n",
    );
    assert!(out.diags.is_empty(), "both members admit: {:?}", out.diags);

    // bool is neither
    let ds = diags_of(
        "interface Enc { function enc(self) -> bytes; }\n         struct Token implement Enc { v: i32; \n public function enc(self) -> bytes { return bytes(0); } }\n                  function tag<K requires i32 | Enc>(k: K) -> i64 { return 0; }\n         offer function probe() -> i64 { return tag(true); }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("`bool` does not satisfy `K` requires `i32 | Enc`")),
        "the failure names the union: {ds:?}"
    );
}

#[test]
fn iface_union_through_an_alias_admits() {
    // the union alias carries the interface leg fine as a BOUND; the
    // admission is the same any-member-suffices match
    let out = compile_app(
        "interface Enc { function enc(self) -> bytes; }\n         struct Token implement Enc { v: i32; \n public function enc(self) -> bytes { return bytes(0); } }\n                  type Mix = i32 | Enc;\n         function tag<K requires Mix>(k: K) -> i64 { return 0; }\n         offer function probe() -> i64 {\n             let a = tag(5);\n             let t: Token = Token { v: 1 };\n             return a + tag(t);\n         }\n",
    );
    assert!(
        out.diags.is_empty(),
        "the alias-spelled union admits both: {:?}",
        out.diags
    );
}

#[test]
fn single_iface_bound_stays_legal() {
    // the regression guard: `K requires Enc` (one interface, no union) is
    // the single-interface law — admission via the structural member-set
    // match
    let out = compile_app(
        "interface Enc { function enc(self) -> bytes; }\n         struct Token implement Enc { v: i32; \n public function enc(self) -> bytes { return bytes(0); } }\n                  function seal<T requires Enc>(x: T) -> i64 { return 0; }\n         offer function probe() -> i64 { let t: Token = Token { v: 1 }; return seal(t); }\n",
    );
    assert!(
        out.diags.is_empty(),
        "a single-interface bound admits: {:?}",
        out.diags
    );
}

// ---- capability resolution through the union ----

// The prim-impl fixtures died with the registry (a primitive carries no
// user members). The capability law rides the prims' own engine surface:
// `wrapping_mul` is a primitive impl member on the integer prims, so an
// i32|i64 bound provides it and a bool member does not.
#[test]
fn method_call_resolves_when_every_member_has_the_method() {
    // every member provides `wrapping_mul` (its engine primitive impl),
    // so the body against `K` typechecks and each instantiation runs its
    // own member
    let out = run_offer(
        "offer function dispatch() -> i64 {\
             let a = lane_of(5);\n\
             let b = lane_of(6i64);\n\
             let c = copy_of(7);\n\
         return ((a + b) * 10 + c) as i64;\n\
         }\n\
         function lane_of<K requires i32 | i64>(k: K) -> i64 { return k.wrapping_mul(3) as i64; }\n\
         function copy_of<K requires i32 | i64>(k: K) -> i64 { let kk = k; return kk.wrapping_mul(3) as i64; }\n",
        "dispatch",
    );
    // lane_of(5) → 15 (i32's member), lane_of(6i64) → 18 (i64's),
    // copy → 21: distinct members ran their distinct members at run time
    assert_eq!(out, (15 + 18) * 10 + 21);
}

#[test]
fn method_call_diagnoses_when_a_member_lacks_the_method() {
    // `bool` carries no `wrapping_mul` member — the union admits `bool`
    // values, so a body calling `k.wrapping_mul(..)` violates the
    // whole-bound contract and the instantiation diagnoses at compile
    // time (naming the member and the allowed set), member-instantiated
    // or not
    let ds = diags_of(
        "function lane_of<K requires i32 | bool>(k: K) -> i64 { return k.wrapping_mul(3) as i64; }\n\
         offer function probe() -> i64 { let a = lane_of(5); return a; }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("`bool` does not provide `wrapping_mul`")
                && d.contains("`K` requires `i32 | bool`")
                && d.contains("every member")),
        "the capability failure names the member and the allowed set: {ds:?}"
    );
}

#[test]
fn struct_body_method_call_through_the_union_bound() {
    // a struct field typed by a union-bounded generic,
    // a method call through `self.field` inside the struct body
    let src = "         struct Box<K requires i32 | i64, V> {\n         \x20   k: K;\n         \x20   v: V;\n         \n\n         \x20   public function new(k: K, v: V) -> Self { return Self { k: k, v: v }; }\n         \x20   public function go(self) -> i32 { let kk = self.k; return kk.wrapping_mul(10) as i32; }\n         }\n         ";

    let full = format!(
        "{src}\
         offer function check() -> i64 {{\
             let a: Box<i32, str> = Box::new(5, \"x\");\n\
             let b: Box<i64, str> = Box::new(6i64, \"y\");\n\
             return (a.go() as i64) + (b.go() as i64);\n\
         }}\n"
    );
    let out = compile_app(&full);
    assert!(
        out.diags.is_empty(),
        "both members satisfy the struct bound: {:?}",
        out.diags
    );

    // a member WITHOUT the capability inside a struct union bound
    let ds = diags_of(
        "struct Box<K requires i32 | bool, V> {\n         \x20   k: K;\n         \x20   v: V;\n         \n\n         \x20   public function new(k: K, v: V) -> Self { return Self { k: k, v: v }; }\n         \x20   public function go(self) -> i32 { let kk = self.k; return kk.wrapping_mul(10) as i32; }\n         }\n                  offer function probe() -> i64 {             let b: Box<i32, str> = Box::new(5, \"x\");\n             return b.go() as i64;\n         }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("`bool` does not provide `wrapping_mul`")
                && d.contains("`K` requires `i32 | bool`")),
        "the struct-body capability failure names the member and the bound: {ds:?}"
    );
}
