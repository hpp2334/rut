//! The shaped host contract (L5): a host signature's STRUCTURAL
//! spelling. A host row's annotation lowers to a [`Shape`], the Rust
//! binding's shape derives one from its own types, and the boot join
//! compares shapes — no host signature ever names an anonymous type by
//! id (no id is derived or fixed; the row lowering runs where no
//! checker is).
//!
//! A [`Shape`] is a flat prefix array of at most [`SHAPE_CAP`]
//! [`Node`]s: `Elem(TypeId)` (a crossing element's boot id), `Opt`
//! (the `?` of the next node), `Future` (the `Future<..>` of the next
//! node), `Tuple(u8)` (the next *n* nodes). It is `Copy` and
//! const-constructible ([`Shape::elem`], [`Shape::opt`],
//! [`Shape::future`], [`Shape::tuple`]), so `register!` still derives
//! the signature from the Rust shape with no heap.
//!
//! ```ignore
//! use rut_ir::types::{Shape, TY_I32, TY_I64};
//! // `(i32, ?i64)` — three nodes, the prefix order:
//! let s = Shape::tuple(&[Shape::elem(TY_I32), Shape::opt(Shape::elem(TY_I64))]);
//! assert_eq!(s.nodes().len(), 1 + 1 + 2);
//! assert!(s.nodes().len() <= rut_ir::types::SHAPE_CAP);
//! ```
//!
//! The limits are stated once and enforced on both sides (L5b): `?` is
//! one level deep and never over `nil` — the binding side panics in
//! const evaluation right here — a tuple has 1..=8 elements, and the
//! whole shape is at most 16 nodes. The rut side refuses the same
//! shapes at their spans (`rut_compiler::host`).

use super::prim::TypeId;

/// One node of a host signature's shape, prefix-encoded.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Node {
    /// a crossing element's boot id (a primitive, `str`, `bytes`,
    /// `opaque` — or the leading `u32` of a generic row's wire)
    Elem(TypeId),
    /// the `?` of the NEXT node (exactly one — never an `Opt` itself)
    Opt,
    /// the `Future<..>` of the NEXT node (exactly one — never over a
    /// tuple)
    Future,
    /// a tuple of the NEXT *n* nodes
    Tuple(u8),
}

/// The most nodes one shape may spell.
pub const SHAPE_CAP: usize = 16;

/// The node every constructor fills the unwritten tail with — never
/// read (`nodes()` cuts at `len`), but it keeps `PartialEq`'s whole-
/// array compare exactly logical equality: two shapes are equal iff
/// they were built equal.
const FILL: Node = Node::Opt;

/// A host signature's shape: `nodes[..len]` in prefix order — an
/// element, `?` of a shape, or a tuple of shapes. Copy and
/// const-constructible: `register!` derives it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shape {
    nodes: [Node; SHAPE_CAP],
    len: u8,
}

impl Shape {
    /// One crossing element.
    pub const fn elem(ty: TypeId) -> Shape {
        Shape {
            nodes: [Node::Elem(ty); SHAPE_CAP],
            len: 1,
        }
    }

    /// `?inner`; panics in const evaluation when `inner` carries an
    /// `Opt` node or a `nil` leaf — the binding-side mirror of the row
    /// rule (L5b).
    pub const fn opt(inner: Shape) -> Shape {
        let mut i = 0;
        while i < inner.len as usize {
            match inner.nodes[i] {
                // the `?` is one level deep — `??T` never spells here
                Node::Opt => panic!("the `?` in a host signature is one level deep"),
                // no `?nil` lane: a host signature never options nil
                Node::Elem(t) if t.as_bits() == super::TY_NIL.as_bits() => {
                    panic!("`?nil` has no lane — a host signature never options nil")
                }
                Node::Future => panic!("the `?` in a host signature never options a future"),
                Node::Elem(_) | Node::Tuple(_) => {}
            }
            i += 1;
        }
        if inner.len as usize + 1 > SHAPE_CAP {
            panic!("a host signature is at most 16 nodes");
        }
        let mut nodes = [FILL; SHAPE_CAP];
        nodes[0] = Node::Opt;
        i = 0;
        while i < inner.len as usize {
            nodes[i + 1] = inner.nodes[i];
            i += 1;
        }
        Shape {
            nodes,
            len: inner.len + 1,
        }
    }

    /// `Future<inner>`; panics in const evaluation when `inner` carries
    /// a `Future` node or a tuple — a host future answers one crossing
    /// shape (the binding-side mirror of the row rule).
    pub const fn future(inner: Shape) -> Shape {
        let mut i = 0;
        while i < inner.len as usize {
            match inner.nodes[i] {
                // the `Future<..>` is one level deep — `Future<Future<T>>`
                // never spells here
                Node::Future => panic!("the `Future<..>` in a host signature is one level deep"),
                // a host future answers one crossing shape, never a tuple
                Node::Tuple(_) => panic!("a host signature never futures a tuple"),
                Node::Elem(_) | Node::Opt => {}
            }
            i += 1;
        }
        if inner.len as usize + 1 > SHAPE_CAP {
            panic!("a host signature is at most 16 nodes");
        }
        let mut nodes = [FILL; SHAPE_CAP];
        nodes[0] = Node::Future;
        i = 0;
        while i < inner.len as usize {
            nodes[i + 1] = inner.nodes[i];
            i += 1;
        }
        Shape {
            nodes,
            len: inner.len + 1,
        }
    }

    /// 1..=8 parts; panics in const evaluation past that or past
    /// [`SHAPE_CAP`].
    pub const fn tuple(parts: &[Shape]) -> Shape {
        if parts.is_empty() {
            panic!("a tuple in a host signature has at least 1 element");
        }
        if parts.len() > 8 {
            panic!("a tuple in a host signature has at most 8 elements");
        }
        let mut total = 1usize;
        let mut p = 0;
        while p < parts.len() {
            total += parts[p].len as usize;
            p += 1;
        }
        if total > SHAPE_CAP {
            panic!("a host signature is at most 16 nodes");
        }
        let mut nodes = [FILL; SHAPE_CAP];
        nodes[0] = Node::Tuple(parts.len() as u8);
        let mut at = 1usize;
        p = 0;
        while p < parts.len() {
            let mut i = 0;
            while i < parts[p].len as usize {
                nodes[at] = parts[p].nodes[i];
                at += 1;
                i += 1;
            }
            p += 1;
        }
        Shape {
            nodes,
            len: total as u8,
        }
    }

    /// The shape's nodes, in prefix order — `len` of them.
    pub fn nodes(&self) -> &[Node] {
        &self.nodes[..self.len as usize]
    }
}
