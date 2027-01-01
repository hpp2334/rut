//! Signature help's gate — the `signatureHelp` envelope: the verbatim
//! signature, the comma/paren depth's active parameter, the receiver
//! rule (self never surfaces), the never-wrong guards (arity
//! mismatch, ambiguity, chained receivers, f-string commas, record
//! literals, control parens), the after-closer window (the hint lives
//! through the just-typed `)` and dies on the next keystroke), the
//! keystroke lane (the src rides every call), and the doc lines riding
//! along.

mod common;

use common::*;
use serde_json::Value;

/// the one-signature shape a help answer carries: (label, active
/// slot, the parameter labels as written)
fn slot_of(h: &Value) -> (String, Option<i64>, Vec<String>) {
    let sigs = h["signatures"]
        .as_array()
        .unwrap_or_else(|| panic!("no signatures: {h}"));
    assert_eq!(sigs.len(), 1, "{h}");
    let sig = &sigs[0];
    (
        sig["label"].as_str().unwrap().to_string(),
        h["activeParameter"].as_i64(),
        sig["parameters"]
            .as_array()
            .map(|ps| {
                ps.iter()
                    .map(|p| p["label"].as_str().expect("a simple label").to_string())
                    .collect()
            })
            .unwrap_or_default(),
    )
}

#[test]
fn free_call_active_param_first_and_middle() {
    let mut s = S::boot();
    let src = "function hex_val(c: string, k: int32) -> int32 {\n    return k;\n}\noffer function main() -> int32 {\n    return hex_val(\"a\", 2);\n}\n";
    let uri = "file:///t/main.rut";
    // on the first arg (the cursor inside the string literal)
    let (lbl, slot, pieces) = slot_of(&s.sig_at(uri, src, "\"a\"", 1));
    assert_eq!(lbl, "function hex_val(c: string, k: int32) -> int32");
    assert_eq!(slot, Some(0));
    assert_eq!(pieces, ["c: string", "k: int32"], "params as written");
    // on the second arg
    let (_, slot, _) = slot_of(&s.sig_at(uri, src, "2);", 1));
    assert_eq!(slot, Some(1));
    // mid-typing: one arg in, help shows with the next slot active
    let (_, slot, _) = slot_of(&s.sig_in(uri, src, "\"a\", ", 1, 5));
    assert_eq!(slot, Some(1));
    // on the open paren itself: the first slot
    let (_, slot, _) = slot_of(&s.sig_in(uri, src, "hex_val(", 1, 7));
    assert_eq!(slot, Some(0));
}

#[test]
fn zero_param_call_shows_the_signature_without_an_active_slot() {
    let mut s = S::boot();
    let src = "function mk() -> int32 {\n    return 1;\n}\nfunction main() -> int32 {\n    let v = mk();\n    return v;\n}\n";
    let (lbl, slot, pieces) = slot_of(&s.sig_at("file:///t/main.rut", src, "mk(", 1));
    assert_eq!(lbl, "function mk() -> int32");
    assert_eq!(slot, None);
    assert!(pieces.is_empty());
}

#[test]
fn nested_calls_answer_at_their_own_depth() {
    let mut s = S::boot();
    let src = "function inner(a: int32) -> int32 {\n    return a;\n}\nfunction outer(b: int32, c: int32) -> int32 {\n    return b + c;\n}\noffer function main() -> int32 {\n    return outer(inner(1), 2);\n}\n";
    let uri = "file:///t/main.rut";
    // inside the inner call: inner's signature, first slot
    let (lbl, slot, _) = slot_of(&s.sig_in(uri, src, "inner(1)", 1, 6));
    assert_eq!(lbl, "function inner(a: int32) -> int32");
    assert_eq!(slot, Some(0));
    // after the inner call (on the outer's second arg): outer's
    // signature, second slot — the inner paren netted out
    let (lbl, slot, _) = slot_of(&s.sig_at(uri, src, "2);", 1));
    assert_eq!(lbl, "function outer(b: int32, c: int32) -> int32");
    assert_eq!(slot, Some(1));
    // on the outer's first arg (the inner call itself): outer, slot 0
    let (lbl, slot, _) = slot_of(&s.sig_at(uri, src, "inner(1)", 1));
    assert_eq!(lbl, "function outer(b: int32, c: int32) -> int32");
    assert_eq!(slot, Some(0));
}

