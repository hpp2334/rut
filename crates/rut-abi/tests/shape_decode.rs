//! `Shape` node decode and host-shape limit helpers live in `rut-abi`:
//! `Shape::from_nodes` is fallible over the node cap, leaf ids, one-level
//! `?`/`Future` rules and tuple arity; `Shape::answer_inner` strips one
//! leading `Future` wrapper.

use rut_abi::shape::{
    Node, Shape, MAX_TUPLE_ELEMS, SHAPE_CAP, TY_INT32, TY_NIL, TY_OPAQUE, TY_STRING, TY_UINT32,
};

#[test]
fn from_nodes_decodes_every_valid_shape() {
    let elem = Shape::from_nodes(&[Node::Elem(TY_INT32)]).expect("elem shape");
    assert_eq!(elem, Shape::elem(TY_INT32));
    let opt = Shape::from_nodes(&[Node::Opt, Node::Elem(TY_STRING)]).expect("opt shape");
    assert_eq!(opt, Shape::opt(Shape::elem(TY_STRING)));
    let future = Shape::from_nodes(&[Node::Future, Node::Elem(TY_UINT32)]).expect("future shape");
    assert_eq!(future, Shape::future(Shape::elem(TY_UINT32)));
    let tuple = Shape::from_nodes(&[
        Node::Tuple(2),
        Node::Elem(TY_INT32),
        Node::Opt,
        Node::Elem(TY_OPAQUE),
    ])
    .expect("tuple shape");
    assert_eq!(
        tuple,
        Shape::tuple(&[Shape::elem(TY_INT32), Shape::opt(Shape::elem(TY_OPAQUE))])
    );
    // A valid shape at the 16-node cap still decodes.
    let mut nodes = vec![Node::Tuple(8)];
    nodes.extend(std::iter::repeat_n(Node::Elem(TY_INT32), 7));
    nodes.push(Node::Tuple(7));
    nodes.extend(std::iter::repeat_n(Node::Elem(TY_STRING), 7));
    assert_eq!(nodes.len(), SHAPE_CAP);
    assert!(Shape::from_nodes(&nodes).is_some());
}

#[test]
fn from_nodes_refuses_malformed_or_over_limit_nodes() {
    assert_eq!(Shape::from_nodes(&[]), None);
    assert_eq!(
        Shape::from_nodes(&[Node::Elem(TY_INT32), Node::Elem(TY_STRING)]),
        None
    );
    assert_eq!(Shape::from_nodes(&[Node::Opt]), None);
    assert_eq!(Shape::from_nodes(&[Node::Future]), None);
    assert_eq!(Shape::from_nodes(&[Node::Tuple(0)]), None);
    assert_eq!(Shape::from_nodes(&[Node::Tuple(1)]), None);
    assert_eq!(
        Shape::from_nodes(&[Node::Tuple(MAX_TUPLE_ELEMS as u8 + 1)]),
        None
    );
    // one-level rules
    assert_eq!(
        Shape::from_nodes(&[Node::Opt, Node::Opt, Node::Elem(TY_INT32)]),
        None
    );
    assert_eq!(Shape::from_nodes(&[Node::Opt, Node::Elem(TY_NIL)]), None);
    assert_eq!(
        Shape::from_nodes(&[Node::Opt, Node::Future, Node::Elem(TY_INT32)]),
        None
    );
    assert_eq!(
        Shape::from_nodes(&[Node::Future, Node::Future, Node::Elem(TY_INT32)]),
        None
    );
    assert_eq!(
        Shape::from_nodes(&[Node::Future, Node::Tuple(1), Node::Elem(TY_INT32)]),
        None
    );
    // unknown leaf id
    let unknown = rut_abi::shape::TypeId::from_bits(99);
    assert_eq!(Shape::from_nodes(&[Node::Elem(unknown)]), None);
    // node cap
    let mut over = vec![Node::Opt; SHAPE_CAP + 1];
    over[SHAPE_CAP] = Node::Elem(TY_INT32);
    assert_eq!(Shape::from_nodes(&over), None);
    assert!(!Shape::within_node_cap(SHAPE_CAP + 1));
    assert!(Shape::within_node_cap(SHAPE_CAP));
    assert!(Shape::tuple_len_ok(1));
    assert!(Shape::tuple_len_ok(MAX_TUPLE_ELEMS));
    assert!(!Shape::tuple_len_ok(0));
    assert!(!Shape::tuple_len_ok(MAX_TUPLE_ELEMS + 1));
}

#[test]
fn answer_inner_strips_one_future_and_rejects_malformed() {
    let plain = Shape::tuple(&[Shape::elem(TY_INT32), Shape::opt(Shape::elem(TY_STRING))]);
    assert!(plain.has_tuple_node());
    assert_eq!(plain.answer_inner(), Some((plain, false)));
    let future = Shape::future(Shape::elem(TY_INT32));
    assert!(future.is_future());
    assert_eq!(future.answer_inner(), Some((Shape::elem(TY_INT32), true)));
    let future_opt = Shape::future(Shape::opt(Shape::elem(TY_STRING)));
    assert_eq!(
        future_opt.answer_inner(),
        Some((Shape::opt(Shape::elem(TY_STRING)), true))
    );
    // Shape::from_bytes accepts the raw node list; a Future with no inner
    // fails the fallible answer decode rather than panicking.
    let bare_future = Shape::from_bytes(&[2]).expect("wire shape");
    assert_eq!(bare_future.answer_inner(), None);
}
