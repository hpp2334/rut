//! Value shapes and leaf ids — the flat prefix encoding shared by the
//! compiler, host demand rows, provider descriptors, engines and runtime.
//!
//! The representation is the one the old type-table Shape used: a
//! fixed `[Node; SHAPE_CAP]` prefix array plus a `len` byte. The leaf ids
//! are the boot type-row ids (0..=29), pinned numerically here so compiler
//! conversion is a direct `from_bits`/`as_bits` mapping with no second
//! table.

/// A type row's raw boot id.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
#[repr(transparent)]
pub struct TypeId(pub u32);

impl TypeId {
    #[inline]
    pub const fn from_bits(bits: u32) -> TypeId {
        TypeId(bits)
    }
    #[inline]
    pub const fn as_bits(self) -> u32 {
        self.0
    }
}

pub const TY_NIL: TypeId = TypeId(0);
pub const TY_UINT8: TypeId = TypeId(1);
pub const TY_UINT16: TypeId = TypeId(2);
pub const TY_UINT32: TypeId = TypeId(3);
pub const TY_UINT64: TypeId = TypeId(4);
pub const TY_INT8: TypeId = TypeId(5);
pub const TY_INT16: TypeId = TypeId(6);
pub const TY_INT32: TypeId = TypeId(7);
pub const TY_INT64: TypeId = TypeId(8);
pub const TY_FLOAT32: TypeId = TypeId(9);
pub const TY_FLOAT64: TypeId = TypeId(10);
pub const TY_BOOLEAN: TypeId = TypeId(11);
pub const TY_STRING: TypeId = TypeId(12);
pub const TY_OPAQUE: TypeId = TypeId(13);
pub const TY_BYTES: TypeId = TypeId(14);
pub const TY_OPT_STRING: TypeId = TypeId(15);
pub const TY_OPT_BYTES: TypeId = TypeId(16);
pub const TY_OPT_OPAQUE: TypeId = TypeId(17);
pub const TY_ERR: TypeId = TypeId(18);
pub const TY_OPT_UINT8: TypeId = TypeId(19);
pub const TY_OPT_UINT16: TypeId = TypeId(20);
pub const TY_OPT_UINT32: TypeId = TypeId(21);
pub const TY_OPT_UINT64: TypeId = TypeId(22);
pub const TY_OPT_INT8: TypeId = TypeId(23);
pub const TY_OPT_INT16: TypeId = TypeId(24);
pub const TY_OPT_INT32: TypeId = TypeId(25);
pub const TY_OPT_INT64: TypeId = TypeId(26);
pub const TY_OPT_FLOAT32: TypeId = TypeId(27);
pub const TY_OPT_FLOAT64: TypeId = TypeId(28);
pub const TY_OPT_BOOLEAN: TypeId = TypeId(29);

/// The boot type-row count: ids 0..=29.
pub const BOOT_LEN: u32 = 30;

/// Named leaf ids matching the boot type rows. `LeafId` is the enum
/// form of the numeric leaf table; [`LEAF_TABLE`] maps the id back.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum LeafId {
    Nil = 0,
    Uint8 = 1,
    Uint16 = 2,
    Uint32 = 3,
    Uint64 = 4,
    Int8 = 5,
    Int16 = 6,
    Int32 = 7,
    Int64 = 8,
    Float32 = 9,
    Float64 = 10,
    Boolean = 11,
    String = 12,
    Opaque = 13,
    Bytes = 14,
    OptString = 15,
    OptBytes = 16,
    OptOpaque = 17,
    Err = 18,
    OptUint8 = 19,
    OptUint16 = 20,
    OptUint32 = 21,
    OptUint64 = 22,
    OptInt8 = 23,
    OptInt16 = 24,
    OptInt32 = 25,
    OptInt64 = 26,
    OptFloat32 = 27,
    OptFloat64 = 28,
    OptBoolean = 29,
}

