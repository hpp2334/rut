//! The struct/interface/intrinsic-struct body frame — members are
//! SLOTS (fields first, then methods in a struct), each member's
//! spelled modifiers scanned by the one shared scan.

use super::expr::{ExprFrame, ExprMode};
use super::method::MethodFrame;
use super::type_::TypeFrame;
use super::{Boundary, Depth, Done, FenceKind, Frame, FrameEntry, Inbox, RecoverReq, Step};
use crate::lexer::span::Span;
use crate::lexer::token::Tok;
use crate::parser::{with_doc, Name, Parser, UNCLOSED_BRACE_MSG};
use crate::{DocData, FieldDeclNode, FieldRef, ItemRef, MethodRef, ModKind, ModifierNode, TyRef};

// ---- struct/interface bodies ----

pub(crate) enum BodyMode {
    /// struct body: fields first, then methods
    Struct,
    /// `intrinsic struct` body: no fields, bodiless methods only
    IntrinsicStruct,
    /// interface body: bodiless method signatures
    Interface,
}

pub(crate) struct TypeBodyFrame {
    mode: BodyMode,
    fields: Vec<FieldRef>,
    methods: Vec<MethodRef>,
    /// fields come first — a field after a method diagnoses
    seen_method: bool,
    stage: TbStage,
    /// the member under construction
    f_lo: Span,
    /// the member's spelled modifiers, in source order
    f_mods: Vec<ModifierNode>,
    /// the field's name — `None` until the field arm reads it
    f_name: Option<Name>,
    f_ty: Option<TyRef>,
    /// the current member's entry transaction
    pub(crate) entry: FrameEntry,
    /// the body's left boundary — the `{` (hi recorded at the pop);
    /// the frame's own boundary bookkeeping, braces byte-exact
    body_lo: u32,
    /// the resume slot (the resume-slot law) — written only by `deliver`
    inbox: Inbox,
}

#[derive(Clone, Copy)]
enum TbStage {
    Open,
    Members,
    FieldTy,
    FieldInit,
    Method,
    FieldRecover,
    MethodRecover,
    FieldTail,
}

impl TypeBodyFrame {
    pub(crate) fn new(mode: BodyMode) -> Self {
        TypeBodyFrame {
            mode,
            fields: Vec::new(),
            methods: Vec::new(),
            seen_method: false,
            stage: TbStage::Open,
            f_lo: Span::new(0, 0),
            f_mods: Vec::new(),
            f_name: None,
            f_ty: None,
            entry: FrameEntry {
                diag_len: 0,
                opener: Span::new(0, 0),
            },
            body_lo: 0,
            inbox: Inbox::EMPTY,
        }
    }

