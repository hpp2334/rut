//! The `impl` head clause's formatter round trip: `struct Name ..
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
            "struct P impl Shape, Serializable {\n    x: f64;\n}\n",
            "struct P impl Shape, Serializable {",
        ),
        (
            "struct S impl Marker {\n    x: i32;\n}\n",
            "struct S impl Marker {",
        ),
        (
            "struct VeryLongClassNameForBreakTesting impl ReallyLongInterfaceNameOne, ReallyLongInterfaceNameTwo, ReallyLongInterfaceNameThree {\n    x: i32;\n}\n",
            "struct VeryLongClassNameForBreakTesting impl ReallyLongInterfaceNameOne, ReallyLongInterfaceNameTwo, ReallyLongInterfaceNameThree {",
        ),
    ] {
        let out = fmt(src);
        assert!(out.contains(head), "{src}: the head survives flat: {out:?}");
        let again = fmt(&out);
        assert_eq!(out, again, "{src}: idempotent");
    }
}

#[test]
fn newtype_impl_list_round_trips() {
    let out = fmt("struct J(i64) impl Encode, Decode;\n");
    assert!(
        out.contains("struct J(i64) impl Encode, Decode;"),
        "the clause follows the wrapped type: {out:?}"
    );

    let out = fmt("struct W(str) impl Enc { pub fn e(self) -> nil { } }\n");
    assert!(
        out.contains("struct W(str) impl Enc {"),
        "the method-only body follows the clause: {out:?}"
    );
    let again = fmt(&out);
    assert_eq!(out, again, "idempotent");
}

#[test]
fn impl_list_comments_survive() {
    let src = "struct P impl // the contract\n    Shape /* marker */, Enc {\n    x: i32;\n}\n";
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
    assert!(
        !out.contains("impl\n\n"),
        "no blank line between `impl` and its first comment: {out:?}"
    );
    // the second pass is a no-op — comments never settle into new layout
    let again = fmt(&out);
    assert_eq!(out, again, "comment layout is stable: {out:?} / {again:?}");
}

#[test]
fn impl_clause_trailing_line_comments_reparse() {
    // every trailing `//` shape — after a comma, before a comma, before
    // the body, before a newtype `;` — must print text that parses clean
    // and is a fixed point
    for src in [
        "struct P impl A, // c\n    B { x: i32; }\n",
        "struct P impl A // c\n    , B { x: i32; }\n",
        "struct P impl X // c\n{ x: i32; }\n",
        "struct J(i64) impl X // c\n;\n",
    ] {
        let out = fmt(src);
        rut_ast::parser::parse(out.clone(), Mode::Impl).unwrap_or_else(|d| {
            panic!("{src}: the formatted text does not parse clean: {d:?}\n{out}")
        });
        assert!(out.contains("// c"), "{src}: comment survives: {out:?}");
        let again = fmt(&out);
        assert_eq!(
            out, again,
            "{src}: trailing-comment layout is stable\nfirst:\n{out}\nsecond:\n{again}"
        );
    }
}

#[test]
fn impl_clause_comments_keep_their_source_position() {
    // the clause drain is bounded by the next entry and the head end: a
    // trailing comment after the last entry, the body, or the `;` stays
    // where it was written instead of jumping before an earlier token
    for (src, after, before) in [
        (
            "struct P impl X, Y { x: i32; } // after\n",
            "} // after",
            "X, // after",
        ),
        (
            "struct P impl X, Y // c\n{ x: i32; }\n",
            "Y // c",
            "X, // c",
        ),
        (
            "struct P impl X { x: i32; } /* after */\n",
            "} /* after */",
            "{ /* after */",
        ),
        (
            "struct J(i64) impl X; // after\n",
            "; // after",
            "X // after",
        ),
    ] {
        let out = fmt(src);
        rut_ast::parser::parse(out.clone(), Mode::Impl).unwrap_or_else(|d| {
            panic!("{src}: the formatted text does not parse clean: {d:?}\n{out}")
        });
        assert!(
            out.contains(after),
            "{src}: comment stays after `{after}`: {out:?}"
        );
        assert!(
            !out.contains(before),
            "{src}: comment must not jump before `{before}`: {out:?}"
        );
        let again = fmt(&out);
        assert_eq!(
            out, again,
            "{src}: positional comment layout is stable\nfirst:\n{out}\nsecond:\n{again}"
        );
    }
}

#[test]
fn impl_list_is_idempotent() {
    for src in [
        "struct A impl X, Y, Z { }\nstruct B impl Q { n: i32; }\n",
        "struct C impl pulse::Flow<E> { e: E; }\n",
        "struct VeryLongClassNameForBreakTesting impl ReallyLongInterfaceNameOne, ReallyLongInterfaceNameTwo, ReallyLongInterfaceNameThree {\n    x: i32;\n}\n",
        "struct P impl // the contract\n    Shape /* marker */, Enc {\n    x: i32;\n}\n",
        "struct J(i64) impl ReallyLongInterfaceNameOne, ReallyLongInterfaceNameTwo, ReallyLongInterfaceNameThree;\n",
    ] {
        let once = fmt(src);
        let twice = fmt(&once);
        assert_eq!(once, twice, "{src}: idempotent\nfirst:\n{once}\nsecond:\n{twice}");
        if src.contains("VeryLongClassNameForBreakTesting") || src.contains("struct J") {
            assert!(
                once.lines().next().unwrap_or("").contains("impl ReallyLongInterfaceNameOne"),
                "a long clause stays flat: {once:?}"
            );
        }
    }
}
