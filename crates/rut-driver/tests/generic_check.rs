//! The generic-body check (Law 4): every exported generic body is
//! compiled once, in its owner, against its `#<param>` placeholders,
//! into a scratch sink — what the check records is the package's ONE
//! diagnostic list, and what it emits dies with the scratch. Verdicts
//! that depend on a placeholder's concrete kind (an `as` cast, an
//! arithmetic/ordering operation, a field read, a member call, ...)
//! defer to the instantiating compile, where the substitution is
//! concrete.

mod common;
/// One source pkg over the auto core — the chain's graph.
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

#[test]
fn a_body_the_old_lane_could_not_emit_is_not_refused() {
    // What this pins: a well-typed exported generic, uncalled, whose
    // body touches placeholder-spelled structs (field read, field-array
    // element read, optional peel) compiles clean — the check runs the
    // body against its placeholder rows and records nothing, and the
    // package produces a program.
    //
    // What it cannot catch: the old trial's placeholder-stability
    // refusal itself. That audit compared `Op::GetF`'s baked repr with
    // `repr_of(field_ty)` of the same row the emitter took it from, so
    // the two were equal by construction and the audit never fired on
    // any corpus body (Phase 0's dropped-window census measured zero
    // `!stable` drops); a fixture cannot reproduce a divergence that
    // does not exist. The old silent drop also satisfied this test —
    // the pin guards the check's clean path, not the audit's absence.
    let out = compile(
        "struct Box<T> {\n\
         \x20   value: T;\n\
         \x20   buf: [T];\n\
         \x20   public function get(self) -> T { return self.value; }\n\
         \x20   public function first(self) -> T { return self.buf[0]; }\n\
         }\n\
         struct Cell<T> {\n\
         \x20   v: ?T;\n\
         \x20   public function unwrap(self) -> T { return self.v!; }\n\
         }\n\
         offer function main() -> int32 { return 0; }\n",
    );
    assert!(
        out.diags.is_empty(),
        "a well-typed exported generic's body is checked, never refused: {:?}",
        out.diags
    );
    assert!(
        out.program.is_some(),
        "the program is clean — the check wrote nothing and refused nothing"
    );
}

#[test]
fn a_placeholder_kind_verdict_defers_to_the_instantiating_compile() {
    // a body that does a `#<param>`-kind-dependent operation — an `as`
    // cast, arithmetic, a comparison — is accepted at placeholder time
    // (the concrete instantiation decides); a concrete instantiation
    // that cannot perform the operation still diagnoses it
    let ok = compile(
        "export function addg<A>(a: A, b: A) -> A { return a + b; }\n\
         export function castg<A>(a: A) -> uint64 { return a as uint64; }\n\
         offer function main() -> int32 {\n\
         \x20   let x = addg::<int64>(2, 3);\n\
         \x20   let y = castg::<int64>(5);\n\
         \x20   if (x == 5 && y == 5uint64) { return 0; }\n\
         \x20   return 1;\n\
         }\n",
    );
    assert!(
        ok.diags.is_empty(),
        "a well-typed generic body's placeholder-kind verdict defers: {:?}",
        ok.diags
    );
    let bad = compile(
        "export function castg<A>(a: A) -> uint64 { return a as uint64; }\n\
         offer function main() -> int32 {\n\
         \x20   let y = castg::<string>(\"nope\");\n\
         \x20   return 0;\n\
         }\n",
    );
    assert!(
        bad.diags.iter().any(|d| d
            .message
            .contains("`as` converts between numeric primitives")),
        "the concrete instantiation still diagnoses the cast: {:?}",
        bad.diags
    );
}

#[test]
fn a_well_typed_exported_generic_uncalled_compiles_clean() {
    // the control: an exported generic whose body is real compiles
    // clean — the check runs (its placeholder rows exist), a call into
    // a generic struct's method over the placeholders lays the check's
    // scratch row (no ledger, no request), and nothing records
    let out = compile(
        "struct Pair<A, B> {\n\
         \x20   a: A;\n\
         \x20   b: B;\n\
         \x20   public function fst(self) -> A { return self.a; }\n\
         \x20   public function snd(self) -> B { return self.b; }\n\
         }\n\
         export function first_of<A, B>(p: Pair<A, B>) -> A { return p.fst(); }\n\
         offer function main() -> int32 { return 0; }\n",
    );
    assert!(
        out.diags.is_empty(),
        "a well-typed exported generic must compile clean: {:?}",
        out.diags
    );
    assert!(
        out.program.is_some(),
        "the program is clean — the check wrote nothing and refused nothing"
    );
}

#[test]
fn a_private_generic_called_from_an_exported_generic_is_checked() {
    // The check drains nested generic instantiations too: an exported
    // generic calling a private generic helper must reach the helper's
    // body and report its error.
    let out = compile(
        "struct Wob { public x: int64; }\n\
         function helper<T>(t: T) -> T {\n\
         \x20   let wob = Wob { x: 1 };\n\
         \x20   wob.add2(2);\n\
         \x20   return t;\n\
         }\n\
         export function outer<T>(t: T) -> T { return helper::<T>(t); }\n\
         offer function main() -> int32 { return 0; }\n",
    );
    assert!(
        out.diags.iter().any(|d| d.message.contains("add2")),
        "the helper's body is drained and checked: {:?}",
        out.diags.iter().map(|d| &d.message).collect::<Vec<_>>()
    );
}

#[test]
fn a_type_member_call_from_an_exported_generic_is_checked() {
    // A Type::method(...) projection of a private local generic method
    // still reaches the typecheck-only queue, so the method body is
    // drained and its error is reported.
    let out = compile(
        "struct Wob { public x: int64; }\n\
         struct Box<T> {\n\
         \x20   public v: T;\n\
         \x20   function bad(self) -> int64 {\n\
         \x20       let w = Wob { x: 1 };\n\
         \x20       w.add2(2);\n\
         \x20       return 1;\n\
         \x20   }\n\
         }\n\
         export function outer<T>(b: Box<T>) -> int64 {\n\
         \x20   return Box::<T>::bad(b);\n\
         }\n\
         offer function main() -> int32 { return 0; }\n",
    );
    assert!(
        out.diags.iter().any(|d| d.message.contains("add2")),
        "the projected generic method's body is drained and checked: {:?}",
        out.diags.iter().map(|d| &d.message).collect::<Vec<_>>()
    );
}