    fn mode_noun(&self) -> &'static str {
        match self.mode {
            BodyMode::Interface => "interfaces declare method signatures",
            BodyMode::IntrinsicStruct => "intrinsic structs declare bodiless methods",
            BodyMode::Struct => "type bodies declare fields and methods",
        }
    }

    /// The driver's one write into this frame (`Frame::deliver`).
    pub(super) fn deliver(&mut self, d: Done) {
        self.inbox.deliver(d)
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        match self.inbox.take() {
            None => {
                let brace = p.expect(Tok::LBrace);
                if brace.is_none() {
                    return Step::Pop(Done::Failed);
                }
                // the body's left boundary — lo at the `{` (the guard above
                // bailed when it never landed)
                self.body_lo = brace.expect("the `{` was checked above").lo;
                self.stage = TbStage::Members;
                self.members_top(p)
            }
            Some(d) => {
                let d = match d {
                    Done::Fenced(f) => p.item_fenced(f),
                    other => other,
                };
                match d {
                    Done::Item(ItemRef::Error(h), _) => {
                        // THE FENCE BOUND: the field/method list behind an Error
                        // slot drops the fence in hand once the budget overflowed
                        match self.stage {
                            TbStage::FieldRecover | TbStage::FieldTail => {
                                if matches!(self.stage, TbStage::FieldRecover) {
                                    let last_is_error =
                                        matches!(self.fields.last(), Some(FieldRef::Error(_)));
                                    if !p.fence_dropped(last_is_error) {
                                        self.fields.push(FieldRef::Error(h));
                                    }
                                }
                            }
                            TbStage::Method | TbStage::MethodRecover => {
                                let last_is_error =
                                    matches!(self.methods.last(), Some(MethodRef::Error(_)));
                                if !p.fence_dropped(last_is_error) {
                                    self.methods.push(MethodRef::Error(h));
                                }
                            }
                            _ => {
                                let last_is_error =
                                    matches!(self.fields.last(), Some(FieldRef::Error(_)));
                                if !p.fence_dropped(last_is_error) {
                                    self.fields.push(FieldRef::Error(h));
                                }
                            }
                        }
                        self.stage = TbStage::Members;
                        self.members_top(p)
                    }
                    Done::Method(m, _) => {
                        self.methods.push(m);
                        self.stage = TbStage::Members;
                        self.members_top(p)
                    }
                    Done::Ty(t, _) => {
                        debug_assert!(matches!(self.stage, TbStage::FieldTy));
                        self.f_ty = Some(t);
                        if p.eat_punct(Tok::Eq) {
                            self.stage = TbStage::FieldInit;
                            Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::Full)))
                        } else {
                            self.field_done(p, None)
                        }
                    }
                    Done::Expr(e, _) => {
                        debug_assert!(matches!(self.stage, TbStage::FieldInit));
                        self.field_done(p, Some(e))
                    }
                    Done::Failed => match self.stage {
                        // the ladder's member tier: a failed method/field-type
                        // fences IN its list; the body survives
                        TbStage::Method => {
                            self.recover(p, TbStage::MethodRecover, Boundary::BalancedBrace)
                        }
                        TbStage::FieldTy => self.recover(p, TbStage::FieldRecover, Boundary::Comma),
                        // a failed field initializer bails the whole body
                        TbStage::FieldInit => Step::Pop(Done::Failed),
                        _ => unreachable!(),
                    },
                    _ => unreachable!("type body receives methods, types, or expressions"),
                }
            }
        }
    }

    fn recover(&mut self, p: &mut Parser, stage: TbStage, boundary: Boundary) -> Step {
        self.stage = stage;
        Step::Recover(RecoverReq {
            kind: FenceKind::Item,
            region_lo: self.entry.opener.lo,
            offender: p.span(),
            boundary,
        })
    }

    fn members_top(&mut self, p: &mut Parser) -> Step {
        let closed = p.eat_punct(Tok::RBrace);
        if closed || p.at_eof() {
            if !closed {
                p.err(
                    Span::new(self.body_lo, self.body_lo + 1),
                    UNCLOSED_BRACE_MSG,
                );
            }
            let fields = std::mem::take(&mut self.fields);
            let methods = std::mem::take(&mut self.methods);
            // hi at the `}` — braces included, byte-exact
            let body = p.span_from(self.body_lo);
            // the `}` closed the body; EOF did not
            return Step::Pop(Done::Body(fields, methods, body, closed, Depth::ZERO));
        }
        self.entry = FrameEntry::capture(p);
        match self.mode {
            BodyMode::IntrinsicStruct => {
                let lo = p.span();
                let mods = p.scan_struct_member_mods();
                if p.at_kw("function") {
                    if mods.iter().any(|m| matches!(m.kind, ModKind::Static)) {
                        p.err(
                                lo,
                                "there is no `static function` — a method without `self` IS a struct method",
                            );
                    }
                    if mods.iter().any(|m| matches!(m.kind, ModKind::Const)) {
                        p.err(
                            lo,
                            "there is no `const function` — const rides fields, not methods",
                        );
                    }
                    self.seen_method = true;
                    self.stage = TbStage::Method;
                    return Step::Push(Frame::Method(MethodFrame::intrinsic(mods, lo.lo)));
                }
                // no fields: the layout belongs to the engine. The
                // refused member is a hole in the field list.
                p.err(
                    lo,
                    "an intrinsic struct's layout is the engine's — declare no fields",
                );
                self.recover(p, TbStage::FieldRecover, Boundary::Comma)
            }
            BodyMode::Struct => {
                let lo = p.span();
                let mods = p.scan_struct_member_mods();
                if p.at_kw("function") {
                    if mods.iter().any(|m| matches!(m.kind, ModKind::Static)) {
                        p.err(
                                lo,
                                "there is no `static function` — a method without `self` IS a struct method",
                            );
                    }
                    if mods.iter().any(|m| matches!(m.kind, ModKind::Const)) {
                        p.err(
                            lo,
                            "there is no `const function` — const rides fields, not methods",
                        );
                    }
                    self.seen_method = true;
                    self.stage = TbStage::Method;
                    return Step::Push(Frame::Method(MethodFrame::new(mods, lo.lo, true, true)));
                }
                if mods.iter().any(|m| matches!(m.kind, ModKind::Async)) {
                    p.err(lo, "unexpected `async` — a type body field cannot be async");
                }
                if self.seen_method {
                    p.err(
                        lo,
                        "fields come first — a type body declares its fields before its methods",
                    );
                }
                // the top-level law at member position: an import
                // CLAUSE is refused once and fenced in the field
                // list (the keywords are reserved — a field can
                // never be named `import`/`export`)
                if p.at_kw("import") || p.at_kw("export") {
                    let head = if p.at_kw("import") {
                        "import"
                    } else {
                        "export"
                    };
                    p.refuse_scope_head(head);
                    return self.recover(p, TbStage::FieldRecover, Boundary::Semicolon);
                }
                if matches!(p.tok(), Tok::Ident) {
                    let Some(name) = p.expect_ident("a field name") else {
                        return self.recover(p, TbStage::FieldRecover, Boundary::Comma);
                    };
                    if p.expect(Tok::Colon).is_none() {
                        return self.recover(p, TbStage::FieldRecover, Boundary::Comma);
                    }
                    self.stage = TbStage::FieldTy;
                    self.f_lo = lo;
                    self.f_mods = mods;
                    self.f_name = Some(name);
                    Step::Push(Frame::Type(TypeFrame::new(p)))
                } else {
                    p.err_with(p.span(), |p| {
                        format!("expected a field, found {}", p.describe_here())
                    });
                    self.recover(p, TbStage::FieldRecover, Boundary::Comma)
                }
            }
            BodyMode::Interface => {
                let lo = p.span();
                let mods = p.scan_interface_member_mods(lo);
                if p.at_kw("function") {
                    self.stage = TbStage::Method;
                    return Step::Push(Frame::Method(MethodFrame::interface(mods, lo.lo)));
                }
                if mods.iter().any(|m| matches!(m.kind, ModKind::Async)) {
                    p.err_with(p.span(), |p| {
                        format!(
                            "expected `function` after `async`, found {}",
                            p.describe_here()
                        )
                    });
                } else {
                    let what = self.mode_noun();
                    p.err_with(p.span(), |p| {
                        format!("{what} — expected `function`, found {}", p.describe_here())
                    });
                }
                self.recover(p, TbStage::MethodRecover, Boundary::Semicolon)
            }
        }
    }

    fn field_done(&mut self, p: &mut Parser, init: Option<crate::ExprRef>) -> Step {
        let node = with_doc!(
            p,
            FieldDeclNode {
                span: p.span_from(self.f_lo.lo),
                modifiers: std::mem::take(&mut self.f_mods),
                name: self
                    .f_name
                    .expect("the step read the name before the node allocates"),
                ty: self.f_ty.take().expect("field without a type"),
                init,
                doc: DocData::default(),
            }
        );
        self.fields.push(p.alloc(node));
        if !(p.eat_punct(Tok::Semi) || p.eat_punct(Tok::Comma)) {
            // last field before `}` — allowed; otherwise complain
            if !matches!(p.tok(), Tok::RBrace) {
                p.err_here("expected `;` or `,` after a field");
                return self.recover(p, TbStage::FieldTail, Boundary::Comma);
            }
        }
        self.stage = TbStage::Members;
        self.members_top(p)
    }
}

