//! The key algebra: a package's program-wide identity (K2, K3, K14).
//! A key names a source node, a type, an interface or a body; the
//! variants are the one spelling.

use rut_ast::NodeKindId;
use rut_ir::{IdentId, TypeId};

use crate::identity::Spec;
use crate::module_tree::ModuleId;

/// The grammar-blind source-node address — one arena per kind, so the
/// pair names one node program-wide.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct NodeId {
    pub(crate) kind: NodeKindId,
    pub(crate) idx: u32,
}

/// The one program-wide identity of a source node: its package, its
/// module row and its arena address.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct NodeKey {
    pub(crate) pkg: Spec,
    pub(crate) module: ModuleId,
    pub(crate) node: NodeId,
}

impl TypeKey {
    /// The slot-class rule (`repr_of`'s `is_ref` half): primitives, `nil`
    /// and function values are immediate slots; every other key is a
    /// retained cell handle.
    pub(crate) fn is_ref(&self) -> bool {
        match self {
            TypeKey::Fixed(id) => {
                use rut_ir::types::{
                    TY_BOOL, TY_ERR, TY_F32, TY_F64, TY_I16, TY_I32, TY_I64, TY_I8, TY_NIL, TY_U16,
                    TY_U32, TY_U64, TY_U8,
                };
                !matches!(
                    *id,
                    TY_NIL
                        | TY_U8
                        | TY_U16
                        | TY_U32
                        | TY_U64
                        | TY_I8
                        | TY_I16
                        | TY_I32
                        | TY_I64
                        | TY_F32
                        | TY_F64
                        | TY_BOOL
                        | TY_ERR
                )
            }
            TypeKey::Fn { .. } => false,
            _ => true,
        }
    }
}

/// A package-qualified module reference where no declaration is named.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct ModuleRef {
    pub(crate) pkg: Spec,
    pub(crate) module: ModuleId,
}

/// A generic parameter's key: its owner declaration and the parameter
/// ident.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct GenericParamKey {
    pub(crate) owner: NodeKey,
    pub(crate) param: IdentId,
}

/// A binding's ordinal in its body's bind order.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct BindingId(pub(crate) u32);

/// An engine-intrinsic table entry's id (`keyed/native.rs`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct NativeId(pub(crate) u32);

/// A type's identity — keyed from birth, canonical by construction.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum TypeKey {
    /// a non-optional boot row; optional boot rows are `Opt(Fixed(e))`
    Fixed(TypeId),
    /// a declaration applied to type arguments
    Decl {
        decl: NodeKey,
        type_args: Vec<TypeKey>,
    },
    /// a generic parameter's placeholder row
    GenericParam(GenericParamKey),
    Array(Box<TypeKey>),
    /// structural optional; every optional boot row is `Opt(Fixed(e))`
    Opt(Box<TypeKey>),
    Map(Box<TypeKey>, Box<TypeKey>),
    Tuple(Vec<TypeKey>),
    Fn {
        params: Vec<TypeKey>,
        ret: Box<TypeKey>,
    },
    /// the engine's structural future cell
    Future(Box<TypeKey>),
    IfaceObj(IfaceKey),
    /// a capture cell keyed by its body and the binding it holds
    CaptureCell {
        body: BodyKey,
        binding: BindingId,
    },
    /// a view derived from a source type, an interface and a concrete
    Derived {
        source: Box<TypeKey>,
        iface: IfaceKey,
        concrete: Box<TypeKey>,
    },
    /// the result type of a member access on an OPEN receiver: a
    /// projection key — `Types::place` resolves it on the placed
    /// receiver and answers the member's placed type; it owns no row
    /// and no memo.
    Member {
        receiver: Box<TypeKey>,
        name: IdentId,
        access: MemberAccess,
    },
}

/// The projection key's access kind.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum MemberAccess {
    Field,
    Method { type_args: Vec<TypeKey> },
}

/// An interface descriptor's identity.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum IfaceKey {
    Decl {
        decl: NodeKey,
        type_args: Vec<TypeKey>,
    },
}

/// A body's identity: its source node and substitution.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum BodyKey {
    Node {
        node: NodeKey,
        type_args: Vec<TypeKey>,
    },
    HostFamily {
        of: NodeKey,
        family: HostAsyncPart,
    },
    EngineNative(NativeId),
}

/// One part of a host async row's four-thunk family.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum HostAsyncPart {
    Start,
    Yield,
    Take,
    Cancel,
}

/// A builtin member operation's key: the well-known symbol.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct BuiltinOp {
    pub(crate) symbol: IdentId,
}