// ---- the after-closer window: the hint lives through the just-typed `)` ----
// every query below sits at the END of the in-flight buffer — the
// cursor right after what the user just typed — which is the position
// an editor sends on each keystroke

#[test]
fn one_param_call_answers_right_after_its_closer() {
    let mut s = S::boot();
    let src = "function g(c: string) -> int32 {\n    return 1;\n}\noffer function main() -> int32 {\n    let x = g()";
    let uri = "file:///t/main.rut";
    // `g()|`: the cursor right after the just-typed `)` still rides the
    // call — the verbatim signature with the first slot active (zero
    // args in, the call is being filled)
    let (lbl, slot, pieces) = slot_of(&s.sig_in(uri, src, "g()", 1, 3));
    assert_eq!(lbl, "function g(c: string) -> int32");
    assert_eq!(slot, Some(0));
    assert_eq!(pieces, ["c: string"]);
}

#[test]
fn zero_param_call_answers_right_after_its_closer() {
    let mut s = S::boot();
    let src = "function mk() -> int32 {\n    return 1;\n}\noffer function main() -> int32 {\n    let v = mk()";
    // `mk()|`: the empty call answers through its closer — the
    // signature, no active slot (no parameter to ride)
    let (lbl, slot, pieces) = slot_of(&s.sig_in("file:///t/main.rut", src, "mk()", 2, 4));
    assert_eq!(lbl, "function mk() -> int32");
    assert_eq!(slot, None);
    assert!(pieces.is_empty());
}

#[test]
fn method_call_answers_right_after_its_closer() {
    let mut s = S::boot();
    let src = "struct Circle {\n    r: float64;\n\n    function grown(self, k: float64) -> Circle { return self; }\n}\nfunction go() -> Circle {\n    let c = Circle::new(1.0);\n    c.grown()";
    let uri = "file:///t/main.rut";
    // `c.grown()|`: the method's hint survives its closer — `self`
    // never surfaces, the recorded params put the cursor on `k`
    let (lbl, slot, pieces) = slot_of(&s.sig_in(uri, src, "c.grown()", 1, 9));
    assert_eq!(lbl, "function grown(self, k: float64) -> Circle");
    assert_eq!(slot, Some(0), "self never surfaces as a slot");
    assert_eq!(pieces, ["k: float64"]);
}

#[test]
fn the_next_keystroke_past_the_closer_dismisses() {
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    // `g();|`: the `;` typed after the closer is out of the call
    let src = "function g(c: string) -> int32 {\n    return 1;\n}\noffer function main() -> int32 {\n    let x = g();";
    let h = s.sig_in(uri, src, "g();", 1, 4);
    assert!(h.is_null(), "{h}");
    // `f() |`: so is the space
    let src = "function f(a: int32, b: int32) -> int32 {\n    return a;\n}\noffer function main() -> int32 {\n    f() ";
    let h = s.sig_in(uri, src, "f() ", 1, 4);
    assert!(h.is_null(), "{h}");
    // `f(a, b)|`: a COMPLETE call past its closer is silent too — two
    // args for two params leaves no slot (never wrong, never clamped)
    let src = "function f(a: int32, b: int32) -> int32 {\n    return a;\n}\noffer function main() -> int32 {\n    let x = f(1, 2)";
    let h = s.sig_in(uri, src, "f(1, 2)", 1, 7);
    assert!(h.is_null(), "{h}");
}

#[test]
fn nested_call_answers_the_outer_right_after_its_closer() {
    let mut s = S::boot();
    let src = "function inner(a: int32) -> int32 {\n    return a;\n}\nfunction outer(b: int32, c: int32) -> int32 {\n    return b + c;\n}\noffer function main() -> int32 {\n    let r = outer(inner(1))";
    let uri = "file:///t/main.rut";
    // `outer(inner(1))|`: the cursor right after the OUTER closer — the
    // outer call answers (one arg in, still being typed) with the slot
    // past its last arg; the inner call does not leak through
    let (lbl, slot, _) = slot_of(&s.sig_in(uri, src, "outer(inner(1))", 1, 15));
    assert_eq!(lbl, "function outer(b: int32, c: int32) -> int32");
    assert_eq!(slot, Some(1));
}

// ---- method calls: the receiver rule ----