impl Parser<'_> {
    /// The struct member's spelled modifiers — the one scan both type
    /// bodies share (`public`/`static`/`const`/`async`, in source
    /// order). The cursor sits at the member's first token; it lands at
    /// `function` or the member itself.
    pub(crate) fn scan_struct_member_mods(&mut self) -> Vec<ModifierNode> {
        let mut mods: Vec<ModifierNode> = Vec::new();
        loop {
            if self.at_kw("public") {
                let m_lo = self.span().lo;
                self.bump();
                let v = self.scope_after_head("public");
                mods.push(ModifierNode {
                    span: self.span_from(m_lo),
                    kind: ModKind::Public(v),
                });
            } else if self.at_kw("static") {
                let sp = self.span();
                self.bump();
                mods.push(ModifierNode {
                    span: sp,
                    kind: ModKind::Static,
                });
            } else if self.at_kw("const") {
                let sp = self.span();
                self.bump();
                mods.push(ModifierNode {
                    span: sp,
                    kind: ModKind::Const,
                });
            } else if self.at_kw("async") {
                mods.push(self.take_async_modifier());
            } else {
                break;
            }
        }
        mods
    }

    /// The interface member's spelled modifiers: `async` only. A
    /// `public`/`export` keyword is refused ONCE at the member's first
    /// token `lo` (the interface's visibility rules) and the scan
    /// continues; the cursor lands at `function` or the refusal.
    pub(crate) fn scan_interface_member_mods(&mut self, lo: Span) -> Vec<ModifierNode> {
        let mut mods: Vec<ModifierNode> = Vec::new();
        loop {
            if self.at_kw("public") || self.at_kw("export") {
                self.bump();
                let _ = self.scope_after_head("public");
                self.err(
                    lo,
                    "interface members carry no `public` or `export` — the interface's visibility rules",
                );
            } else if self.at_kw("async") {
                mods.push(self.take_async_modifier());
            } else {
                break;
            }
        }
        mods
    }

    /// The `async` arm the member scans share: consume the keyword and
    /// answer its modifier node (the span is the keyword's own).
    pub(crate) fn take_async_modifier(&mut self) -> ModifierNode {
        debug_assert!(self.at_kw("async"), "the async arm runs only at `async`");
        let sp = self.span();
        self.bump();
        ModifierNode {
            span: sp,
            kind: ModKind::Async,
        }
    }
}
