//! The frame stack: `Done` (a completed child's result), `Step` (a
//! frame's next action — push a child, pop with a result, or request
//! the one recovery transaction), `Frame` (one kind per grammar rule;
//! each holds the children collected so far and the stage it suspended
//! at), and `Inbox` — the resume slot the resume-slot law gives every
//! yielding frame.
//!
//! A frame is a suspended grammar rule, and its whole suspension state
//! is its own: the stage it yielded at, the children it has collected,
//! and its inbox. A frame has ONE verb, `step`, which begins at the
//! inbox: `None` is the frame's first entry (the body runs from its
//! head); a delivered `Done` is its resumption (the body continues
//! where it yielded, by its stage). The driver never carries a result
//! across a turn and no frame verb takes one as a parameter: a popped
//! child's result — or a depth refusal's fence — is delivered into the
//! frame's inbox (`Frame::deliver` → `Inbox::deliver`) and read exactly
//! once by its next `step`. A frame never feeds itself a `Done` either:
//! a result it synthesizes for one of its own stages goes to that
//! stage's helper as the unwrapped payload.
//!
//! Each frame struct is the file named for it beside this surface —
//! its stage enum, its constructor, `step`, its `deliver` door and the
//! helpers only it uses; the recovery transaction is `parser::recover`'s.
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
use crate::parser::recover::RecoverFrame;
use crate::parser::Parser;
use crate::{
    BlockNode, ErrorNode, ExprRef, Handle, IfNode, ItemRef, ModuleNode, ParamRef, PatRef, StmtRef,
    TyRef,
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

/// A popped frame's result, delivered into the parent frame's inbox.
/// `Failed` means the child bailed after its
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
    /// fence, `Depth::poison(at)` for a refusal). Each resuming frame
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
    /// `Done` a resuming frame reads (`Depth::ZERO` for the shells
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

/// The resume slot — the resume-slot law's one field: the result a frame's
/// child returned (or a depth refusal's fence), delivered into the frame
/// before its next `step`. A frame's suspension state is its own: the stage
/// it yielded at, the children it has collected, and this slot. The driver
/// carries no result across a turn; no frame verb takes one as a parameter.
pub(crate) struct Inbox(Option<Done>);

impl Inbox {
    /// a fresh frame's slot — every yielding constructor spells
    /// `Inbox::EMPTY`; empty until its first child returns
    pub(crate) const EMPTY: Inbox = Inbox(None);

    /// The frame's one read, the first line of its `step`: `None` is the
    /// frame's first entry, a result is its resumption.
    pub(crate) fn take(&mut self) -> Option<Done> {
        self.0.take()
    }

    /// The one write behind every frame's `deliver` door: a popped child's
    /// result lands here and is read once, by the frame's next `step`.
    fn deliver(&mut self, d: Done) {
        debug_assert!(self.0.is_none(), "a popped result is delivered once");
        self.0 = Some(d);
    }
}

/// What result the fenced child would have produced, so an item frame
/// (which convert it through `Parser::item_fenced`) receives the typed
/// shallow child instead of the raw `Fenced` marker.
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
    /// THE ONE VERB: resume the frame from its inbox — `None` is its
    /// first entry (the body runs from its head), a delivered result is
    /// its resumption (the body continues where it yielded).
    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        match self {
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
        }
    }

    /// Deliver a popped child's result — or a depth refusal's fence — into
    /// the frame's inbox; its next `step` reads it. Each frame owns its door.
    pub(crate) fn deliver(&mut self, d: Done) {
        match self {
            Frame::Module(f) => f.deliver(d),
            Frame::Export(f) => f.deliver(d),
            Frame::Import(f) => f.deliver(d),
            Frame::Alias(f) => f.deliver(d),
            Frame::ModuleConst(f) => f.deliver(d),
            Frame::Enum(f) => f.deliver(d),
            Frame::Struct(f) => f.deliver(d),
            Frame::Interface(f) => f.deliver(d),
            Frame::Fn(f) => f.deliver(d),
            Frame::Method(f) => f.deliver(d),
            Frame::Surface(f) => f.deliver(d),
            Frame::Primitive(f) => f.deliver(d),
            Frame::TypeBody(f) => f.deliver(d),
            Frame::Params(f) => f.deliver(d),
            Frame::Block(f) => f.deliver(d),
            Frame::Stmt(f) => f.deliver(d),
            Frame::If(f) => f.deliver(d),
            Frame::When(f) => f.deliver(d),
            Frame::Pattern(f) => f.deliver(d),
            Frame::Type(f) => f.deliver(d),
            Frame::Expr(f) => f.deliver(d),
            Frame::Atom(f) => f.deliver(d),
            Frame::Lambda(f) => f.deliver(d),
            // the two frames that yield no child are never delivered one
            Frame::FStr(_) | Frame::Recover(_) => {
                unreachable!("a frame that yields no child receives no result")
            }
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