/// A resolved call target.
#[allow(clippy::large_enum_variant)] // the contract keeps MemberKey unboxed
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CallTarget {
    Free {
        decl: NodeKey,
        type_args: Vec<TypeKey>,
    },
    Method(MemberKey),
    FnValue {
        callee: crate::typed::IrNode,
        fn_ty: TypeKey,
    },
    Builtin(BuiltinOp),
    Interface {
        iface: IfaceKey,
        method: u16,
        method_name: IdentId,
    },
    Intrinsic(NativeId),
    Host {
        decl: NodeKey,
        type_args: Vec<TypeKey>,
        is_async: bool,
    },
    Open {
        bound: Option<BoundTarget>,
        method: IdentId,
        receiver: TypeKey,
        method_type_args: Vec<TypeKey>,
    },
}

/// A bound target (Phase-2 vocabulary, with MemberKey).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BoundTarget {
    Iface(IfaceKey),
    Type(TypeKey),
    Union(Vec<TypeKey>),
}

/// One bound row of a generic parameter (Phase-2 vocabulary).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BoundRow {
    pub(crate) param: GenericParamKey,
    pub(crate) bound: BoundTarget,
}

/// A resolved member's signature (Phase-2 vocabulary).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MemberSig {
    pub(crate) generics: Vec<rut_ir::Name>,
    pub(crate) takes_self: bool,
    pub(crate) params: Vec<TypeKey>,
    pub(crate) ret: TypeKey,
    pub(crate) is_async: bool,
    pub(crate) marker: Option<rut_ir::Name>,
    pub(crate) requires: Vec<BoundRow>,
    pub(crate) vis: rut_ir::types::FieldVis,
}

/// A resolved member key: owner, member node, receiver type, type args,
/// signature and optional body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MemberKey {
    pub(crate) owner: NodeKey,
    pub(crate) member: NodeKey,
    pub(crate) receiver: TypeKey,
    pub(crate) type_args: Vec<TypeKey>,
    pub(crate) sig: MemberSig,
    pub(crate) body: Option<BodyKey>,
}

impl TypeKey {
    /// The open predicate: true when any key leaf is a generic parameter.
    pub(crate) fn mentions_generic_param(&self) -> bool {
        match self {
            TypeKey::Fixed(_) => false,
            TypeKey::GenericParam(_) => true,
            TypeKey::Decl { type_args, .. } => {
                type_args.iter().any(TypeKey::mentions_generic_param)
            }
            TypeKey::Array(c) | TypeKey::Opt(c) | TypeKey::Future(c) => c.mentions_generic_param(),
            TypeKey::Map(k, v) => k.mentions_generic_param() || v.mentions_generic_param(),
            TypeKey::Tuple(ts) => ts.iter().any(TypeKey::mentions_generic_param),
            TypeKey::Fn { params, ret } => {
                params.iter().any(TypeKey::mentions_generic_param) || ret.mentions_generic_param()
            }
            TypeKey::IfaceObj(iface) => iface.mentions_generic_param(),
            TypeKey::CaptureCell { body, .. } => body.mentions_generic_param(),
            TypeKey::Derived {
                source,
                iface,
                concrete,
            } => {
                source.mentions_generic_param()
                    || iface.mentions_generic_param()
                    || concrete.mentions_generic_param()
            }
            TypeKey::Member {
                receiver, access, ..
            } => {
                receiver.mentions_generic_param()
                    || match access {
                        MemberAccess::Field => false,
                        MemberAccess::Method { type_args } => {
                            type_args.iter().any(TypeKey::mentions_generic_param)
                        }
                    }
            }
        }
    }
}

impl IfaceKey {
    pub(crate) fn mentions_generic_param(&self) -> bool {
        match self {
            IfaceKey::Decl { type_args, .. } => {
                type_args.iter().any(TypeKey::mentions_generic_param)
            }
        }
    }
}

impl BodyKey {
    pub(crate) fn mentions_generic_param(&self) -> bool {
        match self {
            BodyKey::Node { type_args, .. } => {
                type_args.iter().any(TypeKey::mentions_generic_param)
            }
            BodyKey::HostFamily { .. } | BodyKey::EngineNative(_) => false,
        }
    }
}

/// One constant value carried by compiled data / typed IR.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum ConstValue {
    Int(i64),
    /// f64 bits
    Float(u64),
    Bool(bool),
    Str(Box<str>),
    Type(TypeKey),
}

/// A crossing/placement failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PlaceError {
    NotPlaced,
    OpenKey(TypeKey),
    Diagnostic,
}
