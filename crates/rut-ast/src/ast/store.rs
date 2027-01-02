//! The capsule store (D4): per-kind private arenas, the root — and
//! NOTHING else. NO `src` (the text is the [`Doc`](crate::Doc)'s — text
//! queries are `Doc::text(span)` joins), no flat kind enum, no public
//! fields, NO interner (the session's table rides the parse entry by
//! `&mut` — the one-way interner law: the store is structure only).
//!
//! THE ARTIFACT LAW (v4): `Ast` stores PURE STRUCTURE — the typed
//! nodes, their spans/verdicts. Every door is a method; reads live on
//! nodes/handles with the store as ctx. The derived geometry is no
//! exception: [`TreeIndex`] is a pass the consumer builds over the
//! finished tree (`TreeIndex::build`), never a cell behind it.
//!
//! THE MUTATION LAW: `&ctx` methods ask the store, `&mut ctx` methods
//! tell it — and only the in-crate parse lane tells it (`new`, `alloc`,
//! `set_root`, `set_errors`). The store is constructed once and is
//! immutable after `Doc::parse`; node fields are never mutated outside
//! those doors. The doors' `pub(crate)` markers stay load-bearing under
//! the seal: the sealed module gates the PATHS, a method's own
//! visibility gates the CALL — drop the marker and the door is
//! method-private, unreachable even in-crate.

use crate::lexer::diag::{Diag, DIAG_MAX};
use crate::lexer::span::Span;

use crate::ast::handle::{AnyHandle, Arena, Handle, HasSpan, NodeKind, NodeStore};

// ---- the node inventory: one private arena per kind ----
//
// Every node kind in the tree, exactly once, as `field: Ty => Variant,
// "Wire"`. The macro wires the fields, the NodeStore impls (typed
// `allocate`/`get`), the `NodeKindId` enum (one variant per row — a
// kind CANNOT lack one: the arity forces it), and the NodeKind stamps
// — `KIND` is the row's own variant and `NAME` the single
// printable-name table (a kind CANNOT lack a name either; variant and
// label are separate columns because a pair shares a label — `If` the
// statement and `If` the expression). The printer's labels read that
// one `NodeKind::NAME` table.
macro_rules! arenas {
    ($($rest:tt)*) => {
        arenas_munch!(@emit []; $($rest)*);
    };
}

