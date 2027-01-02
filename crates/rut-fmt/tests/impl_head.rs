//! The `implement` head clause's formatter round trip: `struct Name ..
//! implement A, B` prints between the head and the body/terminator,
//! comments survive, and re-formatting is idempotent.

use rut_ast::Interner;
use rut_fmt::format;

fn fmt(src: &str) -> String {
    format(src, &rut_fmt::Style::default()).expect("formats")
}

#[test]
fn class_struct_impl_list_round_trips() {
    for (src, head) in [
        (
            "struct P implement Shape, Serializable {\n    x: float64;\n}\n",
            "struct P implement Shape, Serializable {",
        ),
        (
            "struct S implement Marker {\n    x: int32;\n}\n",
            "struct S implement Marker {",
        ),
        (
            "struct VeryLongClassNameForBreakTesting implement ReallyLongInterfaceNameOne, ReallyLongInterfaceNameTwo, ReallyLongInterfaceNameThree {\n    x: int32;\n}\n",
            "struct VeryLongClassNameForBreakTesting implement ReallyLongInterfaceNameOne, ReallyLongInterfaceNameTwo, ReallyLongInterfaceNameThree {",
        ),
    ] {
        let out = fmt(src);
        assert!(out.contains(head), "{src}: the head survives flat: {out:?}");
        let again = fmt(&out);
        assert_eq!(out, again, "{src}: idempotent");
    }
}

#[test]
fn one_field_impl_list_round_trips() {
    let out = fmt("struct J implement Encode, Decode { inner: int64; }\n");
    assert!(
        out.contains("struct J implement Encode, Decode {"),
        "the clause follows the head: {out:?}"
    );

    let out = fmt("struct W implement Enc { inner: string; public function e(self) -> nil { } }\n");
    assert!(
        out.contains("struct W implement Enc {"),
        "the body follows the clause: {out:?}"
    );
    let again = fmt(&out);
    assert_eq!(out, again, "idempotent");
}

#[test]
fn impl_list_comments_survive() {
    let src =
        "struct P implement // the contract\n    Shape /* marker */, Enc {\n    x: int32;\n}\n";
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
        "no blank line between `implement` and its first comment: {out:?}"
    );
    // the second pass is a no-op — comments never settle into new layout
    let again = fmt(&out);
    assert_eq!(out, again, "comment layout is stable: {out:?} / {again:?}");
}

#[test]
fn impl_clause_trailing_line_comments_reparse() {
    // every trailing `//` shape — after a comma, before a comma, before
    // the body — must print text that parses clean
    // and is a fixed point
    for src in [
        "struct P implement A, // c\n    B { x: int32; }\n",
        "struct P implement A // c\n    , B { x: int32; }\n",
        "struct P implement X // c\n{ x: int32; }\n",
    ] {
        let out = fmt(src);
        if let Some(d) = rut_ast::Doc::parse(out.clone(), &mut Interner::new())
            .ast()
            .errors()
            .first()
        {
            panic!("{src}: the formatted text does not parse clean: {d:?}\n{out}");
        }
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
            "struct P implement X, Y { x: int32; } // after\n",
            "} // after",
            "X, // after",
        ),
        (
            "struct P implement X, Y // c\n{ x: int32; }\n",
            "Y // c",
            "X, // c",
        ),
        (
            "struct P implement X { x: int32; } /* after */\n",
            "} /* after */",
            "{ /* after */",
        ),
    ] {
        let out = fmt(src);
        if let Some(d) = rut_ast::Doc::parse(out.clone(), &mut Interner::new())
            .ast()
            .errors()
            .first()
        {
            panic!("{src}: the formatted text does not parse clean: {d:?}\n{out}");
        }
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
fn comments_inside_the_impl_body_do_not_escape_the_clause_drain() {
    let src = "struct P implement Shape { // [body open]\n    // [body note]\n    x: int32;\n} // [decl tail]\nfunction g() { }\n";
    let out = fmt(src);
    let body_open = out.find("[body open]").expect("body open marker");
    let body_note = out.find("[body note]").expect("body note marker");
    let decl_tail = out.find("[decl tail]").expect("decl tail marker");
    let g = out.find("function g()").expect("next item");
    assert!(
        body_open < body_note && body_note < decl_tail && decl_tail < g,
        "{out}"
    );
    assert!(out.contains("{ // [body open]"), "{out}");
    assert!(out.contains("} // [decl tail]"), "{out}");
    let again = fmt(&out);
    assert_eq!(out, again, "idempotent: {out:?} / {again:?}");
}

#[test]
fn impl_list_is_idempotent() {
    for src in [
        "struct A implement X, Y, Z { }\nstruct B implement Q { n: int32; }\n",
        "struct C implement pulse::Flow<E> { e: E; }\n",
        "struct VeryLongClassNameForBreakTesting implement ReallyLongInterfaceNameOne, ReallyLongInterfaceNameTwo, ReallyLongInterfaceNameThree {\n    x: int32;\n}\n",
        "struct P implement // the contract\n    Shape /* marker */, Enc {\n    x: int32;\n}\n",
        "struct J implement ReallyLongInterfaceNameOne, ReallyLongInterfaceNameTwo, ReallyLongInterfaceNameThree { inner: int64; }\n",
    ] {
        let once = fmt(src);
        let twice = fmt(&once);
        assert_eq!(once, twice, "{src}: idempotent\nfirst:\n{once}\nsecond:\n{twice}");
        if src.contains("VeryLongClassNameForBreakTesting") || src.contains("struct J") {
            assert!(
                once.lines().next().unwrap_or("").contains("implement ReallyLongInterfaceNameOne"),
                "a long clause stays flat: {once:?}"
            );
        }
    }
}
