//! `Shape`'s one human text door: leaf names, `?T`, `Future<T>`, tuples
//! and nested shapes; malformed/truncated shapes render a marker instead
//! of panicking or leaking `Debug` internals.

use rut_abi::shape::{
    Node, Shape, TY_BOOLEAN, TY_BYTES, TY_ERR, TY_FLOAT32, TY_FLOAT64, TY_INT16, TY_INT32,
    TY_INT64, TY_INT8, TY_NIL, TY_OPAQUE, TY_OPT_STRING, TY_STRING, TY_UINT16, TY_UINT32,
    TY_UINT64, TY_UINT8,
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
        (Shape::elem(TY_UINT8), "uint8"),
        (Shape::elem(TY_UINT16), "uint16"),
        (Shape::elem(TY_UINT32), "uint32"),
        (Shape::elem(TY_UINT64), "uint64"),
        (Shape::elem(TY_INT8), "int8"),
        (Shape::elem(TY_INT16), "int16"),
        (Shape::elem(TY_INT32), "int32"),
        (Shape::elem(TY_INT64), "int64"),
        (Shape::elem(TY_FLOAT32), "float32"),
        (Shape::elem(TY_FLOAT64), "float64"),
        (Shape::elem(TY_BOOLEAN), "boolean"),
        (Shape::elem(TY_STRING), "string"),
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
    assert_eq!(Shape::elem(TY_OPT_STRING).to_string(), "?string");
    assert_eq!(Shape::opt(Shape::elem(TY_STRING)).to_string(), "?string");
    assert_eq!(Shape::opt(Shape::elem(TY_OPAQUE)).to_string(), "?opaque");
    assert_eq!(Shape::opt(Shape::elem(TY_INT32)).to_string(), "?int32");
    assert_eq!(Shape::opt(Shape::elem(TY_BOOLEAN)).to_string(), "?boolean");
    assert_eq!(Shape::opt(Shape::elem(TY_UINT8)).to_string(), "?uint8");
}

#[test]
fn display_tuple_consumes_its_nodes() {
    let tuple = Shape::tuple(&[Shape::elem(TY_INT32), Shape::elem(TY_STRING)]);
    assert_eq!(tuple.to_string(), "(int32, string)");
    let nested = Shape::tuple(&[
        Shape::elem(TY_INT32),
        Shape::opt(Shape::elem(TY_INT64)),
        Shape::tuple(&[Shape::elem(TY_BOOLEAN), Shape::elem(TY_OPAQUE)]),
    ]);
    let text = nested.to_string();
    assert_eq!(text, "(int32, ?int64, (boolean, opaque))");
    assert_no_internals(&text);
}

#[test]
fn display_future_wraps_inner_shape() {
    assert_eq!(
        Shape::future(Shape::elem(TY_INT32)).to_string(),
        "Future<int32>"
    );
    assert_eq!(
        Shape::future(Shape::opt(Shape::elem(TY_STRING))).to_string(),
        "Future<?string>"
    );
    let nested = Shape::tuple(&[
        Shape::future(Shape::elem(TY_FLOAT64)),
        Shape::opt(Shape::elem(TY_BYTES)),
    ]);
    let text = nested.to_string();
    assert_eq!(text, "(Future<float64>, ?bytes)");
    assert_no_internals(&text);
}

#[test]
fn display_array_and_map_use_rut_source_spelling() {
    assert_eq!(Shape::array(Shape::elem(TY_STRING)).to_string(), "[string]");
    assert_eq!(Shape::array(Shape::elem(TY_INT32)).to_string(), "[int32]");
    assert_eq!(
        Shape::array(Shape::elem(TY_BOOLEAN)).to_string(),
        "[boolean]"
    );
    assert_eq!(
        Shape::array(Shape::elem(TY_FLOAT64)).to_string(),
        "[float64]"
    );
    assert_eq!(
        Shape::map(Shape::elem(TY_STRING), Shape::elem(TY_INT32)).to_string(),
        "map<string, int32>"
    );
    assert_eq!(
        Shape::map(Shape::elem(TY_BYTES), Shape::elem(TY_BOOLEAN)).to_string(),
        "map<bytes, boolean>"
    );
    assert_eq!(
        Shape::map(Shape::elem(TY_BOOLEAN), Shape::elem(TY_INT32)).to_string(),
        "map<boolean, int32>"
    );
    let nested = Shape::array(Shape::map(
        Shape::elem(TY_STRING),
        Shape::array(Shape::elem(TY_INT32)),
    ));
    assert_eq!(nested.to_string(), "[map<string, [int32]>]");
    let opt = Shape::opt(Shape::array(Shape::elem(TY_STRING)));
    assert_eq!(opt.to_string(), "?[string]");
    let opt_map = Shape::opt(Shape::map(Shape::elem(TY_STRING), Shape::elem(TY_INT32)));
    assert_eq!(opt_map.to_string(), "?map<string, int32>");
    let params = Shape::tuple(&[
        Shape::array(Shape::elem(TY_STRING)),
        Shape::map(Shape::elem(TY_STRING), Shape::elem(TY_INT32)),
    ]);
    let text = params.to_string();
    assert_eq!(text, "([string], map<string, int32>)");
    assert_no_internals(&text);
}

#[test]
fn display_rejects_map_with_non_admitted_key_leaf() {
    for bad_key in [
        Shape::elem(TY_NIL),
        Shape::elem(TY_FLOAT32),
        Shape::elem(TY_FLOAT64),
        Shape::elem(TY_OPAQUE),
        Shape::elem(TY_ERR),
        Shape::opt(Shape::elem(TY_STRING)),
        Shape::tuple(&[Shape::elem(TY_INT32), Shape::elem(TY_STRING)]),
    ] {
        let refused = std::panic::catch_unwind(|| Shape::map(bad_key, Shape::elem(TY_INT32)));
        assert!(refused.is_err(), "{bad_key:?}");
    }
    // A malformed wire map with a non-admitted key renders the marker.
    let (mut bytes, n) = Shape::map(Shape::elem(TY_STRING), Shape::elem(TY_INT32)).to_bytes();
    bytes[2..6].copy_from_slice(&TY_FLOAT32.as_bits().to_le_bytes());
    let wire_map = Shape::from_bytes(&bytes[..n]).expect("wire map");
    assert_eq!(wire_map.to_string(), "<bad shape>");
}

#[test]
fn display_malformed_shapes_render_a_marker_without_panicking() {
    // Unknown leaf id.
    let unknown = Shape::from_bytes(&[0, 99, 0, 0, 0]).expect("wire shape");
    assert_eq!(unknown.to_string(), "<bad shape>");
    // Truncated Opt/Future/Tuple/Array/Map payloads.
    for bytes in [
        vec![1],
        vec![2],
        vec![3, 2],
        vec![3, 1],
        vec![3, 2, 0, 1, 0, 0, 0],
        vec![4],
        vec![5],
        vec![5, 0, 12, 0, 0, 0],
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