// the muncher — one expansion per kind (its own macro so the catch-all
// entry above can never re-match the recursion). A row may carry a
// trailing `(expr)` — the kind's absence rule for the completeness
// query (the slots whose `None` makes the node incomplete).
macro_rules! arenas_munch {
    // step: carry one row (variant, name, field, ty, incompleteness)
    (@emit [$($acc:tt)*];
        $field:ident : $ty:ty => $variant:ident , $name:literal $(($inc:expr))?
        $(, $($rest:tt)* )?
    ) => {
        arenas_munch!(
            @emit
            [$($acc)* [$variant $name $field [$ty] [$($inc)?]]]
            ;
            $( $($rest)* )?
        );
    };
    // base: every kind carries its row — emit the store
    (@emit [$(
        [$variant:ident $name:tt $field:ident [$ty:tt] [$($inc:tt)*]]
    )*];) => {
        /// The arena kind — one variant per row of the inventory,
        /// stamped by the `arenas!` macro (unique by construction).
        /// The CLOSED vocabulary the generic lanes match on:
        /// `AnyHandle::kind` carries it, and a bogus kind is
        /// unrepresentable — the compiler refuses it. The derived
        /// order is the inventory's row order (the index's
        /// deterministic tie-break rides it)
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum NodeKindId {
            $($variant),*
        }

        pub struct Ast {
            $( $field: Arena<$ty>, )*
            root: Option<Handle<crate::ast::item::ModuleNode>>,
            /// the ordered diag rows (the FLAT view — the panel). The
            /// POSITIONAL view is the `ErrorNode`s in the streams; the
            /// same rows, two shapes. Parse-lane-written only.
            errors: Vec<Diag>,
        }

        impl Ast {
            /// the empty store — the parse lane's first call
            #[allow(clippy::new_without_default)] // a Default would
            // suggest Ast::default() elsewhere; the store is BORN in
            // the parse lane, one constructor, one story
            pub(crate) fn new() -> Ast {
                Ast {
                    $( $field: Arena::empty(), )*
                    root: None,
                    errors: Vec::new(),
                }
            }
            /// construction (parse lane): land a complete node in its
            /// arena — the ONE allocation door behind every
            /// `XNode { .. }.allocate(ctx)` AND every `alloc_plain`
            /// (that door delegates here), so the allocation law's one
            /// sentence — the span is ordered — is stated here and
            /// nowhere else
            pub(crate) fn alloc<T: NodeStore>(&mut self, node: T) -> Handle<T> {
                let Span { lo, hi } = node.span();
                debug_assert!(lo <= hi, "{} span {lo}..{hi} inverts", T::NAME);
                Handle::new(T::arena_mut(self).insert(node))
            }
            /// construction (parse lane): seal the root — exactly once
            pub(crate) fn set_root(&mut self, root: Handle<crate::ast::item::ModuleNode>) {
                debug_assert!(self.root.is_none(), "the root is sealed once");
                self.root = Some(root);
            }
            /// construction (parse lane): the ordered diag rows
            pub(crate) fn set_errors(&mut self, diags: Vec<Diag>) {
                debug_assert!(
                    diags.len() <= DIAG_MAX + 1,
                    "a finished panel holds DIAG_MAX rows plus at most the one summary row ({})",
                    diags.len()
                );
                self.errors = diags;
            }

            // ---- reads ----
            /// the root's Copy handle — the walk door
            pub fn root(&self) -> Handle<crate::ast::item::ModuleNode> {
                self.root.expect("the parse lane always sets the root")
            }
            /// the FLAT error view, source order (the panel). The
            /// positional view is the ErrorNodes in the streams.
            pub fn errors(&self) -> &[Diag] {
                &self.errors
            }
            /// O(1) — the fmt/compiler refusal gate
            pub fn is_clean(&self) -> bool {
                self.errors.is_empty()
            }
        }

        $( impl NodeStore for $ty {
            fn arena(ast: &Ast) -> &Arena<Self> { &ast.$field }
            fn arena_mut(ast: &mut Ast) -> &mut Arena<Self> { &mut ast.$field }
        } )*
        $( impl crate::ast::handle::HasSpan for $ty {
            fn span(&self) -> crate::lexer::span::Span { self.span }
        } )*
        $( impl NodeKind for $ty {
            const KIND: NodeKindId = NodeKindId::$variant;
            const NAME: &'static str = $name;
        } )*
        // the completeness impl — default complete, or the row's
        // absence rule (a closure over the node, bound in the row's
        // own hygiene context)
        $( incomplete_impl!($ty, [$($inc)*]); )*

        /// the kind dispatch — one arm per stamped kind (the enum's
        /// own match; the macro's arity keeps it exhaustive). Every
        /// address is minted by the tree, so the read is total.
        pub(crate) fn span_of_any(ast: &Ast, h: AnyHandle) -> Span {
            match h.kind {
                $(
                    NodeKindId::$variant => ast.$field.get(h.idx).span(),
                )*
            }
        }

        /// the completeness query's dispatch — the per-kind absence
        /// rules above, over the same inventory.
        pub(crate) fn incomplete_of_any(ast: &Ast, h: AnyHandle) -> bool {
            match h.kind {
                $(
                    NodeKindId::$variant => {
                        <$ty as crate::ast::handle::IsIncomplete>::is_incomplete(
                            ast.$field.get(h.idx),
                        )
                    }
                )*
            }
        }

        /// the children dispatch — one arm per stamped kind, each the
        /// typed node's own `NodeChildren` declaration beside its
        /// fields (a kind without an impl fails to compile here — the
        /// inventory's arity forces the declaration).
        pub(crate) fn children_of_any(ast: &Ast, h: AnyHandle, visit: &mut dyn FnMut(AnyHandle)) {
            match h.kind {
                $(
                    NodeKindId::$variant => <$ty as crate::ast::handle::NodeChildren>::children(
                        Handle::new(h.idx),
                        ast,
                        visit,
                    ),
                )*
            }
        }

    };
}

// the completeness impl — default complete, or the row's absence rule.
// The row spells a CLOSURE over the node (`|n: &Self| ..`), so its
// bindings live in the row's own hygiene context.
macro_rules! incomplete_impl {
    ($ty:ty, []) => {
        impl crate::ast::handle::IsIncomplete for $ty {}
    };
    ($ty:ty, [$($inc:tt)*]) => {
        impl crate::ast::handle::IsIncomplete for $ty {
            fn is_incomplete(&self) -> bool {
                #[allow(clippy::redundant_closure_for_method_calls)]
                ($($inc)*)(self)
            }
        }
    };
}

