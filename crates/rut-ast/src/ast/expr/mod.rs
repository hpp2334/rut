//! Expressions and the expression slot. `BlockNode` is an expression
//! (fn/loop/if bodies, block arms); `PathSeg` is the shared
//! path-segment vocabulary (expr paths, type paths, pattern paths).

mod access;
mod control;
mod fstring;
mod lit;
mod ops;

pub use access::{AssertNode, CallNode, FieldNode, IndexNode, MethodNode};
pub use control::{
    AsyncBlockNode, AwaitNode, CastNode, IfExprNode, TypeidNode, WhenArmNode, WhenExprNode,
};
pub use fstring::{FPartAst, FStrNode, InterpolationExpr, InterpolationRef};
pub use lit::{Lit, LitNode};
pub use ops::{AssignNode, BinOp, BinaryNode, UnOp, UnaryNode};

use crate::ast::error::ErrorNode;
use crate::ast::handle::{AnyHandle, Handle};
use crate::lexer::span::Span;

/// one `::`-separated path segment, generic args included — shared by
/// expr paths, type paths, and pattern paths. Dotted access is a
/// `FieldNode`, never a path segment.
#[derive(Clone, Debug)]
pub struct PathSeg {
    /// the segment ident and its own token span (recorded at the match
    /// site — the classifier's position recovery used to token-walk
    /// for it)
    pub name: crate::Name,
    /// generic arguments — type slots (interpolation references carry
    /// empty generics)
    pub generics: Vec<crate::ast::ty::TyRef>,
}

/// the expression walk surface — a tagged handle per kind + the
/// recovery slot (an ErrorNode may occupy any expr position).
#[derive(Clone, Copy, Debug)]
pub enum ExprRef {
    Block(Handle<BlockNode>),
    Lit(Handle<LitNode>),
    Path(Handle<PathNode>),
    Self_(Handle<SelfNode>),
    Call(Handle<CallNode>),
    Method(Handle<MethodNode>),
    Field(Handle<FieldNode>),
    Index(Handle<IndexNode>),
    Assert(Handle<AssertNode>),
    Unary(Handle<UnaryNode>),
    Binary(Handle<BinaryNode>),
    Assign(Handle<AssignNode>),
    Lambda(Handle<LambdaNode>),
    FStr(Handle<FStrNode>),
    Record(Handle<RecordLitNode>),
    Tuple(Handle<TupleNode>),
    ArrayLit(Handle<ArrayLitNode>),
    ArrayRepeat(Handle<ArrayRepeatNode>),
    WhenExpr(Handle<WhenExprNode>),
    If(Handle<IfExprNode>),
    Await(Handle<AwaitNode>),
    AsyncBlock(Handle<AsyncBlockNode>),
    Typeid(Handle<TypeidNode>),
    Cast(Handle<CastNode>),
    Error(Handle<ErrorNode>),
}

impl ExprRef {
    pub fn span(self, ctx: &crate::Ast) -> Span {
        crate::slot_span!(
            self,
            ctx,
            ExprRef::Block,
            ExprRef::Lit,
            ExprRef::Path,
            ExprRef::Self_,
            ExprRef::Call,
            ExprRef::Method,
            ExprRef::Field,
            ExprRef::Index,
            ExprRef::Assert,
            ExprRef::Unary,
            ExprRef::Binary,
            ExprRef::Assign,
            ExprRef::Lambda,
            ExprRef::FStr,
            ExprRef::Record,
            ExprRef::Tuple,
            ExprRef::ArrayLit,
            ExprRef::ArrayRepeat,
            ExprRef::WhenExpr,
            ExprRef::If,
            ExprRef::Await,
            ExprRef::AsyncBlock,
            ExprRef::Typeid,
            ExprRef::Cast,
            ExprRef::Error,
        )
    }
    /// the universal address — the tree index's walk currency
    pub fn any(self) -> AnyHandle {
        crate::slot_any!(
            self,
            ExprRef::Block,
            ExprRef::Lit,
            ExprRef::Path,
            ExprRef::Self_,
            ExprRef::Call,
            ExprRef::Method,
            ExprRef::Field,
            ExprRef::Index,
            ExprRef::Assert,
            ExprRef::Unary,
            ExprRef::Binary,
            ExprRef::Assign,
            ExprRef::Lambda,
            ExprRef::FStr,
            ExprRef::Record,
            ExprRef::Tuple,
            ExprRef::ArrayLit,
            ExprRef::ArrayRepeat,
            ExprRef::WhenExpr,
            ExprRef::If,
            ExprRef::Await,
            ExprRef::AsyncBlock,
            ExprRef::Typeid,
            ExprRef::Cast,
            ExprRef::Error,
        )
    }
    pub fn is_error(self) -> bool {
        matches!(self, ExprRef::Error(_))
    }
    /// the receiver `self` — the tree-driven kind; no text comparison
    /// downstream
    pub fn is_self(self) -> bool {
        matches!(self, ExprRef::Self_(_))
    }
    pub fn as_block(self) -> Option<Handle<BlockNode>> {
        match self {
            ExprRef::Block(h) => Some(h),
            _ => None,
        }
    }
    pub fn as_path(self) -> Option<Handle<PathNode>> {
        match self {
            ExprRef::Path(h) => Some(h),
            _ => None,
        }
    }
    pub fn as_field(self) -> Option<Handle<FieldNode>> {
        match self {
            ExprRef::Field(h) => Some(h),
            _ => None,
        }
    }
    pub fn as_index(self) -> Option<Handle<IndexNode>> {
        match self {
            ExprRef::Index(h) => Some(h),
            _ => None,
        }
    }
    pub fn as_call(self) -> Option<Handle<CallNode>> {
        match self {
            ExprRef::Call(h) => Some(h),
            _ => None,
        }
    }
}