pub const LEAF_TABLE: [LeafId; 30] = [
    LeafId::Nil,
    LeafId::Uint8,
    LeafId::Uint16,
    LeafId::Uint32,
    LeafId::Uint64,
    LeafId::Int8,
    LeafId::Int16,
    LeafId::Int32,
    LeafId::Int64,
    LeafId::Float32,
    LeafId::Float64,
    LeafId::Boolean,
    LeafId::String,
    LeafId::Opaque,
    LeafId::Bytes,
    LeafId::OptString,
    LeafId::OptBytes,
    LeafId::OptOpaque,
    LeafId::Err,
    LeafId::OptUint8,
    LeafId::OptUint16,
    LeafId::OptUint32,
    LeafId::OptUint64,
    LeafId::OptInt8,
    LeafId::OptInt16,
    LeafId::OptInt32,
    LeafId::OptInt64,
    LeafId::OptFloat32,
    LeafId::OptFloat64,
    LeafId::OptBoolean,
];

impl LeafId {
    #[inline]
    pub const fn id(self) -> TypeId {
        TypeId(self as u32)
    }

    pub const fn from_id(id: TypeId) -> Option<LeafId> {
        if id.0 < 30 {
            Some(LEAF_TABLE[id.0 as usize])
        } else {
            None
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            LeafId::Nil => "nil",
            LeafId::Uint8 => "uint8",
            LeafId::Uint16 => "uint16",
            LeafId::Uint32 => "uint32",
            LeafId::Uint64 => "uint64",
            LeafId::Int8 => "int8",
            LeafId::Int16 => "int16",
            LeafId::Int32 => "int32",
            LeafId::Int64 => "int64",
            LeafId::Float32 => "float32",
            LeafId::Float64 => "float64",
            LeafId::Boolean => "boolean",
            LeafId::String => "string",
            LeafId::Opaque => "opaque",
            LeafId::Bytes => "bytes",
            LeafId::OptString => "?string",
            LeafId::OptBytes => "?bytes",
            LeafId::OptOpaque => "?opaque",
            LeafId::Err => "<err>",
            LeafId::OptUint8 => "?uint8",
            LeafId::OptUint16 => "?uint16",
            LeafId::OptUint32 => "?uint32",
            LeafId::OptUint64 => "?uint64",
            LeafId::OptInt8 => "?int8",
            LeafId::OptInt16 => "?int16",
            LeafId::OptInt32 => "?int32",
            LeafId::OptInt64 => "?int64",
            LeafId::OptFloat32 => "?float32",
            LeafId::OptFloat64 => "?float64",
            LeafId::OptBoolean => "?boolean",
        }
    }

    pub const fn is_crossing(self) -> bool {
        matches!(
            self,
            LeafId::Uint8
                | LeafId::Uint16
                | LeafId::Uint32
                | LeafId::Uint64
                | LeafId::Int8
                | LeafId::Int16
                | LeafId::Int32
                | LeafId::Int64
                | LeafId::Float32
                | LeafId::Float64
                | LeafId::Boolean
                | LeafId::String
                | LeafId::Bytes
                | LeafId::Opaque
        )
    }
}

/// The crossing elements — the one list `?T` has a lane for.
pub const CROSSING_ELEMS: [TypeId; 14] = [
    TY_UINT8, TY_UINT16, TY_UINT32, TY_UINT64, TY_INT8, TY_INT16, TY_INT32, TY_INT64, TY_FLOAT32,
    TY_FLOAT64, TY_BOOLEAN, TY_STRING, TY_BYTES, TY_OPAQUE,
];

/// `OPT_ROWS[i]` is `?CROSSING_ELEMS[i]`'s boot row.
pub const OPT_ROWS: [TypeId; 14] = [
    TY_OPT_UINT8,
    TY_OPT_UINT16,
    TY_OPT_UINT32,
    TY_OPT_UINT64,
    TY_OPT_INT8,
    TY_OPT_INT16,
    TY_OPT_INT32,
    TY_OPT_INT64,
    TY_OPT_FLOAT32,
    TY_OPT_FLOAT64,
    TY_OPT_BOOLEAN,
    TY_OPT_STRING,
    TY_OPT_BYTES,
    TY_OPT_OPAQUE,
];

