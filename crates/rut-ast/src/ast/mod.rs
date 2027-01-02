//! The typed-arena AST — the tree half of the crate.
//!
//! THE CONTRACT (see AGENTS.md):
//! - this module is SEALED (`mod ast;` at the crate root — the same
//!   privacy wall as rut-lsp's `doc`): the vocabulary is
//!   reachable only through the flat re-exports below (which the
//!   crate root globs), never an `ast::` module path
//! - every node kind is its own struct; span + name + doc live
//!   IN the node (D1); per-kind private arenas (D2)
//! - `Ast` is a CAPSULE: plain construction doors for the parse lane
//!   (`new`/`set_root`/`alloc`/`set_errors` — `pub(crate)`: they are
//!   methods on a publicly re-exported type, so the marker itself is
//!   the enforcement); the store is immutable after parse; reads
//!   (`root`/`errors`/`is_clean`) — behavior binds to nodes/handles
//!   with the store as ctx (D4/D5)
//! - `Ast` holds NO src — the [`Doc`](crate::Doc) is the artifact (the
//!   pipeline owns text + tokens + tree); text queries are
//!   `Doc::text(span)` joins (law v4)
//! - every child list is SLOTS (`Vec<XxxRef>`), every slot enum carries
//!   `Error(Handle<ErrorNode>)` — the recovery ladder (D10)
//! - docs ride decl nodes as `DocData` (spans, never text), populated
//!   at allocation — always on (D7)
//!
//! This module re-exports the whole vocabulary FLAT (and the crate
//! root globs it) — consumers never spell a module path; file layout
//! stays free to move.

mod doc;
mod error;
mod expr;
mod handle;
// the derived geometry — its TYPE is public surface (the consumer
// builds the pass over the finished tree and stores it), the module
// itself stays sealed
pub mod index;
mod item;
mod name;
mod pat;
mod path;
mod printer;
mod stmt;
mod store;
mod ty;

pub use doc::{CommentData, DocData};
pub use error::ErrorNode;
pub use handle::{AnyHandle, Arena, Handle, NodeKind, NodeStore};
// the allocation trait behind the parse lane's ONE door (`p.alloc(node)`,
// the Parser's) — crate-reachable so the parser door and the node
// files' macro-stamped impls resolve it
pub(crate) use handle::Allocate;
pub use index::TreeIndex;
pub use name::Name;
pub use store::{Ast, NodeKindId};
// the construction macros ride the same chain (crate-root reachable
// via the root gate, crate-only visible — the capsule's allocation
// lane). The marker here is LOAD-BEARING, not redundant: macro_rules
// items are module-private at definition (no vis syntax), so a `pub
// use` binding of one caps at pub(crate) and E0364 refuses the `pub`
// spelling — the seal alone cannot publicize this chain.
pub use crate::lexer::span::Span;
pub(crate) use handle::{plain_alloc, slot_alloc, slot_any, slot_children, slot_span};
// the name table (`sym`/`Interner`/`IdentId`) is owned by this frontend
// crate at `crate::sym` and re-exported at the crate root

// the shared path segment — expr paths, type paths, and pattern paths
pub use path::PathSeg;

// items
pub use item::{
    item_is_async, item_linkage, item_vis, AliasNode, EnumMemberNode, EnumNode, FieldDeclNode,
    FieldRef, FnNode, ImportClause, ImportName, ImportNode, InterfaceNode, ItemRef, Linkage,
    MemberRef, MethodDeclNode, MethodRef, ModKind, ModifierNode, ModuleConstNode, ModuleNode,
    ParamNode, ParamRef, PrimitiveNode, SelfParamNode, Specifier, StructNode, Vis,
};
// statements
pub use stmt::{
    BreakNode, ContinueNode, ElseBranch, ForCNode, ForOfNode, IfNode, LetStmtNode, ReturnNode,
    StmtRef, WhenStmtNode, WhileNode,
};
// expressions
pub use expr::{
    expr_children, ArrayLitNode, ArrayRepeatNode, AssertNode, AssignNode, AsyncBlockNode,
    AwaitNode, BinOp, BinaryNode, BlockNode, CallNode, CastNode, ExprRef, FPartAst, FStrNode,
    FieldInit, FieldNode, IfExprNode, IndexNode, InterpolationExpr, InterpolationRef, LambdaNode,
    Lit, LitNode, MethodNode, PathNode, RecordLitNode, SelfNode, TupleNode, TypeidNode, UnOp,
    UnaryNode, WhenArmNode, WhenExprNode,
};
// types + patterns
pub use pat::{PatElseNode, PatLitNode, PatPathNode, PatRef, PatWildNode};
pub use ty::{
    SelfTyNode, TyArrayNode, TyFnNode, TyOptNode, TyPathNode, TyRef, TyTupleNode, TyUnionNode,
};

// the tree renderer — AstPrinter + PrintNode are the whole face; the
// value companions are private impl
pub use printer::{AstPrinter, PrintNode};
