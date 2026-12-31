//! Dead private code is type-checked: the compile roots dropped the
//! `pub` gate, so a private fn (free or method) nothing calls still
//! reaches the fused FnCompiler walk and its bogus body diagnoses —
//! the same driver lane rut-lsp rides. A dead EXPORTED generic body
//! is checked too (Law 4: the generic-body check compiles it against
//! its `#<param>` placeholders once, in its owner, and what the check
//! records is the package's). A PRIVATE generic body stays a
//! call-site shape (no substitution roots it), so a dead one compiles
//! unchecked, by design; every private non-generic body — a dead
//! async body and a trait-object-parameter body included — is a plain
//! root and checks like any other.

mod common;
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

fn diags_of(src: &str) -> Vec<String> {
    compile(src)
        .diags
        .iter()
        .map(|d| d.message.clone())
        .collect()
}

#[test]
fn dead_private_free_fn_calling_a_missing_method_diagnoses() {
    // the repro this phase exists for: a private fn whose body calls a
    // nonexistent method never ran through the monomorphization queue —
    // now it is a root, so the bogus call diagnoses (a local struct, not
    // std, keeps the test dep-free)
    let ds = diags_of(
        "struct Wob { n: int32 ;\n public function get(self) -> int32 { return self.n; } }\n                  function dead(w: Wob) -> int32 { return w.add2(1); }\n         offer function main() -> int32 { return 0; }\n",
    );
    assert!(
        ds.iter().any(|d| d.contains("`Wob` has no method `add2`")),
        "a dead private fn's body must be checked: {ds:?}"
    );
}

#[test]
fn dead_private_struct_method_body_is_checked() {
    // a private method nothing calls: its body now compiles too, so a
    // return-type mismatch inside it diagnoses
    let ds = diags_of(
        "struct Counter { n: int32 ;\n\n         \x20   public function new() -> Self { return Counter { n: 0 }; }\n         \x20   function tally(self) -> int32 { return \"nope\"; }\n         }\n                  offer function main() -> int32 { return 0; }\n",
    );
    assert!(
        ds.iter().any(|d| d.contains("return type mismatch")),
        "a dead private method's body must be checked: {ds:?}"
    );
}

#[test]
fn valid_dead_private_code_compiles_clean() {
    // the control: real dead private code must not start diagnosing —
    // only the bogus bodies do
    let out = compile(
        "struct Counter { n: int32 ;\n\n         \x20   public function new() -> Self { return Counter { n: 0 }; }\n         \x20   function bump(self) -> Self { self.n += 1; return self; }\n         }\n                  enum Dial { Low, High }\n         function flipped(d: Dial) -> Dial {\n         \x20   return when (d) { Dial::Low -> Dial::High, Dial::High -> Dial::Low };\n         }\n         function helper(c: Counter) -> int32 { return c.bump().n; }\n         function unused_dial() -> Dial { return Dial::Low; }\n         offer function main() -> int32 { return 0; }\n",
    );
    assert!(
        out.diags.is_empty(),
        "valid dead private code must stay clean: {:?}",
        out.diags
    );
}

#[test]
fn a_dead_async_fn_body_is_checked() {
    // law 1: a body is call-site-shaped only when its Inst key needs a
    // call site — a generic substitution. `async` and an interface-typed
    // parameter need none: the dead async free fn and the dead boxed
    // free fn both root like any non-generic private fn, and their bogus
    // calls diagnose; only the dead generic stays a call-site shape and
    // stays silent.
    let src = "interface Num { function m(self) -> int32; }\n         struct WI { inner: int32; public function m(self) -> int32 { return self.inner; } }\n         struct Wob { n: int32 ;\n public function get(self) -> int32 { return self.n; } }\n                  function dead_gen<T>(x: T) -> T { let w = Wob { n: 0 }; return w.add2(1); }\n         async function dead_async() -> nil { let w = Wob { n: 0 }; let _ = w.add2(1); }\n         function dead_boxed(r: Num) -> int32 { let w = Wob { n: 0 }; return w.add2(1); }\n         offer function main() -> int32 { return 0; }\n";
    let ds = compile(src).diags;
    assert_eq!(
        ds.len(),
        2,
        "exactly two diagnostics — the async and boxed bodies are checked, the generic line stays silent: {ds:?}"
    );
    for d in &ds {
        assert!(
            d.message.contains("`Wob` has no method `add2`"),
            "each dead body's bogus call must be checked: {ds:?}"
        );
    }
    // the two diagnostics sit at the async and boxed bodies' calls,
    // never at the generic body's call
    let async_needle = "let _ = w.add2(1);";
    let async_lo = src.find(async_needle).expect("the async body's call") as u32;
    let async_hi = async_lo + async_needle.len() as u32;
    let boxed_fn = src.find("function dead_boxed").expect("the boxed fn");
    let boxed_lo = (boxed_fn + src[boxed_fn..].find("return w.add2(1);").unwrap()) as u32;
    let boxed_hi = boxed_lo + "return w.add2(1);".len() as u32;
    let at_async = ds.iter().any(|d| d.start >= async_lo && d.end <= async_hi);
    let at_boxed = ds.iter().any(|d| d.start >= boxed_lo && d.end <= boxed_hi);
    assert!(at_async, "one diagnostic sits at the async call: {ds:?}");
    assert!(at_boxed, "one diagnostic sits at the boxed call: {ds:?}");
}

#[test]
fn a_valid_dead_async_fn_compiles() {
    // the control: a well-formed private async fn nothing calls roots
    // and compiles (its body is an ordinary function), and stays clean
    let out = compile(
        "async function idle(n: int32) -> int32 { return n; }\n\
         offer function main() -> int32 { return 0; }\n",
    );
    assert!(
        out.diags.is_empty(),
        "a valid dead async fn must compile clean: {:?}",
        out.diags
    );
}

#[test]
fn an_exported_uncalled_generic_body_is_checked() {
    // Law 4's first half: every exported generic body is compiled once,
    // in its owner, against its `#<param>` placeholders — and what the
    // check records is the package's. A bogus call inside an exported,
    // uncalled generic used to compile into the trial's window and be
    // SWALLOWED with it (the drop took its diagnostics); the check
    // emits nothing, so there is nothing to drop and nothing to
    // swallow — the diagnostic is the package's, exactly like the same
    // error in a non-generic body. The PRIVATE generic beside it stays
    // a call-site shape (no substitution roots it) and stays silent.
    let src = "struct Wob { n: int32 ;\n public function get(self) -> int32 { return self.n; } }\n\
               export function broken<T>(x: T) -> T { let w = Wob { n: 0 }; return w.add2(1); }\n\
               function dead_gen<T>(x: T) -> T { let w = Wob { n: 0 }; return w.add2(1); }\n\
               offer function main() -> int32 { return 0; }\n";
    let ds = compile(src).diags;
    assert_eq!(
        ds.len(),
        1,
        "exactly one diagnostic — the exported generic's body is checked, the private one stays a call-site shape: {ds:?}"
    );
    assert!(
        ds[0].message.contains("`Wob` has no method `add2`"),
        "the exported generic body's bogus call must be checked: {ds:?}"
    );
}
