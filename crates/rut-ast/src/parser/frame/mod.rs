//! The frame stack: `Done` (a completed child's result,
//! handed to the parent through the parser's inbox), `Step` (a frame's
//! next action — push a child, pop with a result, or request the one
//! recovery transaction), and `Frame` (one kind per grammar rule; each
//! holds the children collected so far and the stage it suspended at).
//! Each frame struct is the file named for it beside this surface —
//! its stage enum, its constructor, `step`, `absorb` and the helpers
//! only it uses; the recovery transaction is `parser::recover`'s.
//!
//! v2: children travel as SLOTS (`ItemRef`, `StmtRef`, …); a failed
//! child FENCES — the recovery transaction allocates an `ErrorNode`
//! into the very list the region belongs to, carrying the region's
//! diags. `Step::Recover(RecoverReq)` is the ONE request path; the
//! driver pushes `Frame::Recover(RecoverFrame)` which runs the one
//! delimiter-aware skipper and answers `Done::Fenced(Fenced { .. })`.

mod alias;
mod atom;
mod block;
mod const_;
mod enum_;
mod export;
mod expr;
mod fstring;
mod function;
mod if_;
mod import;
mod interface;
mod lambda;
mod method;
mod module;
mod params;
mod pattern;
mod primitive;
mod stmt;
mod struct_;
mod surface;
mod type_;
mod type_body;
mod when;

pub(crate) use alias::TypeAliasFrame;
pub(crate) use atom::AtomFrame;
pub(crate) use block::BlockFrame;
pub(crate) use const_::ModuleConstFrame;
pub(crate) use enum_::EnumFrame;
pub(crate) use export::ExportFrame;
pub(crate) use expr::ExprFrame;
pub(crate) use fstring::FStrFrame;
pub(crate) use function::FnFrame;
pub(crate) use if_::IfFrame;
pub(crate) use import::ImportFrame;
pub(crate) use interface::InterfaceFrame;
pub(crate) use lambda::LambdaFrame;
pub(crate) use method::MethodFrame;
pub(crate) use module::ModuleFrame;
pub(crate) use params::ParamsFrame;
pub(crate) use pattern::PatternFrame;
pub(crate) use primitive::PrimitiveFrame;
pub(crate) use stmt::StmtFrame;
pub(crate) use struct_::TyDeclFrame;
pub(crate) use surface::SurfaceFrame;
pub(crate) use type_::TypeFrame;
pub(crate) use type_body::TypeBodyFrame;
pub(crate) use when::WhenFrame;

use crate::lexer::span::{Span, MAX_DEPTH};
use crate::parser::head::ItemHeadKind;
use crate::parser::recover::RecoverFrame;
use crate::parser::Parser;
use crate::{
    BlockNode, ErrorNode, ExprRef, Handle, IfNode, ItemRef, Linkage, ModKind, ModifierNode,
    ModuleNode, ParamRef, PatRef, StmtRef, TyRef,
};

/// The ONE structural depth record a frame hands its parent: the local
/// AST-parent height `n` and the opener/operator `at` of the deepest
/// crossing child (the diagnostic anchor; never an enclosing node).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Depth {
    pub(crate) n: u32,
    pub(crate) at: Span,
}

impl Depth {
    pub(crate) const ZERO: Depth = Depth {
        n: 0,
        at: Span { lo: 0, hi: 0 },
    };

    pub(crate) fn new(n: u32, at: Span) -> Self {
        debug_assert!(at.lo <= at.hi, "a depth anchor is an ordered span");
        Depth { n, at }
    }

    /// Fold by max height, keeping the crossing `at` of the deeper child.
    pub(crate) fn max(self, other: Depth) -> Depth {
        if other.n > self.n {
            other
        } else {
            self
        }
    }

