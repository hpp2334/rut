//! The frame stack: `Done` (a completed child's result,
//! handed to the parent through the parser's inbox), `Step` (a frame's
//! next action — push a child, pop with a result, or request the one
//! recovery transaction), and `Frame` (one kind per grammar rule; each
//! holds the children collected so far and the stage it suspended at).
//! The structure frames live here and in `item.rs`/`stmt.rs`; the Pratt
//! engine and its helpers live in `expr.rs`; types in `ty.rs`.
//!
//! v2: children travel as SLOTS (`ItemRef`, `StmtRef`, …); a failed
//! child FENCES — the recovery transaction allocates an `ErrorNode`
//! into the very list the region belongs to, carrying the region's
//! diags. `Step::Recover(RecoverReq)` is the ONE request path; the
//! driver pushes `Frame::Recover(RecoverFrame)` which runs the one
//! delimiter-aware skipper and answers `Done::Fenced(Fenced { .. })`.

use crate::lexer::span::{Span, MAX_DEPTH};
use crate::lexer::token::Tok;
use crate::{
    BlockNode, ErrorNode, ExprRef, Handle, IfNode, ItemRef, ModKind, ModifierNode, ModuleNode,
    ParamRef, PatRef, StmtRef, TyRef, Vis,
};

use crate::parser::expr::{AtomFrame, ExprFrame, FStrFrame, LambdaFrame};
use crate::parser::item::{
    classify_export, classify_item, item_head, EnumFrame, FnFrame, ImportFrame, InterfaceFrame,
    ItemHead, MethodFrame, ModuleConstFrame, ParamsFrame, PrimitiveFrame, SurfaceFrame,
    TyDeclFrame, TypeAliasFrame, TypeBodyFrame,
};
use crate::parser::stmt::{BlockFrame, IfFrame, PatternFrame, StmtFrame, WhenFrame};
use crate::parser::ty::TypeFrame;
use crate::parser::Parser;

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
    /// at its own opener/operator.
    pub(crate) fn wrap(child: Depth, opener: Span) -> Depth {
        if child.n > 0 {
            Depth {
                n: child.n.saturating_add(1),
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
/// own diagnostic — the parent fences the region.
#[derive(Debug)]
pub(crate) enum Done {
    Root(Handle<ModuleNode>),
    Item(ItemRef),
    Stmt(StmtRef),
    If(Handle<IfNode>),
    Expr(ExprRef),
    /// a block's tail expression — the `}`-closed last statement
    /// (no `;`): handed to the enclosing `BlockFrame`, which records it
    /// as the block's implicit value
    TailExpr(ExprRef),
    Block(Handle<BlockNode>),
    Ty(TyRef),
    Pat(PatRef),
    Members(Vec<ParamRef>),
    Method(crate::MethodRef),
    /// a struct/interface/host-struct body: (fields, methods, the brace
    /// pair's span — braces included; the decl node's `body_span`, the
    /// LSP head slice's right cut — and whether the body's own `}`
    /// landed; EOF did not close it)
    Body(Vec<crate::FieldRef>, Vec<crate::MethodRef>, Span, bool),
    WhenParts {
        scrut: ExprRef,
        arms: Vec<Handle<crate::WhenArmNode>>,
    },
    /// The ONE depth-budget refusal path: a shallow fence covering the
    /// over-deep construct, handed to the parent so it absorbs it as a
    /// completed shallow child (never `Failed` / ancestor cascade).
    /// `kind` names the typed ERROR slot the parent converts it into;
    /// `consumed_boundary` tells the parent the terminator was already
    /// consumed.
    Fenced(Fenced),
    Failed,
}

/// The typed result of the one recovery transaction.
#[derive(Debug)]
pub(crate) struct Fenced {
    pub(crate) error: Handle<ErrorNode>,
    pub(crate) kind: FenceKind,
    pub(crate) consumed_boundary: bool,
    /// true when the driver refused the child on the depth budget (the
    /// fence is a poisoned depth leaf), false for grammar recovery.
    pub(crate) depth_fenced: bool,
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
    Stmt,
    Expr,
    Ty,
    Pat,
    Block,
    If,
    When,
    FStr,
    #[allow(dead_code)] // the interpolation lane's typed fence kind (later lane)
    Interpolation,
}

/// The recovery boundary a request asks the one skipper to stop at.
#[allow(clippy::enum_variant_names)] // `NextBoundary` is the relayed API spelling
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Boundary {
    Semicolon,
    BalancedBrace,
    BalancedParen,
    #[allow(dead_code)] // part of the recovery boundary contract (array lane)
    BalancedBracket,
    Comma,
    #[allow(dead_code)] // part of the recovery boundary contract (interpolation lane)
    InterpEnd,
    NextBoundary,
}

/// One frame-entry transaction record, captured by the driver when a
/// frame is pushed: where the cursor/diagnostic watermark stood and the
/// opener the frame was entered on. A specific diagnostic (diag_len
/// increased) suppresses the generic row; only a silent failure gets
/// the generic `expected ...` row.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FrameEntry {
    pub(crate) pos: usize,
    pub(crate) diag_len: usize,
    pub(crate) opener: Span,
}

impl FrameEntry {
    pub(crate) fn capture(p: &Parser) -> Self {
        FrameEntry {
            pos: p.pos,
            diag_len: p.diags.len(),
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
            Some(d) => {
                // Item-declaration frames live in `item.rs`; their
                // absorbs stay untouched by mapping the fenced marker
                // to the typed shallow child the refused frame would
                // have produced. Every other frame absorbs `Fenced`
                // itself.
                let d = if self.is_item_frame() {
                    match d {
                        Done::Fenced(f) => match f.kind {
                            FenceKind::Ty => Done::Ty(TyRef::Error(f.error)),
                            FenceKind::Pat => Done::Pat(PatRef::Error(f.error)),
                            FenceKind::Block => Done::Block(p.shallow_block(f.error)),
                            FenceKind::Stmt => Done::Stmt(StmtRef::Error(f.error)),
                            FenceKind::Item => Done::Item(ItemRef::Error(f.error)),
                            FenceKind::Expr
                            | FenceKind::If
                            | FenceKind::When
                            | FenceKind::FStr
                            | FenceKind::Interpolation => Done::Expr(ExprRef::Error(f.error)),
                        },
                        other => other,
                    }
                } else {
                    d
                };
                match self {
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
                }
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

    fn is_item_frame(&self) -> bool {
        matches!(
            self,
            Frame::Import(_)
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
        )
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

// ---- the one recovery frame / delimiter-aware skipper ----

/// The driver's recovery transaction. It consumes the balanced region
/// once through the one delimiter-aware skipper and answers the typed
/// `ErrorNode` fence; the parent `absorb`s it and never re-expects the
/// consumed boundary.
pub(crate) struct RecoverFrame {
    req: RecoverReq,
    diag_mark: usize,
    start_pos: usize,
}

impl RecoverFrame {
    pub(crate) fn new(req: RecoverReq, diag_mark: usize, start_pos: usize) -> Self {
        RecoverFrame {
            req,
            diag_mark,
            start_pos,
        }
    }

    fn step(&mut self, p: &mut Parser) -> Step {
        let consumed = skip_boundary(p, self.req.boundary);
        // progress guarantee: a boundary sitting on the offending token
        // itself (a stray `}` at module scope) consumes that one token
        if p.pos == self.start_pos && !p.at_eof() && p.span().lo == self.req.region_lo {
            p.bump();
        }
        let hi = p.prev_end.max(self.req.region_lo);
        let span = Span::new(self.req.region_lo, hi);
        let diags = p.diags_since(self.diag_mark);
        let error = ErrorNode { span, diags }.alloc_plain(&mut p.ast);
        Step::Pop(Done::Fenced(Fenced {
            error,
            kind: self.req.kind,
            consumed_boundary: consumed,
            depth_fenced: false,
        }))
    }

    fn absorb(&mut self, _p: &mut Parser, _d: Done) -> Step {
        unreachable!("the recovery frame pushes no children")
    }

    pub(crate) fn opener(&self) -> Span {
        self.req.offender
    }
}

/// Is the cursor on a declaration head the one table recognizes (and
/// named), the sync boundary?
fn at_item_boundary(p: &Parser) -> bool {
    match item_head(p) {
        ItemHead::Declaration { kind, named } => kind.is_block_boundary() && named,
        _ => false,
    }
}

fn skip_boundary(p: &mut Parser, boundary: Boundary) -> bool {
    match boundary {
        Boundary::Semicolon => sync_stmt(p),
        Boundary::NextBoundary => sync_item(p),
        Boundary::BalancedBrace => skip_to_group(p, Tok::LBrace, true),
        Boundary::BalancedParen => skip_to_group(p, Tok::LParen, false),
        Boundary::BalancedBracket => skip_to_group(p, Tok::LBracket, false),
        Boundary::Comma => sync_comma(p),
        Boundary::InterpEnd => skip_interp_end(p),
    }
}

/// The statement-level resync: to the `;` at top level (balanced
/// `{..}`/`(..)`/`[..]` skipped wholesale — an inner `;` never stops).
fn sync_stmt(p: &mut Parser) -> bool {
    loop {
        match p.tok() {
            Tok::Eof => return false,
            Tok::Semi => {
                p.bump();
                return true;
            }
            Tok::LParen | Tok::LBracket | Tok::LBrace => p.skim_delimited(),
            Tok::RParen | Tok::RBracket | Tok::RBrace => return false,
            _ => {
                p.bump();
            }
        }
    }
}

/// The item-level resync: stops BEFORE the next declaration head the
/// one table recognizes, consumes a top-level `;` or one balanced
/// `{..}` group, and skips balanced `(..)`/`[..]`/`{..}` wholesale so
/// no inner `;` ever splits a body. A bare contextual word that is not
/// a head never stops it.
fn sync_item(p: &mut Parser) -> bool {
    loop {
        if p.at_eof() {
            return false;
        }
        if at_item_boundary(p) {
            return false;
        }
        match p.tok() {
            Tok::Semi => {
                p.bump();
                return true;
            }
            Tok::LBrace => {
                p.skim_delimited();
                return true;
            }
            Tok::LParen | Tok::LBracket => p.skim_delimited(),
            Tok::RParen | Tok::RBracket | Tok::RBrace => return false,
            _ => {
                p.bump();
            }
        }
    }
}

/// A comma/field boundary: top-level `,` or `;` consumed, top-level
/// `)`/`}`/`]` left for the enclosing list. Angle brackets are balanced
/// so a generic type's inner comma never splits a parameter/field.
fn sync_comma(p: &mut Parser) -> bool {
    let mut angle = 0i32;
    loop {
        match p.tok() {
            Tok::Eof => return false,
            Tok::LParen | Tok::LBracket | Tok::LBrace => p.skim_delimited(),
            Tok::RParen | Tok::RBracket | Tok::RBrace => return false,
            Tok::Semi if angle <= 0 => {
                p.bump();
                return true;
            }
            Tok::Comma if angle <= 0 => {
                p.bump();
                return true;
            }
            Tok::Lt => {
                angle += 1;
                p.bump();
            }
            Tok::Shl => {
                angle += 2;
                p.bump();
            }
            Tok::Gt => {
                angle = (angle - 1).max(0);
                p.bump();
            }
            Tok::Shr => {
                angle = (angle - 2).max(0);
                p.bump();
            }
            _ => {
                p.bump();
            }
        }
    }
}

/// Skip to and consume one balanced delimiter group whose opener is
/// `opener`; `stop_semi` also consumes a top-level `;` when the group
/// never arrives (a bodiless signature). Enclosing closers stay.
fn skip_to_group(p: &mut Parser, opener: Tok, stop_semi: bool) -> bool {
    loop {
        if p.at_eof() {
            return false;
        }
        if *p.tok() == opener {
            p.skim_delimited();
            return true;
        }
        match p.tok() {
            Tok::Semi if stop_semi => {
                p.bump();
                return true;
            }
            Tok::RParen | Tok::RBracket | Tok::RBrace => return false,
            Tok::LParen | Tok::LBracket | Tok::LBrace => p.skim_delimited(),
            _ => {
                p.bump();
            }
        }
    }
}

fn skip_interp_end(p: &mut Parser) -> bool {
    loop {
        match p.tok() {
            Tok::Eof => return false,
            Tok::RBrace => {
                p.bump();
                return true;
            }
            Tok::LParen | Tok::LBracket | Tok::LBrace => p.skim_delimited(),
            _ => {
                p.bump();
            }
        }
    }
}

/// Consume a balanced `{..}` body starting at its opening `{` — the
/// shared helper for host-body/interface-default/intrinsic-body
/// refusals. The cursor must sit on the `{`; it lands after its `}`.
pub(crate) fn swallow_body(p: &mut Parser) {
    if matches!(p.tok(), Tok::LBrace) {
        p.skim_delimited();
    }
}

// ---- module (declarations only) ----

pub(crate) struct ModuleFrame {
    items: Vec<ItemRef>,
    /// the current item's entry transaction (pos/diag watermark/opener)
    pub(crate) entry: FrameEntry,
}

impl ModuleFrame {
    pub(crate) fn new(pre_items: Vec<ItemRef>) -> Self {
        ModuleFrame {
            items: pre_items,
            entry: FrameEntry {
                pos: 0,
                diag_len: 0,
                opener: Span::new(0, 0),
            },
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        if p.at_eof() {
            let m = crate::ModuleNode {
                span: Span::new(0, p.span().hi),
                items: std::mem::take(&mut self.items),
            }
            .alloc_plain(&mut p.ast);
            return Step::Pop(Done::Root(m));
        }
        self.entry = FrameEntry::capture(p);
        match classify_item(p) {
            Some(fr) => Step::Push(fr),
            None => self.recover(p),
        }
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match d {
            Done::Item(i) => self.items.push(i),
            Done::Fenced(f) => {
                let _ = f.consumed_boundary;
                self.items.push(ItemRef::Error(f.error));
            }
            Done::Failed => return self.recover(p),
            _ => unreachable!("module frame receives items"),
        }
        self.step(p)
    }

    /// The item-level FENCE: one driver recovery transaction. A silent
    /// failure (the frame emitted no diagnostic) gets the one generic
    /// `expected a declaration` row; a specific row suppresses it.
    fn recover(&mut self, p: &mut Parser) -> Step {
        if p.diags.len() == self.entry.diag_len {
            let sp = if p.at_eof() {
                self.entry.opener
            } else {
                p.span()
            };
            p.err(sp, "expected a declaration");
        }
        let offender = if p.at_eof() {
            self.entry.opener
        } else {
            p.span()
        };
        Step::Recover(RecoverReq {
            kind: FenceKind::Item,
            region_lo: self.entry.opener.lo,
            offender,
            boundary: Boundary::NextBoundary,
        })
    }
}

// ---- export ----

/// `export` at a module-item head: the keyword records its modifier
/// (`export` / `export(pkg)`) and hands the chain to the item it
/// marks — or to the re-export edge (`export { .. } from "…"`,
/// `export * as x from "…"`).
pub(crate) struct ExportFrame {
    lo: u32,
}

impl ExportFrame {
    pub(crate) fn new() -> Self {
        ExportFrame { lo: 0 }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        let lo = p.span().lo;
        self.lo = lo;
        p.bump(); // export
        let vis = export_scope(p);
        // the modifier's span covers the whole spelling (the `(..)`
        // scope included) — recorded here and handed to the item frame
        // (the item nodes store their modifiers; no flag fields)
        let mods = vec![ModifierNode {
            span: Span::new(lo, p.prev_end.max(lo)),
            kind: ModKind::Export(vis),
        }];
        match classify_export(p, mods) {
            Some(fr) => Step::Push(fr),
            None => self.recover(p),
        }
    }

    fn recover(&mut self, p: &mut Parser) -> Step {
        Step::Recover(RecoverReq {
            kind: FenceKind::Item,
            region_lo: self.lo,
            offender: p.span(),
            boundary: Boundary::NextBoundary,
        })
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match d {
            Done::Item(i) => Step::Pop(Done::Item(i)),
            Done::Fenced(f) => Step::Pop(Done::Item(ItemRef::Error(f.error))),
            Done::Failed => Step::Recover(RecoverReq {
                kind: FenceKind::Item,
                region_lo: self.lo,
                offender: p.span(),
                boundary: Boundary::NextBoundary,
            }),
            _ => Step::Pop(Done::Failed),
        }
    }
}

/// The optional scope after `export`: nothing = crosses packages,
/// `(pkg)` = package-wide. (P4: any other scope word is refused —
/// `export(super)` does not exist.)
pub(crate) fn export_scope(p: &mut Parser) -> Vis {
    if p.eat_punct(Tok::LParen) {
        if !p.at_kw("pkg") {
            p.err_here("expected `pkg` in export(..)");
            p.bump();
            p.expect(Tok::RParen);
            return Vis::Self_;
        }
        p.bump();
        p.expect(Tok::RParen);
        Vis::Pkg
    } else {
        Vis::Pub
    }
}

/// The optional scope after `public` (the member dial): nothing =
/// crosses with the type, `(pkg)` = package-wide. (P4: `super` is no
/// scope word — there are no ancestors.)
pub(crate) fn public_scope(p: &mut Parser) -> Vis {
    if p.eat_punct(Tok::LParen) {
        if !p.at_kw("pkg") {
            p.err_here("expected `pkg` in public(..)");
            p.bump();
            p.expect(Tok::RParen);
            return Vis::Self_;
        }
        p.bump();
        p.expect(Tok::RParen);
        Vis::Pkg
    } else {
        Vis::Pub
    }
}