#[test]
fn method_call_through_a_binding_receiver() {
    let mut s = S::boot();
    let src = "struct Circle {\n    r: float64;\n\n    function grown(self, k: float64) -> Circle { return self; }\n}\nfunction go() -> Circle {\n    let c = Circle::new(1.0);\n    return c.grown(2.0);\n}\n";
    let uri = "file:///t/main.rut";
    let (lbl, slot, pieces) = slot_of(&s.sig_at(uri, src, "2.0)", 1));
    assert_eq!(lbl, "function grown(self, k: float64) -> Circle");
    assert_eq!(slot, Some(0), "self never surfaces as a slot");
    assert_eq!(pieces, ["k: float64"]);
    // `new` has no recorded impl fn here (and no body member to
    // read params from) — no help, never a guess
    let h = s.sig_at(uri, src, "1.0);", 1);
    assert!(h.is_null(), "{h}");
}

#[test]
fn own_surface_method_means_no_help() {
    // a member declared in the type's own body (the interface's
    // declared signature) answers the call — FINAL over the impl
    // sweep: the interface's own signature renders (`k: int32`), never
    // the same-named impl fn's (`q: float64` would leak the impl)
    let mut s = S::boot();
    let src = "struct P {\n    public x: int32;\n\n    public function m(self, q: float64) -> int32 { return 0; }\n}\ninterface Draw {\n    function m(self, k: int32) -> int32;\n}\nfunction go(d: Draw) -> int32 {\n    return d.m(1);\n}\n";
    let (lbl, slot, pieces) = slot_of(&s.sig_in("file:///t/main.rut", src, "d.m(1)", 1, 5));
    assert_eq!(lbl, "function m(self, k: int32) -> int32");
    assert_eq!(slot, Some(0), "the interface's own k slot");
    assert_eq!(pieces, ["k: int32"]);
}

#[test]
fn a_primitive_body_member_answers_its_signature() {
    // a member declared in the primitive's own body answers the call:
    // `b.slice(` renders the prelude's declared signature — `self`
    // never surfaces, and the two bounds ride as named slots
    let mut s = S::boot();
    let src = "function go(b: bytes) -> bytes {\n    return b.slice(0, b.length());\n}\n";
    let (lbl, slot, pieces) = slot_of(&s.sig_in("file:///t/main.rut", src, "b.slice(", 1, 9));
    assert_eq!(lbl, "function slice(self, from: int32, to: int32) -> bytes");
    assert_eq!(slot, Some(0));
    assert_eq!(pieces, ["from: int32", "to: int32"]);
}

#[test]
fn chained_receiver_is_an_honest_miss_but_the_first_call_helps() {
    let mut s = S::boot();
    let src = "struct Circle {\n    r: float64;\n\n    function grown(self, k: float64) -> Circle { return self; }\n}\nfunction go(c: Circle) -> float64 {\n    return c.grown(2.0).grown(3.0).r;\n}\n";
    let uri = "file:///t/main.rut";
    // the FIRST grown: a plain-ident receiver — help answers
    let h = s.sig_at(uri, src, "2.0)", 1);
    assert!(!h.is_null(), "{h}");
    // the SECOND grown: its receiver is a `)` (a chained call) — the
    // honest answer is none, never a wrong signature
    let h = s.sig_at(uri, src, "3.0)", 1);
    assert!(h.is_null(), "{h}");
}

// ---- the never-wrong guard ----

#[test]
fn too_many_arguments_means_no_help() {
    let mut s = S::boot();
    let src = "function f(a: int32, b: int32) -> int32 {\n    return a;\n}\noffer function main() -> int32 {\n    let x: int32 = f(1, 2, 3);\n    return x;\n}\n";
    let uri = "file:///t/main.rut";
    // three args for two params — on the third arg there is no slot
    // left: no help, never wrong help
    let h = s.sig_at(uri, src, "3);", 1);
    assert!(h.is_null(), "{h}");
    // but the first two slots still answer honestly
    let h = s.sig_at(uri, src, "1,", 1);
    assert!(!h.is_null(), "{h}");
}

#[test]
fn ambiguous_callee_stays_silent() {
    let mut s = S::boot();
    s.index_file(
        "file:///ws/other/lib.rut",
        "function f(b: string) -> string {\n    return b;\n}\n",
    );
    let src = "function f(a: int32) -> int32 {\n    return a;\n}\nfunction main() -> int32 {\n    let x = f(1);\n    return x;\n}\n";
    let h = s.sig_in("file:///t/main.rut", src, "f(1)", 1, 2);
    assert!(h.is_null(), "{h}");
}