    /// One structural AST parent over the deepest child. A real child
    /// (n > 0) keeps its crossing opener/operator; a leaf parent anchors
    /// at its own opener/operator. A poisoned `n` is `MAX_DEPTH + 1` —
    /// one past every budget — and cannot overflow.
    pub(crate) fn wrap(child: Depth, opener: Span) -> Depth {
        if child.n > 0 {
            Depth {
                n: child.n + 1,
                at: child.at,
            }
        } else {
            Depth { n: 1, at: opener }
        }
    }

    /// The fenced/poison depth: strictly past the budget so enclosing
    /// checks stay silent (the one `nesting too deep` row is already
    /// reported) and a consumer can tell a poisoned hand-off apart from
    /// a child sitting exactly on the budget.
    pub(crate) fn poison(at: Span) -> Depth {
        Depth {
            n: MAX_DEPTH + 1,
            at,
        }
    }

    /// Is this hand-off past the budget (a depth refusal already fired)?
    pub(crate) fn is_poisoned(self) -> bool {
        self.n > MAX_DEPTH
    }
}

/// A popped frame's result. `Failed` means the child bailed after its
/// own diagnostic — the parent fences the region. Every completed
/// child carries its structural `Depth` whole — the typed slot and the
/// hand-off record travel together, no parser field between them.
#[derive(Debug)]
pub(crate) enum Done {
    /// the real root — the module frame's own EOF allocation
    Root(Handle<ModuleNode>),
    Item(ItemRef, Depth),
    Stmt(StmtRef, Depth),
    If(Handle<IfNode>, Depth),
    Expr(ExprRef, Depth),
    /// a block's tail expression — the `}`-closed last statement
    /// (no `;`): handed to the enclosing `BlockFrame`, which records it
    /// as the block's implicit value
    TailExpr(ExprRef, Depth),
    Block(Handle<BlockNode>, Depth),
    Ty(TyRef, Depth),
    Pat(PatRef, Depth),
    Members(Vec<ParamRef>, Depth),
    Method(crate::MethodRef, Depth),
    /// a struct/interface/host-struct body: (fields, methods, the brace
    /// pair's span — braces included; the decl node's `body_span`, the
    /// LSP head slice's right cut — and whether the body's own `}`
    /// landed; EOF did not close it)
    Body(
        Vec<crate::FieldRef>,
        Vec<crate::MethodRef>,
        Span,
        bool,
        Depth,
    ),
    WhenParts {
        scrut: ExprRef,
        arms: Vec<Handle<crate::WhenArmNode>>,
        depth: Depth,
    },
    /// THE fence: the recovery transaction's or the depth refusal's
    /// result — the ErrorNode VALUE (unallocated: the frame that keeps
    /// it lands it, in the list it belongs to), the slot it would have
    /// filled, and the hand-off `Depth` (`Depth::ZERO` for a grammar
    /// fence, `Depth::poison(at)` for a refusal). Each absorbing frame
    /// converts it itself; the item frames through
    /// [`Parser::item_fenced`](crate::parser::Parser::item_fenced).
    Fenced(Fenced),
    Failed,
}

/// THE fence: the recovery transaction's or the depth refusal's result —
/// the ErrorNode VALUE (the frame that keeps it lands it through
/// `p.alloc`; the item frames land once through `item_fenced`), the
/// slot it would have filled, and the hand-off Depth (`Depth::ZERO` for
/// a grammar fence, `Depth::poison(at)` for a refusal).
#[derive(Debug)]
pub(crate) struct Fenced {
    pub(crate) error: ErrorNode,
    pub(crate) kind: FenceKind,
    pub(crate) depth: Depth,
}

impl Done {
    /// The hand-off `Depth` of a completed child — the field of the
    /// `Done` an absorbing frame reads (`Depth::ZERO` for the shells
    /// that carry no child depth).
    pub(crate) fn depth(&self) -> Depth {
        match self {
            Done::Item(_, d)
            | Done::Stmt(_, d)
            | Done::If(_, d)
            | Done::Expr(_, d)
            | Done::TailExpr(_, d)
            | Done::Block(_, d)
            | Done::Ty(_, d)
            | Done::Pat(_, d)
            | Done::Members(_, d)
            | Done::Method(_, d)
            | Done::Body(.., d) => *d,
            Done::WhenParts { depth, .. } => *depth,
            Done::Fenced(f) => f.depth,
            Done::Root(_) | Done::Failed => Depth::ZERO,
        }
    }
}