arenas! {
    // items
    modules: crate::ast::item::ModuleNode => Module, "Module",
    imports: crate::ast::item::ImportNode => Import, "Import" (
        |n: &Self| !n.closed
    ),
    aliases: crate::ast::item::AliasNode => Alias, "Alias",
    module_consts: crate::ast::item::ModuleConstNode => ModuleConst, "ModuleConst",
    enums: crate::ast::item::EnumNode => Enum, "Enum" (|n: &Self| !n.closed),
    structs: crate::ast::item::StructNode => Struct, "Struct" (|n: &Self| !n.closed),
    interfaces: crate::ast::item::InterfaceNode => Interface, "Interface" (|n: &Self| !n.closed),
    fns: crate::ast::item::FnNode => Fn, "Fn" (|n: &Self| !n.closed),
    primitives: crate::ast::item::PrimitiveNode => Primitive, "Primitive" (|n: &Self| !n.closed),
    // members
    field_decls: crate::ast::item::FieldDeclNode => FieldDecl, "FieldDecl",
    method_decls: crate::ast::item::MethodDeclNode => MethodDecl, "MethodDecl",
    enum_members: crate::ast::item::EnumMemberNode => EnumMember, "EnumMember",
    params: crate::ast::item::ParamNode => Param, "Param",
    self_params: crate::ast::item::SelfParamNode => SelfParam, "SelfParam",
    // statements
    let_stmts: crate::ast::stmt::LetStmtNode => LetStmt, "LetStmt",
    if_stmts: crate::ast::stmt::IfNode => If, "If",
    whiles: crate::ast::stmt::WhileNode => While, "While",
    for_ofs: crate::ast::stmt::ForOfNode => ForOf, "ForOf",
    for_cs: crate::ast::stmt::ForCNode => ForC, "ForC",
    returns: crate::ast::stmt::ReturnNode => Return, "Return",
    breaks: crate::ast::stmt::BreakNode => Break, "Break",
    continues: crate::ast::stmt::ContinueNode => Continue, "Continue",
    when_stmts: crate::ast::stmt::WhenStmtNode => WhenStmt, "WhenStmt",
    // expressions
    blocks: crate::ast::expr::BlockNode => Block, "Block" (|n: &Self| !n.closed),
    lits: crate::ast::expr::LitNode => Lit, "Lit",
    paths: crate::ast::expr::PathNode => Path, "Path",
    selfs: crate::ast::expr::SelfNode => SelfExpr, "Self",
    calls: crate::ast::expr::CallNode => Call, "Call" (|n: &Self| n.rparen.is_none()),
    methods: crate::ast::expr::MethodNode => Method, "Method" (
        |n: &Self| n.member.is_none() || n.rparen.is_none()
    ),
    fields: crate::ast::expr::FieldNode => Field, "Field",
    indexes: crate::ast::expr::IndexNode => Index, "Index",
    asserts: crate::ast::expr::AssertNode => Assert, "Assert",
    unaries: crate::ast::expr::UnaryNode => Unary, "Unary",
    binaries: crate::ast::expr::BinaryNode => Binary, "Binary",
    assigns: crate::ast::expr::AssignNode => Assign, "Assign",
    lambdas: crate::ast::expr::LambdaNode => Lambda, "Lambda",
    fstrs: crate::ast::expr::FStrNode => FStr, "FStr",
    interpolations: crate::ast::expr::InterpolationExpr => Interpolation, "Interpolation",
    record_lits: crate::ast::expr::RecordLitNode => RecordLit, "Record",
    tuples: crate::ast::expr::TupleNode => Tuple, "Tuple",
    array_lits: crate::ast::expr::ArrayLitNode => ArrayLit, "ArrayLit",
    array_repeats: crate::ast::expr::ArrayRepeatNode => ArrayRepeat, "ArrayRepeat",
    when_exprs: crate::ast::expr::WhenExprNode => WhenExpr, "WhenExpr",
    if_exprs: crate::ast::expr::IfExprNode => IfExpr, "If",
    awaits: crate::ast::expr::AwaitNode => Await, "Await",
    async_blocks: crate::ast::expr::AsyncBlockNode => AsyncBlock, "AsyncBlock",
    typeid_exprs: crate::ast::expr::TypeidNode => Typeid, "Typeid",
    casts: crate::ast::expr::CastNode => Cast, "Cast",
    // types
    ty_paths: crate::ast::ty::TyPathNode => TyPath, "TyPath",
    self_tys: crate::ast::ty::SelfTyNode => SelfTy, "SelfTy",
    ty_fns: crate::ast::ty::TyFnNode => TyFn, "TyFn",
    ty_opts: crate::ast::ty::TyOptNode => TyOpt, "TyOpt",
    ty_arrays: crate::ast::ty::TyArrayNode => TyArray, "TyArray",
    ty_tuples: crate::ast::ty::TyTupleNode => TyTuple, "TyTuple",
    ty_unions: crate::ast::ty::TyUnionNode => TyUnion, "TyUnion",
    // patterns
    pat_lits: crate::ast::pat::PatLitNode => PatLit, "PatLit",
    pat_paths: crate::ast::pat::PatPathNode => PatPath, "PatPath",
    pat_wilds: crate::ast::pat::PatWildNode => PatWild, "PatWild",
    pat_elses: crate::ast::pat::PatElseNode => PatElse, "PatElse",
    // arms + recovery
    when_arms: crate::ast::expr::WhenArmNode => WhenArm, "WhenArm",
    error_nodes: crate::ast::error::ErrorNode => Error, "Error",
}

impl Ast {
    /// the node's span — the kind dispatch over the arenas. Every
    /// address is minted by the tree, so the read is total.
    pub fn span_of(&self, h: AnyHandle) -> Span {
        span_of_any(self, h)
    }
    /// the generic completeness query — absence-derived per kind
    /// (a method's member or a call's `rparen` absent, a use without
    /// leaf names): the partial-shape rung's door. The tree always has
    /// something at the cursor; the query says whether it is whole.
    pub fn is_incomplete(&self, h: AnyHandle) -> bool {
        incomplete_of_any(self, h)
    }
}