#[test]
fn unknown_callee_stays_silent() {
    let mut s = S::boot();
    let src = "offer function main() -> nil {\n    mystery(1, 2);\n}\n";
    let h = s.sig_at("file:///t/main.rut", src, "1, 2", 1);
    assert!(h.is_null(), "{h}");
}

// ---- f-strings, record literals, and control parens cannot miscount ----

#[test]
fn f_string_commas_do_not_count() {
    let mut s = S::boot();
    let src = "function show(c: string, a: int32, b: int32) -> int32 {\n    return a;\n}\noffer function main() -> int32 {\n    let a = 1;\n    let b = 2;\n    return show(f\"{a}, {b /* , , */}\", 5, 6);\n}\n";
    let uri = "file:///t/main.rut";
    // the f-string carries commas in its literal text and comment — all
    // inside ONE token. If any of them counted, the cursor on `5` would
    // read a later slot instead of slot 1
    let (lbl, slot, _) = slot_of(&s.sig_in(uri, src, ", 5, 6", 1, 2));
    assert_eq!(lbl, "function show(c: string, a: int32, b: int32) -> int32");
    assert_eq!(slot, Some(1));
    // the third real arg
    let (_, slot, _) = slot_of(&s.sig_in(uri, src, "5, 6", 1, 3));
    assert_eq!(slot, Some(2));
}

#[test]
fn record_literal_fields_do_not_count_as_arguments() {
    let mut s = S::boot();
    let src = "struct Point {\n    public x: float64;\n    public y: float64;\n}\nfunction place(p: Point, k: int32) -> float64 {\n    return p.x;\n}\noffer function main() -> float64 {\n    return place(Point { x: 1.0, y: 2.0 }, 3);\n}\n";
    let uri = "file:///t/main.rut";
    // the literal's `y: 2.0` comma is inside `{}` — the cursor on
    // `3` reads slot 1, not slot 2
    let (_, slot, _) = slot_of(&s.sig_in(uri, src, ", 3);", 1, 2));
    assert_eq!(slot, Some(1));
    // and the cursor inside the literal itself reads slot 0 (the
    // literal is the first argument)
    let (_, slot, _) = slot_of(&s.sig_at(uri, src, "1.0, y", 1));
    assert_eq!(slot, Some(0));
}

#[test]
fn a_control_paren_does_not_hide_the_enclosing_call() {
    let mut s = S::boot();
    let src = "function f(a: int32, b: int32) -> int32 {\n    return a;\n}\noffer function main() -> int32 {\n    let x = f(1, if (true) { 2 } else { 3 });\n    return x;\n}\n";
    let uri = "file:///t/main.rut";
    // the cursor on the `if` head (before its paren): the innermost
    // unclosed CALL paren is f's — its `(` is skipped as a non-call
    // and help answers with slot 1
    let (lbl, slot, _) = slot_of(&s.sig_at(uri, src, "if (true)", 1));
    assert_eq!(lbl, "function f(a: int32, b: int32) -> int32");
    assert_eq!(slot, Some(1));
}

// ---- comment chains ride along ----

#[test]
fn doc_lines_render_as_documentation() {
    let mut s = S::boot();
    let src = "// hex digit value\nfunction hex_val(c: string) -> int32 {\n    return 1;\n}\noffer function main() -> int32 {\n    return hex_val(\"a\");\n}\n";
    let h = s.sig_at("file:///t/main.rut", src, "\"a\"", 1);
    assert_eq!(h["activeParameter"], 0, "the first slot: {h}");
    assert_eq!(
        h["signatures"][0]["documentation"]["value"], "hex digit value",
        "{h}"
    );
}

// ---- the keystroke lane: the src rides every call ----

#[test]
fn the_paren_only_the_request_saw_still_answers() {
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    // `f(|)`: the provider fires the instant `(` is typed — the caret
    // sits between the parens the stored doc does not have (no analyze
    // ever ran). The src rides the request, so the query syncs FIRST
    // and answers on the CURRENT text: the stored-lane race is dead.
    let src = "function f(a: int32) -> int32 {\n    return a;\n}\noffer function main() -> int32 {\n    f()\n}\n";
    let (lbl, slot, _) = slot_of(&s.sig_pos(uri, src, (4, 6)));
    assert_eq!(lbl, "function f(a: int32) -> int32");
    assert_eq!(slot, Some(0));
}

