//! A shape described, then interned (Law 6): `TypeComposing` is a type
//! described out of ids already in hand — a leaf is a `TypeId`, a node
//! one of the seven structural shapes — and [`TypeComposing::intern`] is
//! the ONE door that makes it a row (reuse the row for this shape, or
//! create it; leaves first, left to right). The makers' work —
//! the family tag, the label rendered from the parts' labels, the
//! boot-row arm for a crossing `?T`, a tuple's field names — lives
//! here and nowhere else under `crates/rut-compiler`.

use crate::vocab::types::{FieldInfo, FieldVis, TyKind, TypeId};
use crate::vocab::Name;
use rut_ast::sym;

use crate::keyed::TypeKey;

use super::{mint, Types};
use rut_ast::Interner;

/// One of the six structural shapes over ids already in hand — the
/// five anonymous families (`is_anonymous_family_tag`) and an interface
/// object. Private: a shape is named by a constructor, never by a
/// variant, and it ends in `intern`.
pub(crate) struct TypeComposing {
    kind: Composing,
}

enum Composing {
    /// a leaf — an id in hand
    Id(TypeId),
    Array(Box<TypeComposing>),
    Opt(Box<TypeComposing>),
    Map(Box<TypeComposing>, Box<TypeComposing>),
    Tuple(Vec<TypeComposing>),
    Fn(Vec<TypeComposing>, Box<TypeComposing>),
    /// an interface's id in the descriptor table
    IfaceObj(u32),
    /// `Future<T>` — the engine's own future cell (the stackless-future
    /// law): composed structurally like `map<K, V>`.
    Future(Box<TypeComposing>),
}

impl From<TypeId> for TypeComposing {
    fn from(id: TypeId) -> TypeComposing {
        TypeComposing {
            kind: Composing::Id(id),
        }
    }
}

impl TypeComposing {
    /// `[T]` — the array type.
    pub(crate) fn array(elem: impl Into<TypeComposing>) -> TypeComposing {
        TypeComposing {
            kind: Composing::Array(Box::new(elem.into())),
        }
    }

    /// `?T` — a nil-able cell.
    pub(crate) fn opt(elem: impl Into<TypeComposing>) -> TypeComposing {
        TypeComposing {
            kind: Composing::Opt(Box::new(elem.into())),
        }
    }

    /// `map<K, V>` — the keyed table. The map type lane owns key
    /// admission; this is the plain row mint.
    pub(crate) fn map(
        key: impl Into<TypeComposing>,
        val: impl Into<TypeComposing>,
    ) -> TypeComposing {
        TypeComposing {
            kind: Composing::Map(Box::new(key.into()), Box::new(val.into())),
        }
    }

    /// `(A, B, ..)` — a record with numeric field names.
    pub(crate) fn tuple(
        elems: impl IntoIterator<Item = impl Into<TypeComposing>>,
    ) -> TypeComposing {
        TypeComposing {
            kind: Composing::Tuple(elems.into_iter().map(Into::into).collect()),
        }
    }

    /// `function(A, B) -> R` — a function type.
    pub(crate) fn fn_(
        params: impl IntoIterator<Item = impl Into<TypeComposing>>,
        ret: impl Into<TypeComposing>,
    ) -> TypeComposing {
        TypeComposing {
            kind: Composing::Fn(
                params.into_iter().map(Into::into).collect(),
                Box::new(ret.into()),
            ),
        }
    }

    /// A trait-typed value (`i: I`) — the trait object type: a cell
    /// handle whose cell's own type reaches the vtable.
    pub(crate) fn iface_obj(iface: u32) -> TypeComposing {
        TypeComposing {
            kind: Composing::IfaceObj(iface),
        }
    }

    /// `Future<T>` — the engine's own future cell.
    pub(crate) fn future(elem: impl Into<TypeComposing>) -> TypeComposing {
        TypeComposing {
            kind: Composing::Future(Box::new(elem.into())),
        }
    }

