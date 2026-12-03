//! The `impl` head clause's formatter round trip: `class/struct Name ..
//! impl A, B` prints between the head (or the newtype `(T)`) and the
//! body/terminator, comments survive, and re-formatting is idempotent.

use rut_ast::parser::Mode;
use rut_fmt::format;

fn fmt(src: &str) -> String {
    format(src, Mode::Impl, &rut_fmt::Style::default()).expect("formats")
}

#[test]
fn class_struct_impl_list_round_trips() {
    for (src, head) in [
        (
            "class P impl Shape, Serializable {\n    x: f64;\n}\n",
            "class P impl Shape, Serializable {",
        ),
        (
            "struct S impl Marker {\n    x: i32;\n}\n",
            "struct S impl Marker {",
        ),
    ] {
        let out = fmt(src);
        assert!(out.contains(head), "{src}: the head survives: {out:?}");
        let again = fmt(&out);
        assert_eq!(out, again, "{src}: idempotent");
    }
}

#[test]
fn newtype_impl_list_round_trips() {
    let out = fmt("class J(i64) impl Encode, Decode;\n");
    assert!(
        out.contains("class J(i64) impl Encode, Decode;"),
        "the clause follows the wrapped type: {out:?}"
    );

    let out = fmt("class W(str) impl Enc { pub fn e(self) -> nil { } }\n");
    assert!(
        out.contains("class W(str) impl Enc {"),
        "the method-only body follows the clause: {out:?}"
    );
    let again = fmt(&out);
    assert_eq!(out, again, "idempotent");
}

#[test]
fn impl_list_comments_survive() {
    let src = "class P impl // the contract\n    Shape /* marker */, Enc {\n    x: i32;\n}\n";
    let out = fmt(src);
    assert!(
        out.contains("the contract"),
        "leading comment lost: {out:?}"
    );
    assert!(
        out.contains("marker"),
        "between-types comment lost: {out:?}"
    );
    assert!(out.contains("Shape") && out.contains("Enc"), "{out:?}");
    // a second pass never drops them either (layout may settle)
    let again = fmt(&out);
    assert!(again.contains("the contract") && again.contains("marker"));
    assert!(again.contains("Shape") && again.contains("Enc"));
}

#[test]
fn impl_list_is_idempotent() {
    for src in [
        "class A impl X, Y, Z { }\nstruct B impl Q { n: i32; }\n",
        "class C impl pulse::Flow<E> { e: E; }\n",
    ] {
        let once = fmt(src);
        let twice = fmt(&once);
        assert_eq!(once, twice, "{src}: idempotent");
    }
}