// ---- the call-form refusal lane: no call form is helped ----

both_uri_shapes! {
#[test]
fn a_ctor_member_call_with_more_args_than_params_stays_silent() {
    // the never-wrong guard holds on the construction member lane too
    // (v31: `Two::mk(..)` is the braced struct's construction path —
    // the callee is the two-seg member)
    let mut s = S::boot();
    let src = "struct Two {\n    a: int32;\n    b: int32;\n\n    public function mk(a: int32, b: int32) -> Self { return Self { a: a, b: b }; }\n}\noffer function main() -> nil {\n    let t = Two::mk(1, 2, 3);\n}\n";
    let uri = "file:///t/main.rut";
    // three args for two params — on the third there is no slot left
    let h = s.sig_at(uri, src, "3);", 1);
    assert!(h.is_null(), "no slot left: {h}");
    // but the first two slots still answer honestly
    let (lbl, slot, pieces) = slot_of(&s.sig_at(uri, src, "1,", 1));
    assert_eq!(lbl, "public function mk(a: int32, b: int32) -> Self");
    assert_eq!(slot, Some(0));
    assert_eq!(pieces, ["a: int32", "b: int32"]);
}
}

both_uri_shapes! {
#[test]
fn a_no_ctor_struct_callee_stays_silent() {
    // a struct callee has no call form to help with — the mint died
    // with the positional grammar and v31 retired the designation: no
    // help, never wrong help
    let mut s = S::boot();
    let src = "struct Plain {\n    n: int32;\n}\noffer function main() -> nil {\n    let _p = Plain();\n}\n";
    let h = s.sig_in("file:///t/main.rut", src, "Plain(", 1, 5);
    assert!(h.is_null(), "{h}");
}
}

// ---- the unbound member call: `T::m(recv, ..)` ----

#[test]
fn a_member_value_call_shows_the_receiver_as_parameter_one() {
    let mut s = S::boot();
    let src = "struct Bar {\n    n: int32;\n\n    public function g(self, x: string) -> int32 { return self.n; }\n}\nfunction go(b: Bar) -> int32 {\n    return Bar::g(b, \"ab\");\n}\n";
    let uri = "file:///t/main.rut";
    let (lbl, slot, pieces) = slot_of(&s.sig_at(uri, src, "\"ab\"", 1));
    assert_eq!(lbl, "public function g(self, x: string) -> int32");
    assert_eq!(slot, Some(1), "the second argument is `x`");
    assert_eq!(pieces, ["self", "x: string"], "`self` IS argument 1");
    // on the receiver itself: the first slot
    let (_, slot, _) = slot_of(&s.sig_at(uri, src, "b, \"ab\"", 1));
    assert_eq!(slot, Some(0));
    // mid-typing after the receiver: `x`'s slot
    let (_, slot, _) = slot_of(&s.sig_in(uri, src, "Bar::g(b,", 1, 9));
    assert_eq!(slot, Some(1));
}

#[test]
fn a_struct_method_value_call_counts_only_its_params() {
    let mut s = S::boot();
    let src = "struct Bar {\n    n: int32;\n\n    public function mk(n: int32) -> Self { return Self { n: n }; }\n    public function g(self, x: string) -> int32 { return self.n; }\n}\nfunction go() -> nil {\n    let b = Bar::mk(1);\n}\n";
    let (lbl, slot, pieces) = slot_of(&s.sig_at("file:///t/main.rut", src, "1);", 1));
    assert_eq!(lbl, "public function mk(n: int32) -> Self");
    assert_eq!(slot, Some(0));
    assert_eq!(pieces, ["n: int32"], "no receiver slot on a struct method");
    // one argument too many: no slot left, never a clamped answer
    let src = "struct Bar {\n    n: int32;\n\n    public function g(self, x: string) -> int32 { return self.n; }\n}\nfunction go(b: Bar) -> int32 {\n    return Bar::g(b, \"ab\", 3);\n}\n";
    let h = s.sig_at("file:///t/main.rut", src, "3);", 1);
    assert!(h.is_null(), "{h}");
}