    /// Reuse the row for this shape, or create it: leaves first, left
    /// to right, `TypeTable::intern` at each node. A shape nests and
    /// does not chain — a type is a tree, a chain is a line.
    pub(crate) fn intern(self, types: &mut Types, names: &mut Interner) -> TypeId {
        match self.kind {
            Composing::Id(t) => t,
            Composing::Array(elem) => {
                let elem = elem.intern(types, names);
                let key = TypeKey::Array(Box::new(types.key_of(elem)));
                let name = Name::new(sym::ARRAY, "");
                types.intern_row(TyKind::Array { elem }, key, name)
            }
            Composing::Opt(elem) => {
                let elem = elem.intern(types, names);
                mk_opt_row(types, names, elem)
            }
            Composing::Map(key, val) => {
                let key = key.intern(types, names);
                let val = val.intern(types, names);
                let type_key =
                    TypeKey::Map(Box::new(types.key_of(key)), Box::new(types.key_of(val)));
                let name = Name::new(sym::MAP, "");
                types.intern_row(TyKind::Map { key, val }, type_key, name)
            }
            Composing::Tuple(elems) => {
                let elems: Vec<TypeId> =
                    elems.into_iter().map(|e| e.intern(types, names)).collect();
                mk_tuple_row(types, names, elems)
            }
            Composing::Fn(params, ret) => {
                let params: Vec<TypeId> =
                    params.into_iter().map(|p| p.intern(types, names)).collect();
                let ret = ret.intern(types, names);
                let type_key = TypeKey::Fn {
                    params: params.iter().map(|&p| types.key_of(p)).collect(),
                    ret: Box::new(types.key_of(ret)),
                };
                let name = Name::new(sym::FN, "");
                types.intern_row(TyKind::Fn { params, ret }, type_key, name)
            }
            Composing::IfaceObj(iface_id) => {
                let iface_key = types
                    .iface_key(iface_id)
                    .expect("every interface descriptor records its key at its mint")
                    .clone();
                let desc = types.ifaces()[iface_id as usize].clone();
                let name = Name::new(sym::IFACE_OBJ, "");
                types.intern_row(
                    TyKind::IfaceObj {
                        iface_id,
                        base: desc.base,
                        args: desc.args,
                    },
                    TypeKey::IfaceObj(iface_key),
                    name,
                )
            }
            Composing::Future(elem) => {
                let elem = elem.intern(types, names);
                let key = TypeKey::Future(Box::new(types.key_of(elem)));
                let name = Name::new(sym::FUTURE, "");
                types.intern_row(TyKind::Future { elem }, key, name)
            }
        }
    }
}

/// `?T` — the Opt row's one spelling. A crossing elem answers its BOOT
/// row through `crate::vocab::types::opt_row` (the one-lane table): a
/// source- or host-spelled `?T` over a crossing elem is ONE type — the boot
/// id — so a wrapper fn returning a host row's optional widens by
/// identity, never by shape (the nominal law). The boot rows ARE
/// `Opt { elem }` of exactly the crossing elems, and every program's
/// table carries them (boot_len). Anything else interns into the own
/// block.
fn mk_opt_row(types: &mut Types, _names: &mut Interner, elem: TypeId) -> TypeId {
    if let Some(row) = crate::vocab::types::opt_row(elem) {
        return row;
    }
    let key = TypeKey::Opt(Box::new(types.key_of(elem)));
    let name = Name::new(sym::OPT, "");
    types.intern_row(TyKind::Opt { elem }, key, name)
}

/// `(A, B, ..)` — the tuple row's one spelling: a record with numeric
/// field names minted through the interner.
fn mk_tuple_row(types: &mut Types, names: &mut Interner, elems: Vec<TypeId>) -> TypeId {
    let key = TypeKey::Tuple(elems.iter().map(|&t| types.key_of(t)).collect());
    let name = String::new();
    let fields = elems
        .into_iter()
        .enumerate()
        .map(|(i, ty)| FieldInfo {
            name: mint(names, &i.to_string()),
            ty,
            vis: FieldVis::Pub,
            is_const: false,
        })
        .collect();
    let row_name = Name::new(sym::TUPLE, name);
    types.intern_row(TyKind::Struct { fields }, key, row_name)
}

/// A host row's SHAPES → the shape they describe (L5c): `Elem(ty)` is
/// a leaf id, `Opt` the elem's shape, `Tuple(n)` the next *n* nodes.
/// The row lowering already refused every non-crossing shape, so a
/// walk that cannot read its node is a miscompile, never a
/// diagnostic. `i` walks the prefix array; [`Types::shape_ty`] is
/// `shape(s, &mut 0)`.
pub(crate) fn shape(s: &rut_abi::shape::Shape, i: &mut usize) -> TypeComposing {
    let node = *s.nodes().get(*i).unwrap_or_else(|| {
        unreachable!("a host row shape ends mid-node (the lowering refused malformed shapes)")
    });
    *i += 1;
    match node {
        rut_abi::shape::Node::Elem(ty) => TypeComposing::from(TypeId::from_bits(ty.as_bits())),
        rut_abi::shape::Node::Opt => {
            let child = shape(s, i);
            TypeComposing::opt(child)
        }
        rut_abi::shape::Node::Future => {
            let child = shape(s, i);
            TypeComposing::future(child)
        }
        rut_abi::shape::Node::Array => {
            let child = shape(s, i);
            TypeComposing::array(child)
        }
        rut_abi::shape::Node::Map => {
            let key = shape(s, i);
            let val = shape(s, i);
            TypeComposing::map(key, val)
        }
        rut_abi::shape::Node::Tuple(n) => {
            let mut elems = Vec::with_capacity(n as usize);
            for _ in 0..n {
                elems.push(shape(s, i));
            }
            TypeComposing::tuple(elems)
        }
    }
}