/// The boot row of `?elem` for a crossing element.
pub const fn opt_row(elem: TypeId) -> Option<TypeId> {
    let bits = elem.as_bits();
    let mut i = 0;
    while i < CROSSING_ELEMS.len() {
        if CROSSING_ELEMS[i].as_bits() == bits {
            return Some(OPT_ROWS[i]);
        }
        i += 1;
    }
    None
}

/// One node of a host signature's shape, prefix-encoded.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Node {
    /// a crossing element's boot id (or the leading `u32` type-id leaf)
    Elem(TypeId),
    /// the `?` of the NEXT node (exactly one, never an `Opt` itself)
    Opt,
    /// the `Future<..>` of the NEXT node (answer-only rows carry inner T)
    Future,
    /// a tuple of the NEXT *n* nodes
    Tuple(u8),
    /// an array `[T]` of the NEXT node
    Array,
    /// a map `map<K, V>` of the NEXT two nodes (key, value)
    Map,
}

impl Node {
    pub fn write_into(self, out: &mut [u8]) -> Option<usize> {
        match self {
            Node::Elem(t) => {
                if out.len() < 5 {
                    return None;
                }
                out[0] = 0;
                out[1..5].copy_from_slice(&t.as_bits().to_le_bytes());
                Some(5)
            }
            Node::Opt => {
                if out.is_empty() {
                    return None;
                }
                out[0] = 1;
                Some(1)
            }
            Node::Future => {
                if out.is_empty() {
                    return None;
                }
                out[0] = 2;
                Some(1)
            }
            Node::Tuple(n) => {
                if out.len() < 2 {
                    return None;
                }
                out[0] = 3;
                out[1] = n;
                Some(2)
            }
            Node::Array => {
                if out.is_empty() {
                    return None;
                }
                out[0] = 4;
                Some(1)
            }
            Node::Map => {
                if out.is_empty() {
                    return None;
                }
                out[0] = 5;
                Some(1)
            }
        }
    }
}

/// The admitted `map<K, V>` key leaves — the integer primitives, `boolean`,
/// `string` and `bytes` (`map_key_ok` mirrors this set).
const fn is_map_key(ty: TypeId) -> bool {
    let bits = ty.as_bits();
    bits == TY_UINT8.as_bits()
        || bits == TY_UINT16.as_bits()
        || bits == TY_UINT32.as_bits()
        || bits == TY_UINT64.as_bits()
        || bits == TY_INT8.as_bits()
        || bits == TY_INT16.as_bits()
        || bits == TY_INT32.as_bits()
        || bits == TY_INT64.as_bits()
        || bits == TY_BOOLEAN.as_bits()
        || bits == TY_STRING.as_bits()
        || bits == TY_BYTES.as_bits()
}

/// The most nodes one shape may spell.
pub const SHAPE_CAP: usize = 16;
/// Maximum bytes of the canonical shape wire encoding.
pub const SHAPE_WIRE_CAP: usize = SHAPE_CAP * 5;
/// Maximum encoded bytes of one shape payload in a descriptor row.
pub const SHAPE_BYTES_CAP: usize = 80;
/// Maximum tuple elements in a host-signature shape.
pub const MAX_TUPLE_ELEMS: usize = 8;

const FILL: Node = Node::Opt;

/// A host signature's shape: `nodes[..len]` in prefix order. Copy and
/// const-constructible, matching the retired type table's Shape layout.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Shape {
    nodes: [Node; SHAPE_CAP],
    len: u8,
}

impl Shape {
    /// A nil leaf (rarely useful in host rows, but part of the type space).
    pub const fn nil() -> Shape {
        Shape::elem(TY_NIL)
    }

    pub const fn elem(ty: TypeId) -> Shape {
        Shape {
            nodes: [Node::Elem(ty); SHAPE_CAP],
            len: 1,
        }
    }

