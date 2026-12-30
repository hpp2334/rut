//! `Shape`'s one human text door: leaf names, `?T`, `Future<T>`, tuples
//! and nested shapes; malformed/truncated shapes render a marker instead
//! of panicking or leaking `Debug` internals.

use rut_abi::shape::{
    Node, Shape, TY_BOOL, TY_BYTES, TY_I32, TY_I64, TY_OPAQUE, TY_OPT_STR, TY_STR, TY_U8,
};

fn assert_no_internals(text: &str) {
    assert!(!text.contains("Shape {"), "{text}");
    assert!(!text.contains("TypeId("), "{text}");
    assert!(!text.contains("nodes:"), "{text}");
    assert!(!text.contains("Elem("), "{text}");
}

#[test]
fn display_leaf_names_cover_nil_and_primitives() {
    for (shape, want) in [
        (Shape::nil(), "nil"),
        (Shape::elem(TY_U8), "u8"),
        (Shape::elem(TY_BOOL), "bool"),
        (Shape::elem(TY_STR), "str"),
        (Shape::elem(TY_I32), "i32"),
        (Shape::elem(TY_I64), "i64"),
        (Shape::elem(TY_OPAQUE), "opaque"),
        (Shape::elem(TY_BYTES), "bytes"),
    ] {
        let text = shape.to_string();
        assert_eq!(text, want);
        assert_no_internals(&text);
    }
}

#[test]
fn display_optional_uses_question_prefix() {
    assert_eq!(Shape::elem(TY_OPT_STR).to_string(), "?str");
    assert_eq!(Shape::opt(Shape::elem(TY_STR)).to_string(), "?str");
    assert_eq!(Shape::opt(Shape::elem(TY_OPAQUE)).to_string(), "?opaque");
    assert_eq!(Shape::opt(Shape::elem(TY_I32)).to_string(), "?i32");
}

#[test]
fn display_tuple_consumes_its_nodes() {
    let tuple = Shape::tuple(&[Shape::elem(TY_I32), Shape::elem(TY_STR)]);
    assert_eq!(tuple.to_string(), "(i32, str)");
    let nested = Shape::tuple(&[
        Shape::elem(TY_I32),
        Shape::opt(Shape::elem(TY_I64)),
        Shape::tuple(&[Shape::elem(TY_BOOL), Shape::elem(TY_OPAQUE)]),
    ]);
    let text = nested.to_string();
    assert_eq!(text, "(i32, ?i64, (bool, opaque))");
    assert_no_internals(&text);
}

#[test]
fn display_future_wraps_inner_shape() {
    assert_eq!(
        Shape::future(Shape::elem(TY_I32)).to_string(),
        "Future<i32>"
    );
    assert_eq!(
        Shape::future(Shape::opt(Shape::elem(TY_STR))).to_string(),
        "Future<?str>"
    );
    let nested = Shape::tuple(&[
        Shape::future(Shape::elem(TY_I32)),
        Shape::opt(Shape::elem(TY_BYTES)),
    ]);
    let text = nested.to_string();
    assert_eq!(text, "(Future<i32>, ?bytes)");
    assert_no_internals(&text);
}

#[test]
fn display_malformed_shapes_render_a_marker_without_panicking() {
    // Unknown leaf id.
    let unknown = Shape::from_bytes(&[0, 99, 0, 0, 0]).expect("wire shape");
    assert_eq!(unknown.to_string(), "<bad shape>");
    // Truncated Opt/Future/Tuple payloads.
    for bytes in [
        vec![1],
        vec![2],
        vec![3, 2],
        vec![3, 1],
        vec![3, 2, 0, 1, 0, 0, 0],
    ] {
        let bad = Shape::from_bytes(&bytes).expect("wire shape");
        let text = bad.to_string();
        assert_eq!(text, "<bad shape>", "{bytes:?}");
        assert_no_internals(&text);
    }
    // Trailing nodes past one root shape.
    let from_wire = Shape::from_bytes(&[0, 7, 0, 0, 0, 0, 1, 0, 0, 0]).expect("wire shape");
    assert_eq!(from_wire.to_string(), "<bad shape>");
    // A malformed wire roundtrip keeps the internal node list usable.
    let bad = Shape::from_bytes(&[1]).expect("wire shape");
    assert_eq!(bad.nodes(), &[Node::Opt]);
}