// ---- the nodes that live nowhere more specific ----

/// block expression — fn bodies, loop bodies, block arms/lambda bodies.
/// Rust-style tail value: the last statement WITHOUT `;` is the
/// block's value; `None` ⇒ nil.
#[derive(Clone, Debug)]
pub struct BlockNode {
    pub span: Span,
    /// did the frame eat the block's own `}`? `false` when the parse
    /// closed the block at EOF (the construct is still open) or never
    /// received its `{` — the completeness query's absence rule for
    /// the brace, the same rung as a call without its `)`
    pub closed: bool,
    pub stmts: Vec<crate::ast::stmt::StmtRef>,
    pub tail: Option<ExprRef>,
}

/// `::`-separated path, possibly with generic args on any segment:
/// `primes`, `Color::Red`, `Vec::from`, `MyMap::<K, V>::new`. Dotted
/// access is a `FieldNode` and never a `PathNode`; interpolation
/// references have empty generics and no `.`/call/index access.
#[derive(Clone, Debug)]
pub struct PathNode {
    pub span: Span,
    pub segs: Vec<PathSeg>,
}

/// `self` — the receiver value. One token, no segments; the `Self`
/// type spelling is `SelfTyNode` (type positions and the `Self { .. }`
/// record head), and any other `Self` in value position is a parser
/// diagnostic.
#[derive(Clone, Copy, Debug)]
pub struct SelfNode {
    pub span: Span,
}

/// tuple expression `(a, b, ..)` — a record with numeric fields
/// (`()` is rejected — the empty value is `nil`)
#[derive(Clone, Debug)]
pub struct TupleNode {
    pub span: Span,
    pub elems: Vec<ExprRef>,
}

/// one entry of the ONE record literal — the written key expression,
/// the optional bare-name field (a data field label), whether a `:`
/// was spelled, and the value. A map entry and a data field are the
/// same entry here; the head type decides the meaning downstream.
#[derive(Clone, Debug)]
pub struct FieldInit {
    /// the written key expression — a data field's label or a map key
    pub key: ExprRef,
    /// `Some` when the key is a bare single-segment name (a data field
    /// name; also a map key variable the type lane may keep as a use)
    pub field: Option<crate::Name>,
    /// the entry spelled `key: value` (false = the data shorthand `x`)
    pub colon: bool,
    pub value: ExprRef,
}

/// a record literal `C { .. }` / `Self { .. }` / map literal — the ONE
/// construction form (map::<K, V>{..} shares it; the resolved head type
/// decides data vs map)
#[derive(Clone, Debug)]
pub struct RecordLitNode {
    pub span: Span,
    pub ty: crate::ast::ty::TyRef,
    pub fields: Vec<FieldInit>,
}

/// `[e1, .., en] : [T]`
#[derive(Clone, Debug)]
pub struct ArrayLitNode {
    pub span: Span,
    pub elems: Vec<ExprRef>,
}

/// `[v; n] : [T]` — the repeat construction
#[derive(Clone, Debug)]
pub struct ArrayRepeatNode {
    pub span: Span,
    pub value: ExprRef,
    pub count: ExprRef,
}

/// `function ( params ) (-> Type)? { ... }`
#[derive(Clone, Debug)]
pub struct LambdaNode {
    pub span: Span,
    pub params: Vec<crate::ast::item::ParamRef>,
    pub ret: Option<crate::ast::ty::TyRef>,
    pub body: ExprRef,
}

impl Handle<BlockNode> {
    pub fn stmts(self, ctx: &crate::Ast) -> &[crate::ast::stmt::StmtRef] {
        &self.get(ctx).stmts
    }
}

use crate::{plain_alloc, slot_alloc};
plain_alloc!(BlockNode);
slot_alloc!(PathNode, ExprRef::Path);
slot_alloc!(SelfNode, ExprRef::Self_);
slot_alloc!(TupleNode, ExprRef::Tuple);
slot_alloc!(RecordLitNode, ExprRef::Record);
slot_alloc!(ArrayLitNode, ExprRef::ArrayLit);
slot_alloc!(ArrayRepeatNode, ExprRef::ArrayRepeat);
slot_alloc!(LambdaNode, ExprRef::Lambda);