    /// `?inner`; panics in const evaluation when `inner` carries an `Opt`
    /// node or a `nil` leaf.
    pub const fn opt(inner: Shape) -> Shape {
        let mut i = 0;
        while i < inner.len as usize {
            match inner.nodes[i] {
                Node::Opt => panic!("the `?` in a host signature is one level deep"),
                Node::Elem(t) if t.as_bits() == TY_NIL.as_bits() => {
                    panic!("`?nil` has no lane — a host signature never options nil")
                }
                Node::Future => panic!("the `?` in a host signature never options a future"),
                Node::Elem(_) | Node::Tuple(_) | Node::Array | Node::Map => {}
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

    /// `Future<inner>`; panics in const evaluation when `inner` carries a
    /// `Future` node or a tuple.
    pub const fn future(inner: Shape) -> Shape {
        let mut i = 0;
        while i < inner.len as usize {
            match inner.nodes[i] {
                Node::Future => panic!("the `Future<..>` in a host signature is one level deep"),
                Node::Tuple(_) => panic!("a host signature never futures a tuple"),
                Node::Elem(_) | Node::Opt | Node::Array | Node::Map => {}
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

    /// `[inner]`; panics in const evaluation when the shape exceeds
    /// [`SHAPE_CAP`].
    pub const fn array(inner: Shape) -> Shape {
        if inner.len as usize + 1 > SHAPE_CAP {
            panic!("a host signature is at most 16 nodes");
        }
        let mut nodes = [FILL; SHAPE_CAP];
        nodes[0] = Node::Array;
        let mut i = 0;
        while i < inner.len as usize {
            nodes[i + 1] = inner.nodes[i];
            i += 1;
        }
        Shape {
            nodes,
            len: inner.len + 1,
        }
    }

    /// `map<key, value>`; panics in const evaluation when `key` is not a
    /// single admitted map-key leaf (integer primitives, `boolean`, `string`,
    /// `bytes`) or the
    /// shape exceeds [`SHAPE_CAP`].
    pub const fn map(key: Shape, value: Shape) -> Shape {
        let key_ok = if key.len == 1 {
            match key.nodes[0] {
                Node::Elem(ty) => is_map_key(ty),
                _ => false,
            }
        } else {
            false
        };
        if !key_ok {
            panic!(
                "a map key in a host signature is one admitted leaf (integer primitives, boolean, string, bytes)"
            );
        }
        if 1 + key.len as usize + value.len as usize > SHAPE_CAP {
            panic!("a host signature is at most 16 nodes");
        }
        let mut nodes = [FILL; SHAPE_CAP];
        nodes[0] = Node::Map;
        let mut at = 1usize;
        let mut i = 0;
        while i < key.len as usize {
            nodes[at] = key.nodes[i];
            at += 1;
            i += 1;
        }
        i = 0;
        while i < value.len as usize {
            nodes[at] = value.nodes[i];
            at += 1;
            i += 1;
        }
        Shape {
            nodes,
            len: at as u8,
        }
    }

    /// Fallible `?inner`: `None` instead of the const constructor's panic
    /// when `inner` carries an `Opt`, a `Future` or a `nil` leaf, or when
    /// the node cap would be exceeded.
    pub fn opt_checked(inner: Shape) -> Option<Shape> {
        if inner.len() + 1 > SHAPE_CAP {
            return None;
        }
        let valid = inner.nodes().iter().all(|node| match node {
            Node::Opt | Node::Future => false,
            Node::Elem(ty) => ty.as_bits() != TY_NIL.as_bits(),
            Node::Tuple(_) | Node::Array | Node::Map => true,
        });
        valid.then(|| Shape::opt(inner))
    }

    /// Fallible `Future<inner>`: `None` instead of the const constructor's
    /// panic on a nested `Future`, a tuple, or an over-cap node list.
    pub fn future_checked(inner: Shape) -> Option<Shape> {
        if inner.len() + 1 > SHAPE_CAP {
            return None;
        }
        let valid = !inner
            .nodes()
            .iter()
            .any(|node| matches!(node, Node::Future | Node::Tuple(_)));
        valid.then(|| Shape::future(inner))
    }

    /// Fallible tuple constructor: 1..=8 parts within the node cap.
    pub fn tuple_checked(parts: &[Shape]) -> Option<Shape> {
        if !Shape::tuple_len_ok(parts.len()) {
            return None;
        }
        let total = 1usize + parts.iter().map(Shape::len).sum::<usize>();
        (total <= SHAPE_CAP).then(|| Shape::tuple(parts))
    }

    /// The shape's nodes, in prefix order — `len` of them.
    pub fn nodes(&self) -> &[Node] {
        &self.nodes[..self.len as usize]
    }

    pub fn len(&self) -> usize {
        self.len as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Canonical shape bytes (little-endian node tags) into `out`.
    pub fn write_bytes(&self, out: &mut [u8]) -> Option<usize> {
        let mut at = 0usize;
        for &node in self.nodes() {
            let wrote = node.write_into(out.get_mut(at..)?)?;
            at += wrote;
        }
        Some(at)
    }

    /// Canonical shape bytes into the fixed descriptor buffer.
    pub fn to_bytes(&self) -> ([u8; SHAPE_BYTES_CAP], usize) {
        let mut buf = [0u8; SHAPE_BYTES_CAP];
        let n = self.write_bytes(&mut buf).unwrap_or(0);
        (buf, n)
    }

    /// Decode canonical shape bytes back into a shape.
    pub fn from_bytes(bytes: &[u8]) -> Option<Shape> {
        let mut nodes = [FILL; SHAPE_CAP];
        let mut at = 0usize;
        let mut len = 0usize;
        while at < bytes.len() {
            if len >= SHAPE_CAP {
                return None;
            }
            let tag = bytes[at];
            at += 1;
            let node = match tag {
                0 => {
                    let raw = bytes.get(at..at + 4)?;
                    at += 4;
                    Node::Elem(TypeId(u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]])))
                }
                1 => Node::Opt,
                2 => Node::Future,
                3 => {
                    let n = *bytes.get(at)?;
                    at += 1;
                    Node::Tuple(n)
                }
                4 => Node::Array,
                5 => Node::Map,
                _ => return None,
            };
            nodes[len] = node;
            len += 1;
        }
        if len == 0 {
            return None;
        }
        Some(Shape {
            nodes,
            len: len as u8,
        })
    }

    /// True when the shape is the answer-only inner child of a `Future`
    /// wrapper (the row-ret rule forbids a top-level `Future` node).
    pub fn is_future(&self) -> bool {
        matches!(self.nodes().first(), Some(Node::Future))
    }

    /// Does a `node_count`-node shape fit the 16-node host-shape cap?
    pub const fn within_node_cap(node_count: usize) -> bool {
        node_count <= SHAPE_CAP
    }

    /// Is `elems` a legal tuple arity (1..=8)?
    pub const fn tuple_len_ok(elems: usize) -> bool {
        elems >= 1 && elems <= MAX_TUPLE_ELEMS
    }

    /// Does the shape carry a tuple node anywhere in its prefix tree?
    pub fn has_tuple_node(&self) -> bool {
        self.nodes()
            .iter()
            .any(|node| matches!(node, Node::Tuple(_)))
    }

    /// Decode one prefix node list into a shape. Fallible: enforces the
    /// node cap, leaf ids, one `?`/`Future` level and tuple arity without
    /// the const constructors' panics. The whole slice must be exactly
    /// one root shape.
    pub fn from_nodes(nodes: &[Node]) -> Option<Shape> {
        if nodes.is_empty() || nodes.len() > SHAPE_CAP {
            return None;
        }
        let mut at = 0usize;
        let shape = parse_nodes(nodes, &mut at)?;
        (at == nodes.len()).then_some(shape)
    }

    /// The answer-only inner shape of a host-row return: strips one
    /// leading `Future` wrapper (the `bool` says whether one was present).
    /// `None` when a `Future` wrapper has no valid inner shape.
    pub fn answer_inner(self) -> Option<(Shape, bool)> {
        let nodes = self.nodes();
        if matches!(nodes.first(), Some(Node::Future)) {
            let inner = Shape::from_nodes(&nodes[1..])?;
            Some((inner, true))
        } else {
            Some((self, false))
        }
    }
}

fn parse_nodes(nodes: &[Node], at: &mut usize) -> Option<Shape> {
    let node = *nodes.get(*at)?;
    *at += 1;
    match node {
        Node::Elem(id) => {
            LeafId::from_id(id)?;
            Some(Shape::elem(id))
        }
        Node::Opt => {
            let inner = parse_nodes(nodes, at)?;
            Shape::opt_checked(inner)
        }
        Node::Future => {
            let inner = parse_nodes(nodes, at)?;
            Shape::future_checked(inner)
        }
        Node::Array => {
            let inner = parse_nodes(nodes, at)?;
            Shape::within_node_cap(inner.len() + 1).then(|| Shape::array(inner))
        }
        Node::Map => {
            let key = parse_nodes(nodes, at)?;
            let val = parse_nodes(nodes, at)?;
            let key_ok =
                key.len() == 1 && matches!(key.nodes()[0], Node::Elem(ty) if is_map_key(ty));
            (key_ok && Shape::within_node_cap(1 + key.len() + val.len()))
                .then(|| Shape::map(key, val))
        }
        Node::Tuple(count) => {
            if !Shape::tuple_len_ok(count as usize) {
                return None;
            }
            let mut parts = [Shape::nil(); MAX_TUPLE_ELEMS];
            for slot in parts.iter_mut().take(count as usize) {
                *slot = parse_nodes(nodes, at)?;
            }
            Shape::tuple_checked(&parts[..count as usize])
        }
    }
}

fn shape_node_valid(nodes: &[Node], at: &mut usize, depth: usize) -> bool {
    if depth > SHAPE_CAP {
        return false;
    }
    let Some(&node) = nodes.get(*at) else {
        return false;
    };
    *at += 1;
    match node {
        Node::Elem(ty) => LeafId::from_id(ty).is_some(),
        Node::Opt | Node::Future | Node::Array => shape_node_valid(nodes, at, depth + 1),
        Node::Tuple(count) => {
            if count == 0 {
                return false;
            }
            for _ in 0..count {
                if !shape_node_valid(nodes, at, depth + 1) {
                    return false;
                }
            }
            true
        }
        Node::Map => {
            let Some(&Node::Elem(ty)) = nodes.get(*at) else {
                return false;
            };
            if LeafId::from_id(ty).is_none() || !is_map_key(ty) {
                return false;
            }
            *at += 1;
            shape_node_valid(nodes, at, depth + 1)
        }
    }
}

fn fmt_shape_node(
    nodes: &[Node],
    at: &mut usize,
    f: &mut core::fmt::Formatter<'_>,
) -> core::fmt::Result {
    let node = nodes[*at];
    *at += 1;
    match node {
        Node::Elem(ty) => {
            let leaf = LeafId::from_id(ty).expect("validated shape leaf");
            f.write_str(leaf.name())
        }
        Node::Opt => {
            f.write_str("?")?;
            fmt_shape_node(nodes, at, f)
        }
        Node::Future => {
            f.write_str("Future<")?;
            fmt_shape_node(nodes, at, f)?;
            f.write_str(">")
        }
        Node::Tuple(count) => {
            f.write_str("(")?;
            for i in 0..count {
                if i > 0 {
                    f.write_str(", ")?;
                }
                fmt_shape_node(nodes, at, f)?;
            }
            f.write_str(")")
        }
        Node::Array => {
            f.write_str("[")?;
            fmt_shape_node(nodes, at, f)?;
            f.write_str("]")
        }
        Node::Map => {
            f.write_str("map<")?;
            fmt_shape_node(nodes, at, f)?;
            f.write_str(", ")?;
            fmt_shape_node(nodes, at, f)?;
            f.write_str(">")
        }
    }
}

impl core::fmt::Display for Shape {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let nodes = self.nodes();
        if nodes.is_empty() {
            return f.write_str("<bad shape>");
        }
        let mut at = 0usize;
        if !shape_node_valid(nodes, &mut at, 0) || at != nodes.len() {
            return f.write_str("<bad shape>");
        }
        at = 0;
        fmt_shape_node(nodes, &mut at, f)
    }
}