/// One driver stack slot: the frame plus its `FrameEntry` record.
pub(crate) struct FrameSlot {
    pub(crate) frame: Frame,
    pub(crate) entry: FrameEntry,
}

/// What result the fenced child would have produced, so an item frame
/// (whose absorbs live in `item.rs`) receives the typed shallow child
/// instead of the raw `Fenced` marker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FenceKind {
    Item,
    Member,
    Stmt,
    Expr,
    Ty,
    Pat,
    Block,
    If,
    When,
    FStr,
}

/// The recovery boundary a request asks the one skipper to stop at.
#[allow(clippy::enum_variant_names)] // `NextBoundary` is the relayed API spelling
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Boundary {
    Semicolon,
    BalancedBrace,
    BalancedParen,
    Comma,
    NextBoundary,
}

/// One frame-entry transaction record, captured by the driver when a
/// frame is pushed: where the diagnostic watermark stood and the
/// opener the frame was entered on. A specific diagnostic (diag_len
/// increased) suppresses the generic row; only a silent failure gets
/// the generic `expected ...` row.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FrameEntry {
    pub(crate) diag_len: usize,
    pub(crate) opener: Span,
}

impl FrameEntry {
    pub(crate) fn capture(p: &Parser) -> Self {
        FrameEntry {
            diag_len: p.diags.rows().len(),
            opener: p.span(),
        }
    }
}

/// The one recovery request: a fence kind (which typed Error slot the
/// parent receives), the region start byte, the offending span (the
/// diagnostic anchor / opener), and the boundary the skipper stops at.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RecoverReq {
    pub(crate) kind: FenceKind,
    pub(crate) region_lo: u32,
    pub(crate) offender: Span,
    pub(crate) boundary: Boundary,
}

pub(crate) enum Step {
    Push(Frame),
    Pop(Done),
    Recover(RecoverReq),
}

pub(crate) enum Frame {
    Module(ModuleFrame),
    Export(ExportFrame),
    Import(ImportFrame),
    Alias(TypeAliasFrame),
    ModuleConst(ModuleConstFrame),
    Enum(EnumFrame),
    Struct(TyDeclFrame),
    Interface(InterfaceFrame),
    Fn(FnFrame),
    Method(MethodFrame),
    Surface(SurfaceFrame),
    Primitive(PrimitiveFrame),
    TypeBody(TypeBodyFrame),
    Params(ParamsFrame),
    Block(BlockFrame),
    Stmt(StmtFrame),
    If(IfFrame),
    When(WhenFrame),
    Pattern(PatternFrame),
    Type(TypeFrame),
    Expr(ExprFrame),
    Atom(AtomFrame),
    Lambda(LambdaFrame),
    FStr(FStrFrame),
    Recover(RecoverFrame),
}

impl Frame {
    /// THE ENTRY TABLE — the frame a declaration head enters, one line per
    /// kind: each frame's own constructor says how it is built (the word it
    /// consumes, the modifier it records). A refused head enters no frame —
    /// its list frame owns the refusal.
    pub(crate) fn entered(p: &mut Parser, kind: ItemHeadKind, mods: Vec<ModifierNode>) -> Frame {
        match kind {
            ItemHeadKind::Import => Frame::Import(ImportFrame::at_keyword(mods)),
            ItemHeadKind::Export => Frame::Export(ExportFrame::new()),
            ItemHeadKind::Const => Frame::ModuleConst(ModuleConstFrame::new(mods)),
            ItemHeadKind::Type => Frame::Alias(TypeAliasFrame::new(mods)),
            ItemHeadKind::Enum => Frame::Enum(EnumFrame::new(mods)),
            ItemHeadKind::Struct => Frame::Struct(TyDeclFrame::new(mods)),
            ItemHeadKind::Interface => Frame::Interface(InterfaceFrame::new(mods)),
            ItemHeadKind::Fn => Frame::Fn(FnFrame::new(mods)),
            ItemHeadKind::AsyncFn => Frame::Fn(FnFrame::entered_on(p, mods, ModKind::Async)),
            ItemHeadKind::OfferFn => Frame::Fn(FnFrame::entered_on(p, mods, ModKind::Offer)),
            ItemHeadKind::HostFn | ItemHeadKind::HostAsyncFn => {
                Frame::Surface(SurfaceFrame::new(Linkage::Host, mods))
            }
            ItemHeadKind::IntrinsicFn
            | ItemHeadKind::IntrinsicStruct
            | ItemHeadKind::IntrinsicPrimitive => {
                Frame::Surface(SurfaceFrame::new(Linkage::Intrinsic, mods))
            }
            ItemHeadKind::PublicScoped
            | ItemHeadKind::ModuleLet
            | ItemHeadKind::StatementKeyword
            | ItemHeadKind::PrimitiveRefused => {
                unreachable!("a refused head enters no frame ({kind:?})")
            }
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser, done: Option<Done>) -> Step {
        match done {
            None => match self {
                Frame::Module(f) => f.step(p),
                Frame::Export(f) => f.step(p),
                Frame::Import(f) => f.step(p),
                Frame::Alias(f) => f.step(p),
                Frame::ModuleConst(f) => f.step(p),
                Frame::Enum(f) => f.step(p),
                Frame::Struct(f) => f.step(p),
                Frame::Interface(f) => f.step(p),
                Frame::Fn(f) => f.step(p),
                Frame::Method(f) => f.step(p),
                Frame::Surface(f) => f.step(p),
                Frame::Primitive(f) => f.step(p),
                Frame::TypeBody(f) => f.step(p),
                Frame::Params(f) => f.step(p),
                Frame::Block(f) => f.step(p),
                Frame::Stmt(f) => f.step(p),
                Frame::If(f) => f.step(p),
                Frame::When(f) => f.step(p),
                Frame::Pattern(f) => f.step(p),
                Frame::Type(f) => f.step(p),
                Frame::Expr(f) => f.step(p),
                Frame::Atom(f) => f.step(p),
                Frame::Lambda(f) => f.step(p),
                Frame::FStr(f) => f.step(p),
                Frame::Recover(f) => f.step(p),
            },
            Some(d) => match self {
                Frame::Module(f) => f.absorb(p, d),
                Frame::Export(f) => f.absorb(p, d),
                Frame::Import(f) => f.absorb(p, d),
                Frame::Alias(f) => f.absorb(p, d),
                Frame::ModuleConst(f) => f.absorb(p, d),
                Frame::Enum(f) => f.absorb(p, d),
                Frame::Struct(f) => f.absorb(p, d),
                Frame::Interface(f) => f.absorb(p, d),
                Frame::Fn(f) => f.absorb(p, d),
                Frame::Method(f) => f.absorb(p, d),
                Frame::Surface(f) => f.absorb(p, d),
                Frame::Primitive(f) => f.absorb(p, d),
                Frame::TypeBody(f) => f.absorb(p, d),
                Frame::Params(f) => f.absorb(p, d),
                Frame::Block(f) => f.absorb(p, d),
                Frame::Stmt(f) => f.absorb(p, d),
                Frame::If(f) => f.absorb(p, d),
                Frame::When(f) => f.absorb(p, d),
                Frame::Pattern(f) => f.absorb(p, d),
                Frame::Type(f) => f.absorb(p, d),
                Frame::Expr(f) => f.absorb(p, d),
                Frame::Atom(f) => f.absorb(p, d),
                Frame::Lambda(f) => f.absorb(p, d),
                Frame::FStr(f) => f.absorb(p, d),
                Frame::Recover(f) => f.absorb(p, d),
            },
        }
    }

    /// The ONE depth budget: how many structural AST parents the frame
    /// itself owns while active. `If` precharges its node plus its body
    /// block (2); a precharged body `Block` owns 0 because its parent
    /// already charged the block node; a `while`/`for` statement owns
    /// its node plus its body block (2). `RecoverFrame` is not an AST
    /// parent and charges 0.
    pub(crate) fn depth_cost(&self) -> u32 {
        match self {
            Frame::Block(f) => f.depth_cost(),
            Frame::Stmt(f) => f.depth_cost(),
            Frame::If(_) => 2,
            Frame::Expr(f) => f.depth_cost(),
            Frame::When(_)
            | Frame::Type(_)
            | Frame::Lambda(_)
            | Frame::FStr(_)
            | Frame::Pattern(_) => 1,
            Frame::Module(_)
            | Frame::Export(_)
            | Frame::Import(_)
            | Frame::Alias(_)
            | Frame::ModuleConst(_)
            | Frame::Enum(_)
            | Frame::Struct(_)
            | Frame::Interface(_)
            | Frame::Fn(_)
            | Frame::Method(_)
            | Frame::Surface(_)
            | Frame::Primitive(_)
            | Frame::TypeBody(_)
            | Frame::Params(_)
            | Frame::Atom(_)
            | Frame::Recover(_) => 0,
        }
    }

    /// Does this frame own a `while`/`for` loop construct (whose
    /// over-depth skip consumes its balanced body)?
    pub(crate) fn is_loop_frame(&self) -> bool {
        matches!(self, Frame::Stmt(f) if f.is_loop())
    }

    /// The diagnostic watermark the recovery fence starts from. An
    /// iterative frame keeps its own per-item `FrameEntry`; a plain
    /// frame uses the driver's slot record.
    pub(crate) fn recovery_mark(&self, slot: &FrameEntry) -> usize {
        match self {
            Frame::Module(f) => f.entry.diag_len,
            Frame::TypeBody(f) => f.entry.diag_len,
            Frame::Params(f) => f.entry.diag_len,
            Frame::Enum(f) => f.entry.diag_len,
            Frame::Primitive(f) => f.entry.diag_len,
            _ => slot.diag_len,
        }
    }

    /// The kind of shallow child a refused push would have completed.
    pub(crate) fn fence_kind(&self) -> FenceKind {
        match self {
            Frame::Module(_) => FenceKind::Item,
            Frame::Type(_) => FenceKind::Ty,
            Frame::Pattern(_) => FenceKind::Pat,
            Frame::Block(_) => FenceKind::Block,
            Frame::If(_) => FenceKind::If,
            Frame::When(_) => FenceKind::When,
            Frame::FStr(_) => FenceKind::FStr,
            Frame::Stmt(_) => FenceKind::Stmt,
            _ => FenceKind::Expr,
        }
    }

    /// The opener/offending token of every frame, stored before its
    /// opener was consumed — never a cursor fallback.
    pub(crate) fn offender_span(&self) -> Span {
        match self {
            Frame::Block(f) => f.opener(),
            Frame::Stmt(f) => f.opener(),
            Frame::If(f) => f.opener(),
            Frame::When(f) => f.opener(),
            Frame::Pattern(f) => f.opener(),
            Frame::Expr(f) => f.opener(),
            Frame::Atom(f) => f.opener(),
            Frame::Type(f) => f.opener(),
            Frame::Lambda(f) => f.opener(),
            Frame::FStr(f) => f.opener(),
            Frame::Recover(f) => f.opener(),
            Frame::Module(_)
            | Frame::Export(_)
            | Frame::Import(_)
            | Frame::Alias(_)
            | Frame::ModuleConst(_)
            | Frame::Enum(_)
            | Frame::Struct(_)
            | Frame::Interface(_)
            | Frame::Fn(_)
            | Frame::Method(_)
            | Frame::Surface(_)
            | Frame::Primitive(_)
            | Frame::TypeBody(_)
            | Frame::Params(_) => Span::new(0, 0),
        }
    }
}
