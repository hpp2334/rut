//! Declarations: items, pub visibility, use statements, type
//! bodies, fn/method signatures, surface stubs — as frames. The
//! grammar logic is the frame machine's own; construction is
//! ALLOCATE-COMPLETE over the capsule store (every node whole, docs
//! grafted at allocation, exact spans), and every member list fences
//! its broken regions as ErrorNodes beside the survivors.

use crate::lexer::span::Span;
use crate::lexer::token::Tok;
use crate::{
    AliasNode, BlockNode, DocData, EnumNode, FieldDeclNode, FieldRef, FnNode, Handle, IdentId,
    ImportClause, ImportName, ImportNode, InterfaceNode, Linkage, MemberRef, MethodDeclNode,
    MethodRef, ModKind, ModifierNode, ModuleConstNode, ParamNode, ParamRef, PrimitiveNode,
    SelfParamNode, Specifier, StructNode, TyRef,
};

use crate::parser::expr::{ExprFrame, ExprMode};
use crate::parser::frame::{public_scope, Done, ExportFrame, Frame, Step};
use crate::parser::stmt::BlockFrame;
use crate::parser::ty::TypeFrame;
use crate::parser::{spec_kind, with_doc, Name, Parser};

// ---- item dispatch ----

/// the item-span law's lo: the first modifier's own lo when one is
/// spelled, the keyword's otherwise (v3.1: an item's span starts at
/// its FIRST source token)
pub(crate) fn item_lo(mods: &[ModifierNode], kw_lo: u32) -> u32 {
    mods.first().map(|m| m.span.lo).unwrap_or(kw_lo)
}

/// append one modifier node — the span covers exactly the modifier's
/// spelled tokens
fn with_mod(mut mods: Vec<ModifierNode>, span: Span, kind: ModKind) -> Vec<ModifierNode> {
    mods.push(ModifierNode { span, kind });
    mods
}

/// The opener-owns-closer law's row: a consumed `{` whose body hit EOF or
/// a module-item head before its own `}`.
pub(crate) const UNCLOSED_BRACE_MSG: &str = "unclosed `{` — expected `}` before end of file";

/// A module-item head that cannot begin a statement — the block frame's
/// recovery boundary while a body is open. `let`/`const`/`if`/`while`/
/// `for`/`return`/`when`/`break`/`continue` are statements, never heads
/// here. A bare `primitive` is no item (only `intrinsic primitive` is).
pub(crate) fn starts_module_item(p: &Parser) -> bool {
    let Tok::Ident(w) = p.tok() else {
        return false;
    };
    let ident_at = |n: usize| matches!(&p.peek(n).tok, Tok::Ident(_));
    match w.as_str() {
        "import" | "export" => true,
        "function" | "struct" | "interface" | "enum" | "type" => ident_at(1),
        "async" | "offer" => {
            matches!(&p.peek(1).tok, Tok::Ident(s) if s == "function") && ident_at(2)
        }
        "host" => match &p.peek(1).tok {
            Tok::Ident(s) if s == "function" => ident_at(2),
            Tok::Ident(s) if s == "async" => {
                matches!(&p.peek(2).tok, Tok::Ident(f) if f == "function") && ident_at(3)
            }
            _ => false,
        },
        "intrinsic" => matches!(
            &p.peek(1).tok,
            Tok::Ident(s) if matches!(s.as_str(), "function" | "struct" | "primitive")
        ),
        _ => false,
    }
}

pub(crate) fn classify_item(p: &mut Parser) -> Option<Frame> {
    let sp = p.span();
    match p.tok().clone() {
        Tok::Ident(kw) => match kw.as_str() {
            // the import edge — a private import (the re-export spells
            // `export … from`); the keyword rides as the item's head
            "import" => Some(Frame::Import(ImportFrame::new(Vec::new(), true))),
            // `export` — the visibility spelling: the frame records the
            // modifier and dispatches the declaration (or the re-export
            // edge) it marks
            "export" => Some(Frame::Export(ExportFrame::new())),
            // a SCOPED `public(..)` at an item head is the repealed
            // spelling's ordinary scope error (P4: the scope word's
            // one value is `pkg`) — one diag, and the declaration
            // itself still parses at the default
            "public" if matches!(p.peek(1).tok, Tok::LParen) => {
                p.bump(); // public
                let _vis = public_scope(p);
                classify_item(p)
            }
            // `public` is a MEMBER modifier — at an item head it is
            // refused once, naming `export` (P3)
            "public" => {
                p.err(
                    sp,
                    "`public` marks a struct member — a top-level declaration is exported with `export`",
                );
                p.bump();
                None
            }
            "type" => Some(Frame::Alias(TypeAliasFrame::new(Vec::new()))),
            // the module-constant head: `const` declares, `let` binds
            // locally (the rejected head is CONSUMED so the module
            // frame's recovery sees progress and emits no generic row)
            "const" => Some(Frame::ModuleConst(ModuleConstFrame::new(Vec::new()))),
            "let" => {
                p.err(
                    sp,
                    "`let` is a function-local binding — a module constant is \
                     declared with `const` (`const NAME: T = value;`)",
                );
                p.bump();
                None
            }
            "enum" => Some(Frame::Enum(EnumFrame::new(Vec::new()))),
            "struct" => Some(Frame::Struct(TyDeclFrame::new(Vec::new()))),
            "interface" => Some(Frame::Interface(InterfaceFrame::new(Vec::new()))),
            // `intrinsic` — the engine linkage: the engine package's
            // own `function`/`struct`/`primitive` rows. The keyword is
            // still ahead — the frame records it as the item's own
            // leading modifier. A bare `primitive` is no spelling (the
            // miss below names the one form).
            "intrinsic" => Some(Frame::Surface(SurfaceFrame::new(
                Linkage::Intrinsic,
                Vec::new(),
            ))),
            // `async function` — the async declaration; the keyword
            // rides as the item's first modifier
            "async" if p.at_kw2("function") => {
                p.bump();
                Some(Frame::Fn(FnFrame::new(with_mod(
                    Vec::new(),
                    sp,
                    ModKind::Async,
                ))))
            }
            "function" => Some(Frame::Fn(FnFrame::new(Vec::new()))),
            // `offer function` — the host-callable surface:
            // contextual; only special directly before `function`
            "offer" if p.at_kw2("function") => {
                p.bump();
                Some(Frame::Fn(FnFrame::new(with_mod(
                    Vec::new(),
                    sp,
                    ModKind::Offer,
                ))))
            }
            // `host` — the one native linkage left: the embedding host
            // package. `extern` is removed — the loader + `offer
            // function` cover it. The keyword is still ahead — the
            // frame records it as the item's own leading modifier
            "host" => Some(Frame::Surface(SurfaceFrame::new(Linkage::Host, Vec::new()))),
            // statement keywords at module scope
            "if" | "while" | "for" | "return" | "when" | "break" | "continue" | "await" => {
                p.err(
                    sp,
                    "statements are not allowed at module scope — modules contain declarations only",
                );
                None
            }
            _ => {
                if kw == "primitive" {
                    p.err(
                        sp,
                        "a boot primitive is engine-linked — spell `intrinsic primitive <name> { .. }`",
                    );
                    p.bump();
                    return None;
                }
                p.err(sp, format!("expected a declaration, found `{kw}`"));
                None
            }
        },
        _ => {
            let found = p.peek(0).describe();
            p.err(sp, format!("expected a declaration, found {found}"));
            None
        }
    }
}

/// v1's parse_export_item inner dispatch — the `export` frame records
/// its modifier (span covering the `(..)` scope) and hands the chain
/// down; every arm moves it into its item frame. `{` and `*` are the
/// re-export edge's clause heads — the same `ImportFrame` a bare
/// `import` rides (the keyword is the visibility).
pub(crate) fn classify_export(p: &mut Parser, mods: Vec<ModifierNode>) -> Option<Frame> {
    match p.tok().clone() {
        Tok::Ident(kw) => match kw.as_str() {
            "const" => Some(Frame::ModuleConst(ModuleConstFrame::new(mods))),
            // `export let` is no declaration (P7)
            "let" => {
                p.err_here(
                    "`export let` is no declaration — a package constant is declared \
                     with `export const NAME: T = value;`",
                );
                p.bump();
                None
            }
            "type" => Some(Frame::Alias(TypeAliasFrame::new(mods))),
            "enum" => Some(Frame::Enum(EnumFrame::new(mods))),
            "struct" => Some(Frame::Struct(TyDeclFrame::new(mods))),
            "interface" => Some(Frame::Interface(InterfaceFrame::new(mods))),
            // `export async function` — the async keyword rides as the
            // chain's second modifier (`offer` does not combine with
            // `export` — the documented law; classify_item owns the
            // bare forms)
            "async" if p.at_kw2("function") => {
                let sp = p.span();
                p.bump();
                Some(Frame::Fn(FnFrame::new(with_mod(mods, sp, ModKind::Async))))
            }
            "function" => Some(Frame::Fn(FnFrame::new(mods))),
            "host" => Some(Frame::Surface(SurfaceFrame::new(Linkage::Host, mods))),
            // `export intrinsic` — the engine linkage keeps the
            // spelled `export` dial
            "intrinsic" => Some(Frame::Surface(SurfaceFrame::new(Linkage::Intrinsic, mods))),
            _ => {
                p.err_here(format!("`export` must precede a declaration, found `{kw}`"));
                None
            }
        },
        // the re-export edge: `export { A } from "x"` /
        // `export * as x from "x"` — the keyword is consumed, the
        // clause is ahead
        Tok::LBrace | Tok::Star => Some(Frame::Import(ImportFrame::new(mods, false))),
        _ => {
            let found = p.peek(0).describe();
            p.err_here(format!(
                "`export` must precede a declaration, found {found}"
            ));
            None
        }
    }
}

// ---- the import edge ----

/// The refusal of a `*` on an edge — a `*` names a namespace (`* as
/// x`); bare, or inside a named list, it is refused (P5).
const STAR_MSG: &str = "a `*` names a namespace — `import * as name from \"…\"`";

/// The top-level law's three sentences. `import` (and its `export …
/// from` re-export) declares at module scope: the statement grammar
/// refuses the head inside any body (stmt.rs), and a struct body
/// refuses the clause at member position (`TypeBodyFrame`). One voice
/// per head, wherever a non-module list would otherwise misread it —
/// a body reads a path, a struct body a field.
pub(crate) const IMPORT_SCOPE_MSG: &str =
    "`import` is a top-level declaration — imports and re-exports live at the top of a file, not inside a body";
pub(crate) const EXPORT_SCOPE_MSG: &str =
    "`export` marks a top-level declaration — exports and re-exports live at the top of a file, not inside a body";
pub(crate) const PUBLIC_STMT_MSG: &str = "`public` marks a struct member — not a statement";

/// the law's voice — ONE diag at the head keyword's own span
pub(crate) fn refuse_scope_head(p: &mut Parser, head: &str) {
    let msg = match head {
        "import" => IMPORT_SCOPE_MSG,
        "export" => EXPORT_SCOPE_MSG,
        _ => PUBLIC_STMT_MSG,
    };
    p.err(p.span(), msg);
}

/// `import { A, b as c } from "x";` / `import * as x from "x";` — and
/// the same shapes behind `export`/`export(pkg)`, the re-export (the
/// keyword is the visibility; `classify_export` hands the edge here
/// with its modifier already recorded). The specifier is a string
/// literal validated once by `spec_kind` (P8); the named clause binds
/// its LOCAL names (each alias, else each name) under the one-name
/// law. The span starts at the item's FIRST token (`export(pkg)` when
/// spelled, `import` otherwise).
pub(crate) struct ImportFrame {
    modifiers: Vec<ModifierNode>,
    /// the `import` keyword is still ahead (`false` behind
    /// `export`/`export(pkg)`, which the export frame consumed)
    kw_ahead: bool,
    lo: u32,
    names: Vec<ImportName>,
    namespace: Option<Name>,
    /// the specifier, once its string literal landed
    spec: Option<Specifier>,
    /// a brace was opened and its `}` never landed — the edge is
    /// still open at EOF (the edit lane's survivor rule asks this)
    brace_open: bool,
}

impl ImportFrame {
    pub(crate) fn new(modifiers: Vec<ModifierNode>, kw_ahead: bool) -> Self {
        ImportFrame {
            modifiers,
            kw_ahead,
            lo: 0,
            names: Vec::new(),
            namespace: None,
            spec: None,
            brace_open: false,
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        self.lo = item_lo(&self.modifiers, p.span().lo);
        if self.kw_ahead {
            p.bump(); // import — the lo already covers a leading modifier
        }
        if matches!(p.tok(), Tok::Star) {
            // the namespace clause: `* as name`
            let star_span = p.span();
            p.bump();
            if !p.at_kw("as") {
                // the clause never completed — the edge stays open at
                // the star (the partial rung's real node, incomplete)
                p.err(star_span, STAR_MSG);
                self.brace_open = true;
                p.sync_stmt();
                p.eat_punct(Tok::Semi);
                return self.partial(p);
            }
            p.bump(); // as
                      // `from` after `as` is the edge's own keyword — the name
                      // is missing, not spelled (`as`/`from` stay contextual)
            if p.at_kw("from") {
                p.err(
                    p.span(),
                    "expected a namespace name after `as`, found `from`",
                );
                self.brace_open = true;
                p.sync_stmt();
                p.eat_punct(Tok::Semi);
                return self.partial(p);
            }
            let Some(n) = p.expect_ident("a namespace name after `as`") else {
                p.sync_stmt();
                p.eat_punct(Tok::Semi);
                return self.partial(p);
            };
            self.namespace = Some(n);
        } else if matches!(p.tok(), Tok::LBrace) {
            // the named clause: `{}`, `{ A }`, `{ a as b, C, }`
            if !self.named_list(p) {
                p.sync_stmt();
                p.eat_punct(Tok::Semi);
                return self.partial(p);
            }
        } else {
            // no default import: the clause is the edge's first piece
            let found = p.peek(0).describe();
            p.err_here(format!("expected an imported name, found {found}"));
            p.sync_stmt();
            p.eat_punct(Tok::Semi);
            return self.partial(p);
        }
        if !p.at_kw("from") {
            p.err_here("expected `from` before the specifier");
            p.sync_stmt();
            p.eat_punct(Tok::Semi);
            return self.partial(p);
        }
        p.bump(); // from
        let spec_span = p.span();
        let Tok::Str(text) = p.tok().clone() else {
            let found = p.peek(0).describe();
            p.err_here(format!(
                "expected an import specifier (a string literal), found {found}"
            ));
            p.sync_stmt();
            p.eat_punct(Tok::Semi);
            return self.partial(p);
        };
        p.bump();
        // the one spelling check (P8) — the edge still forms; the diag
        // rides the panel and the graph refuses the unresolved head
        if let Err(why) = spec_kind(&text) {
            p.err(spec_span, why);
        }
        p.expect(Tok::Semi);
        self.spec = Some(Specifier {
            span: spec_span,
            text,
        });
        self.pop(p)
    }

    /// the named clause — `{ A, b as c, }` — with the `*` refused
    /// inside (P5, skipped so the names around it survive). `false`
    /// when the list failed to parse (the caller resyncs). The frame's
    /// `brace_open` clears exactly when the list's own `}` lands.
    fn named_list(&mut self, p: &mut Parser) -> bool {
        p.bump(); // {
        self.brace_open = true;
        loop {
            if p.eat_punct(Tok::RBrace) {
                self.brace_open = false;
                return true;
            }
            if matches!(p.tok(), Tok::Star) {
                // a bare `*` is no list member: one diag at the star,
                // the star is skipped — the names around it survive
                p.err(p.span(), STAR_MSG);
                p.bump();
            } else {
                let Some(name) = p.expect_ident("an imported name") else {
                    return false;
                };
                // the optional alias — `as`/`from` stay contextual;
                // `as from` reads the edge's own keyword where the
                // alias belongs, the missing-alias refusal
                let alias = if p.at_kw("as") {
                    p.bump();
                    if p.at_kw("from") {
                        p.err(p.span(), "expected an alias after `as`, found `from`");
                        None
                    } else {
                        p.expect_ident("an alias after `as`")
                    }
                } else {
                    None
                };
                self.names.push(ImportName { name, alias });
            }
            if !p.eat_punct(Tok::Comma) {
                if p.expect(Tok::RBrace).is_some() {
                    self.brace_open = false;
                }
                return true;
            }
        }
    }

    /// the complete edge — the clause settled, the specifier in hand
    fn pop(&mut self, p: &mut Parser) -> Step {
        let clause = match self.namespace.take() {
            Some(n) => ImportClause::Namespace(n),
            None => ImportClause::Named(std::mem::take(&mut self.names)),
        };
        let node = with_doc!(
            p,
            ImportNode {
                span: p.span_from(self.lo),
                modifiers: std::mem::take(&mut self.modifiers),
                clause,
                spec: self.spec.take().expect("the specifier was parsed"),
                closed: !self.brace_open,
                doc: DocData::default(),
            }
        );
        Step::Pop(Done::Item(node.allocate(&mut p.ast)))
    }

    /// the incomplete rung: the edge is being typed (the clause, the
    /// `from`, or the specifier never materialized) — emit the partial
    /// edge instead of fencing; the span runs to the cursor's token
    /// (the sync point — the region the typing continues in) so the
    /// cursor's walk lands on a real node, and the diag rows stay
    fn partial(&mut self, p: &mut Parser) -> Step {
        let clause = match self.namespace.take() {
            Some(n) => ImportClause::Namespace(n),
            None => ImportClause::Named(std::mem::take(&mut self.names)),
        };
        let end = p.span().lo.max(self.lo);
        let node = with_doc!(
            p,
            ImportNode {
                span: Span::new(self.lo, end),
                modifiers: std::mem::take(&mut self.modifiers),
                clause,
                spec: Specifier {
                    span: Span::new(0, 0),
                    text: String::new(),
                },
                closed: !self.brace_open,
                doc: DocData::default(),
            }
        );
        Step::Pop(Done::Item(node.allocate(&mut p.ast)))
    }

    pub(crate) fn absorb(&mut self, _p: &mut Parser, _d: Done) -> Step {
        unreachable!("import frame pushes no children")
    }
}

// ---- type alias ----

/// `pub(..)? type Name = Target;`: a transparent alias, or a
/// `Target` spelled `A | B` for the bound-only union. Aliases are
/// NON-GENERIC — `type Name<K, ..>` is a parse error.
pub(crate) struct TypeAliasFrame {
    modifiers: Vec<ModifierNode>,
    lo: u32,
    name: Name,
}

impl TypeAliasFrame {
    pub(crate) fn new(modifiers: Vec<ModifierNode>) -> Self {
        TypeAliasFrame {
            modifiers,
            lo: 0,
            name: Name {
                ident: IdentId(0),
                span: Span::new(0, 0),
            },
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        self.lo = item_lo(&self.modifiers, p.span().lo);
        p.bump(); // type
        let Some(name) = p.expect_ident("a type alias name") else {
            return Step::Pop(Done::Failed);
        };
        self.name = name;
        p.expect(Tok::Eq);
        Step::Push(Frame::Type(TypeFrame::new_bound(p)))
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match d {
            Done::Ty(ty) => {
                p.expect(Tok::Semi);
                let node = with_doc!(
                    p,
                    AliasNode {
                        span: p.span_from(self.lo),
                        modifiers: std::mem::take(&mut self.modifiers),
                        name: crate::Name {
                            ident: self.name.ident,
                            span: self.name.span
                        },
                        target: ty,
                        doc: DocData::default(),
                    }
                );
                Step::Pop(Done::Item(node.allocate(&mut p.ast)))
            }
            Done::Failed => Step::Pop(Done::Failed),
            _ => unreachable!("type alias frame receives a type"),
        }
    }
}

// ---- module-level `const` ----

pub(crate) struct ModuleConstFrame {
    modifiers: Vec<ModifierNode>,
    lo: u32,
    stage: ConstStage,
    name: Name,
    ty: Option<TyRef>,
}

#[derive(Clone, Copy)]
enum ConstStage {
    Ty,
    Init,
}

impl ModuleConstFrame {
    pub(crate) fn new(modifiers: Vec<ModifierNode>) -> Self {
        ModuleConstFrame {
            modifiers,
            lo: 0,
            stage: ConstStage::Ty,
            name: Name {
                ident: IdentId(0),
                span: Span::new(0, 0),
            },
            ty: None,
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        self.lo = item_lo(&self.modifiers, p.span().lo);
        p.bump(); // const
        let Some(name) = p.expect_ident("a binding name") else {
            return Step::Pop(Done::Failed);
        };
        self.name = name;
        if p.eat_punct(Tok::Colon) {
            return Step::Push(Frame::Type(TypeFrame::new(p)));
        }
        self.eq(p)
    }

    fn eq(&mut self, p: &mut Parser) -> Step {
        p.expect(Tok::Eq);
        self.stage = ConstStage::Init;
        Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::Full)))
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match (self.stage, d) {
            (ConstStage::Ty, Done::Ty(t)) => {
                self.ty = Some(t);
                self.eq(p)
            }
            (ConstStage::Init, Done::Expr(init)) => {
                p.expect(Tok::Semi);
                let node = with_doc!(
                    p,
                    ModuleConstNode {
                        span: p.span_from(self.lo),
                        modifiers: std::mem::take(&mut self.modifiers),
                        name: crate::Name {
                            ident: self.name.ident,
                            span: self.name.span
                        },
                        ty: self.ty.take(),
                        init,
                        doc: DocData::default(),
                    }
                );
                Step::Pop(Done::Item(node.allocate(&mut p.ast)))
            }
            (_, Done::Failed) => Step::Pop(Done::Failed),
            _ => unreachable!("module const receives a type or an initializer"),
        }
    }
}

// ---- enum ----

pub(crate) struct EnumFrame {
    modifiers: Vec<ModifierNode>,
    lo: u32,
    name: Name,
    /// the body's left boundary — the `{` (hi recorded at the pop)
    body_lo: u32,
    members: Vec<MemberRef>,
    /// the member list's `}` landed — false when EOF closed the list
    /// (the enum is still open; the edit lane's survivor rule asks)
    closed: bool,
}

impl EnumFrame {
    pub(crate) fn new(modifiers: Vec<ModifierNode>) -> Self {
        EnumFrame {
            modifiers,
            lo: 0,
            name: Name {
                ident: IdentId(0),
                span: Span::new(0, 0),
            },
            body_lo: 0,
            members: Vec::new(),
            closed: false,
        }
    }

    /// resync inside a member list: to the `,`, the `}`, or EOF
    fn sync_member(p: &mut Parser) {
        while !matches!(p.tok(), Tok::Comma | Tok::RBrace | Tok::Eof) {
            p.bump();
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        self.lo = item_lo(&self.modifiers, p.span().lo);
        p.bump(); // enum
        let Some(name) = p.expect_ident("an enum name") else {
            return Step::Pop(Done::Failed);
        };
        self.name = name;
        // the body's left boundary — lo at the `{`, hi at the pop's `}`
        self.body_lo = p.expect(Tok::LBrace).map_or(p.prev_end, |s| s.lo);
        loop {
            if p.eat_punct(Tok::RBrace) {
                self.closed = true;
                break;
            }
            let (before, dmark) = (p.pos, p.mark());
            match p.expect_ident("an enum member") {
                Some(m) => {
                    let node = with_doc!(
                        p,
                        crate::EnumMemberNode {
                            span: m.span,
                            name: m,
                            doc: DocData::default(),
                        }
                    );
                    self.members.push(node.allocate(&mut p.ast));
                    if !p.eat_punct(Tok::Comma) {
                        if p.eat_punct(Tok::RBrace) {
                            self.closed = true;
                        } else {
                            let found = p.peek(0).describe();
                            p.err_here(format!("expected `,` or `}}`, found {found}"));
                            // skip the stray tokens so the member list's tail
                            // (`, B }`) still parses — one diag, full recovery
                            Self::sync_member(p);
                            if p.eat_punct(Tok::Comma) {
                                continue;
                            }
                            // the stray run may end at the enum's own `}` — take it
                            self.closed = p.eat_punct(Tok::RBrace);
                        }
                        break;
                    }
                }
                None => {
                    // the ladder's member tier: a broken member fences
                    // IN the list — the enum survives with its hole
                    if p.pos == before {
                        p.bump();
                    }
                    Self::sync_member(p);
                    self.members.push(MemberRef::Error(p.fence(before, dmark)));
                    if !p.eat_punct(Tok::Comma) {
                        self.closed = p.eat_punct(Tok::RBrace);
                        break;
                    }
                }
            }
        }
        let node = with_doc!(
            p,
            EnumNode {
                span: p.span_from(self.lo),
                // braces included — the `{`..`}` region the loop just
                // consumed (a missing brace degenerates to the cut)
                body_span: p.span_from(self.body_lo),
                closed: self.closed,
                modifiers: std::mem::take(&mut self.modifiers),
                name: crate::Name {
                    ident: self.name.ident,
                    span: self.name.span
                },
                members: std::mem::take(&mut self.members),
                doc: DocData::default(),
            }
        );
        Step::Pop(Done::Item(node.allocate(&mut p.ast)))
    }

    pub(crate) fn absorb(&mut self, _p: &mut Parser, _d: Done) -> Step {
        unreachable!("enum frame pushes no children")
    }
}

// ---- generic parameter list ----
//
// fn/method generic parameters may carry inline admission
// bounds (`<T requires A | B>`), and so do CLASS and STRUCT generics;
// interface/surface generics reject them. A bound suspends the
// enclosing frame at a GenBound stage — the bound itself is a child
// Type frame.

fn generic_params(p: &mut Parser, allow_bounds: bool, owner: &str) -> (Vec<Name>, Option<Name>) {
    p.bump(); // < (the caller checked)
    let mut out = Vec::new();
    let pending = generic_params_more(p, allow_bounds, owner, &mut out);
    (out, pending)
}

/// Continue the list at a parameter name — after `<`, a comma, or an
/// absorbed bound. `Some(n)` when `n requires` suspends the list.
fn generic_params_more(
    p: &mut Parser,
    allow_bounds: bool,
    owner: &str,
    out: &mut Vec<Name>,
) -> Option<Name> {
    p.eat_punct(Tok::Comma); // after an absorbed bound the separator is still ahead
    loop {
        if p.eat_punct(Tok::Gt) {
            return None;
        }
        let n = p.expect_ident("a generic parameter")?;
        out.push(n);
        if p.at_kw("requires") {
            p.bump();
            if allow_bounds {
                return Some(n);
            }
            p.err_here(format!(
                "`{owner}` generic parameters take no `requires` bounds — inline bounds bind function/method/struct generics only"
            ));
            // skip the rejected bound so the list continues cleanly
            while !matches!(
                p.tok(),
                Tok::Comma | Tok::Gt | Tok::Shr | Tok::LParen | Tok::LBrace | Tok::Eof
            ) {
                p.bump();
            }
        }
        if !p.eat_punct(Tok::Comma) {
            p.expect_gt();
            return None;
        }
    }
}

// ---- struct ----

pub(crate) struct TyDeclFrame {
    modifiers: Vec<ModifierNode>,
    lo: u32,
    stage: TdStage,
    name: Name,
    generics: Vec<Name>,
    /// the struct's admission bounds, in `requires` order
    requires: Vec<(Name, TyRef)>,
    /// the generic whose `requires` bound is being parsed (GenBound stage)
    pending: Option<Name>,
    /// the head's declared interfaces, in `implement` clause order
    impls: Vec<TyRef>,
}

#[derive(Clone, Copy)]
enum TdStage {
    GenBound,
    /// the `implement` clause's type paths — one per comma
    ImplTy,
    Body,
}

impl TyDeclFrame {
    pub(crate) fn new(modifiers: Vec<ModifierNode>) -> Self {
        TyDeclFrame {
            modifiers,
            lo: 0,
            stage: TdStage::Body,
            name: Name {
                ident: IdentId(0),
                span: Span::new(0, 0),
            },
            generics: Vec::new(),
            requires: Vec::new(),
            pending: None,
            impls: Vec::new(),
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        self.lo = item_lo(&self.modifiers, p.span().lo);
        p.bump(); // struct
        let Some(name) = p.expect_ident("a struct name") else {
            return Step::Pop(Done::Failed);
        };
        self.name = name;
        if matches!(p.tok(), Tok::Lt) {
            let (gens, pending) = generic_params(p, true, "struct");
            self.generics = gens;
            if let Some(n) = pending {
                self.pending = Some(n);
                self.stage = TdStage::GenBound;
                return Step::Push(Frame::Type(TypeFrame::new_bound(p)));
            }
        }
        self.after_head(p)
    }

    /// After the generic/`requires` head: the optional `implement` clause
    /// and the body — a `(` is refused (one shape grammar).
    fn after_head(&mut self, p: &mut Parser) -> Step {
        if matches!(p.tok(), Tok::LParen) {
            p.err_here(
                "a struct declares its fields in a braced body — `struct Name { field: Ty }` (the call form `Name(..)` is a `[constructor]` member)",
            );
            p.sync_item();
            return Step::Pop(Done::Failed);
        }
        self.after_impl(p)
    }

    /// The head's optional `implement I1, I2` clause — first type, then one
    /// per comma; the terminator (`{` / `;`) follows the last type.
    fn after_impl(&mut self, p: &mut Parser) -> Step {
        if p.at_kw("implement") {
            p.bump(); // implement
            if !matches!(p.tok(), Tok::Ident(_)) || p.at_item_start() {
                p.err_here("expected an interface name after `implement`");
                // drop the offending run without crossing a following
                // item's head, so a bodiless malformed head leaves the
                // next item to the top-level frame
                while !matches!(p.tok(), Tok::LBrace | Tok::Semi | Tok::Eof | Tok::RBrace)
                    && !p.at_item_start()
                {
                    p.bump();
                }
                if p.at_item_start() {
                    return Step::Pop(Done::Failed);
                }
                return self.push_body();
            }
            self.stage = TdStage::ImplTy;
            return Step::Push(Frame::Type(TypeFrame::new(p)));
        }
        self.push_body()
    }

    fn push_body(&mut self) -> Step {
        self.stage = TdStage::Body;
        Step::Push(Frame::TypeBody(TypeBodyFrame::new(BodyMode::Struct)))
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match (self.stage, d) {
            (TdStage::GenBound, Done::Ty(t)) => {
                let g = self.pending.take().expect("bound without a parameter");
                self.requires.push((g, t));
                let pending = generic_params_more(p, true, "struct", &mut self.generics);
                if let Some(n) = pending {
                    self.pending = Some(n);
                    return Step::Push(Frame::Type(TypeFrame::new_bound(p)));
                }
                self.after_head(p)
            }
            // a broken `requires` bound: the child already diagnosed it.
            // Drop the rejected bound run, then keep parsing the head so
            // the declaration (and every following item) survives.
            (TdStage::GenBound, Done::Failed) => {
                self.pending = None;
                while !matches!(
                    p.tok(),
                    Tok::Comma
                        | Tok::Gt
                        | Tok::Shr
                        | Tok::LParen
                        | Tok::LBrace
                        | Tok::Semi
                        | Tok::Eof
                ) {
                    p.bump();
                }
                let owner = "struct";
                if matches!(p.tok(), Tok::Comma | Tok::Gt | Tok::Shr) {
                    let pending = generic_params_more(p, true, owner, &mut self.generics);
                    if let Some(n) = pending {
                        self.pending = Some(n);
                        self.stage = TdStage::GenBound;
                        return Step::Push(Frame::Type(TypeFrame::new_bound(p)));
                    }
                }
                self.after_head(p)
            }
            (TdStage::ImplTy, Done::Ty(t)) => {
                self.impls.push(t);
                if p.eat_punct(Tok::Comma) {
                    return Step::Push(Frame::Type(TypeFrame::new(p)));
                }
                self.push_body()
            }
            // the target is a parse error the child already diagnosed —
            // drop the offending run up to the clause's terminator so the
            // parsed list, the body, and the following items survive
            (TdStage::ImplTy, Done::Failed) => {
                while !matches!(p.tok(), Tok::LBrace | Tok::Semi | Tok::Eof | Tok::RBrace)
                    && !p.at_item_start()
                {
                    p.bump();
                }
                // a malformed bodiless head followed by another item: fail
                // THIS item and let the module frame resync at the next
                // declaration (D's body must not become C's body)
                if p.at_item_start() {
                    return Step::Pop(Done::Failed);
                }
                self.push_body()
            }
            (TdStage::Body, Done::Body(fields, methods, body_span, closed)) => {
                let item = with_doc!(
                    p,
                    StructNode {
                        span: p.span_from(self.lo),
                        body_span,
                        closed,
                        modifiers: std::mem::take(&mut self.modifiers),
                        name: crate::Name {
                            ident: self.name.ident,
                            span: self.name.span
                        },
                        generics: std::mem::take(&mut self.generics),
                        requires: std::mem::take(&mut self.requires),
                        impls: std::mem::take(&mut self.impls),
                        fields,
                        methods,
                        doc: DocData::default(),
                    }
                )
                .allocate(&mut p.ast);
                Step::Pop(Done::Item(item))
            }
            (TdStage::Body, Done::Failed) => Step::Pop(Done::Failed),
            _ => unreachable!("type declarations receive a body"),
        }
    }
}

// ---- interface ----

pub(crate) struct InterfaceFrame {
    modifiers: Vec<ModifierNode>,
    lo: u32,
    name: Name,
    generics: Vec<Name>,
}

impl InterfaceFrame {
    pub(crate) fn new(modifiers: Vec<ModifierNode>) -> Self {
        InterfaceFrame {
            modifiers,
            lo: 0,
            name: Name {
                ident: IdentId(0),
                span: Span::new(0, 0),
            },
            generics: Vec::new(),
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        self.lo = item_lo(&self.modifiers, p.span().lo);
        p.bump(); // interface
        let Some(name) = p.expect_ident("an interface name") else {
            return Step::Pop(Done::Failed);
        };
        self.name = name;
        if matches!(p.tok(), Tok::Lt) {
            let (gens, pending) = generic_params(p, false, "interface");
            self.generics = gens;
            debug_assert!(pending.is_none(), "rejected bounds never suspend");
        }
        Step::Push(Frame::TypeBody(TypeBodyFrame::new(BodyMode::Interface)))
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match d {
            Done::Body(_, methods, body_span, closed) => {
                let node = with_doc!(
                    p,
                    InterfaceNode {
                        span: p.span_from(self.lo),
                        body_span,
                        closed,
                        modifiers: std::mem::take(&mut self.modifiers),
                        name: crate::Name {
                            ident: self.name.ident,
                            span: self.name.span
                        },
                        generics: std::mem::take(&mut self.generics),
                        methods,
                        doc: DocData::default(),
                    }
                );
                Step::Pop(Done::Item(node.allocate(&mut p.ast)))
            }
            Done::Failed => Step::Pop(Done::Failed),
            _ => unreachable!("interface frame receives a body"),
        }
    }
}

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
    f_name: Name,
    f_ty: Option<TyRef>,
    /// member start + diag watermark (the fence's extent)
    before: usize,
    dmark: usize,
    /// the body's left boundary — the `{` (hi recorded at the pop);
    /// the frame's own boundary bookkeeping, braces byte-exact
    body_lo: u32,
}

#[derive(Clone, Copy)]
enum TbStage {
    Open,
    Members,
    FieldTy,
    FieldInit,
    Method,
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
            f_name: Name {
                ident: IdentId(0),
                span: Span::new(0, 0),
            },
            f_ty: None,
            before: 0,
            dmark: 0,
            body_lo: 0,
        }
    }

    fn mode_noun(&self) -> &'static str {
        match self.mode {
            BodyMode::Interface => "interfaces declare method signatures",
            BodyMode::IntrinsicStruct => "intrinsic structs declare bodiless methods",
            BodyMode::Struct => "type bodies declare fields and methods",
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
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

    /// The bracket marker's PARSE half: `[word]` before a member's
    /// modifiers — any contextual ident; the CHECKER validates the
    /// closed marker set. Returns the modifier's SPAN (brackets
    /// included — it is a ModifierNode's own span), the WORD as a
    /// [`Name`] (its own token span — the source door), and the word's
    /// TOKEN text (a diag's verbatim slice; the parse lane has no src
    /// to join, the lexeme rides the token).
    fn parse_member_marker(p: &mut Parser) -> Option<(Span, crate::Name, String)> {
        if !matches!(p.tok(), Tok::LBracket) {
            return None;
        }
        let br = p.span(); // the `[` token — the diag anchor
        let lo = br.lo;
        p.bump(); // [
        let text = match p.tok() {
            Tok::Ident(s) => s.clone(),
            _ => String::new(),
        };
        let word = p
            .expect_ident("a marker name after `[`")
            .unwrap_or(crate::Name {
                ident: IdentId(0),
                span: Span::new(lo, lo),
            });
        if p.expect(Tok::RBracket).is_none() {
            p.err(br, "unterminated marker — `[disposal]`");
        }
        Some((Span::new(lo, p.prev_end.max(lo)), word, text))
    }

    /// skip a refused intrinsic-struct field to its terminator: a `;`
    /// or `,` at the top level (a comma inside a generic/param list is
    /// not the terminator). The struct's own `}` is left for the list.
    fn skip_field(p: &mut Parser) {
        let mut angle = 0i32;
        let mut paren = 0i32;
        let mut bracket = 0i32;
        let mut brace = 0i32;
        loop {
            match p.tok() {
                Tok::Eof => return,
                Tok::Lt => angle += 1,
                Tok::Gt => angle = (angle - 1).max(0),
                Tok::Shr => angle = (angle - 2).max(0),
                Tok::LParen => paren += 1,
                Tok::RParen => paren = (paren - 1).max(0),
                Tok::LBracket => bracket += 1,
                Tok::RBracket => bracket = (bracket - 1).max(0),
                Tok::LBrace => brace += 1,
                Tok::RBrace => {
                    if brace == 0 && angle == 0 && paren == 0 && bracket == 0 {
                        return; // the struct's own `}` — leave it
                    }
                    brace = (brace - 1).max(0);
                }
                Tok::Semi | Tok::Comma
                    if angle == 0 && paren == 0 && bracket == 0 && brace == 0 =>
                {
                    p.bump();
                    return;
                }
                _ => {}
            }
            p.bump();
        }
    }

    fn members_top(&mut self, p: &mut Parser) -> Step {
        loop {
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
                // the `}` closed the body; EOF did not — the edit
                // lane's survivor rule asks exactly this
                return Step::Pop(Done::Body(fields, methods, body, closed));
            }
            self.before = p.pos;
            self.dmark = p.mark();
            match self.mode {
                BodyMode::IntrinsicStruct => {
                    let lo = p.span();
                    let mut mods: Vec<ModifierNode> = Vec::new();
                    if let Some((span, word, _)) = Self::parse_member_marker(p) {
                        mods.push(ModifierNode {
                            span,
                            kind: ModKind::Marker(word),
                        });
                    }
                    while let Tok::Ident(m) = p.tok().clone() {
                        match m.as_str() {
                            "public" => {
                                let m_lo = p.span().lo;
                                p.bump();
                                let v = public_scope(p);
                                mods.push(ModifierNode {
                                    span: Span::new(m_lo, p.prev_end.max(m_lo)),
                                    kind: ModKind::Public(v),
                                });
                            }
                            "static" => {
                                let sp = p.span();
                                p.bump();
                                mods.push(ModifierNode {
                                    span: sp,
                                    kind: ModKind::Static,
                                });
                            }
                            "const" => {
                                let sp = p.span();
                                p.bump();
                                mods.push(ModifierNode {
                                    span: sp,
                                    kind: ModKind::Const,
                                });
                            }
                            "async" => {
                                let sp = p.span();
                                p.bump();
                                mods.push(ModifierNode {
                                    span: sp,
                                    kind: ModKind::Async,
                                });
                            }
                            _ => break,
                        }
                    }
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
                    // refused member is a hole in the field list (the
                    // fence keeps its diag in-stream); the skip is
                    // type-aware so a comma inside `map<str, i32>`
                    // belongs to the type, not the member list.
                    p.err(
                        lo,
                        "an intrinsic struct's layout is the engine's — declare no fields",
                    );
                    Self::skip_field(p);
                    let (before, mark) = (self.before, self.dmark);
                    self.fields.push(FieldRef::Error(p.fence(before, mark)));
                }
                BodyMode::Struct => {
                    let lo = p.span();
                    let mut mods: Vec<ModifierNode> = Vec::new();
                    if let Some((span, word, _)) = Self::parse_member_marker(p) {
                        mods.push(ModifierNode {
                            span,
                            kind: ModKind::Marker(word),
                        });
                    }
                    while let Tok::Ident(m) = p.tok().clone() {
                        match m.as_str() {
                            "public" => {
                                let m_lo = p.span().lo;
                                p.bump();
                                let v = public_scope(p);
                                mods.push(ModifierNode {
                                    span: Span::new(m_lo, p.prev_end.max(m_lo)),
                                    kind: ModKind::Public(v),
                                });
                            }
                            "static" => {
                                let sp = p.span();
                                p.bump();
                                mods.push(ModifierNode {
                                    span: sp,
                                    kind: ModKind::Static,
                                });
                            }
                            "const" => {
                                let sp = p.span();
                                p.bump();
                                mods.push(ModifierNode {
                                    span: sp,
                                    kind: ModKind::Const,
                                });
                            }
                            "async" => {
                                let sp = p.span();
                                p.bump();
                                mods.push(ModifierNode {
                                    span: sp,
                                    kind: ModKind::Async,
                                });
                            }
                            _ => break,
                        }
                    }
                    if matches!(p.tok(), Tok::LBracket) {
                        p.err(lo, "the bracket marker comes first — e.g. `[disposal] public function ..` (marker-before-visibility)");
                    }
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
                        return Step::Push(Frame::Method(MethodFrame::new(
                            mods, lo.lo, true, true,
                        )));
                    }
                    if mods.iter().any(|m| matches!(m.kind, ModKind::Async)) {
                        p.err(lo, "unexpected `async` — a type body field cannot be async");
                    }
                    if mods.iter().any(|m| matches!(m.kind, ModKind::Marker(_))) {
                        p.err(
                            lo,
                            "a bracket marker belongs to a method — `[disposal] function ..`",
                        );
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
                        let head = match p.tok() {
                            Tok::Ident(w) => w.clone(),
                            _ => unreachable!("at_kw matched an ident"),
                        };
                        refuse_scope_head(p, &head);
                        // the edge's own `;` ends the line — one diag,
                        // the whole edge fenced in the field list (a
                        // balanced-brace sync would strand the edge's
                        // `from "…" ;` tail as a second, lying diag);
                        // a `}` at the line's own depth is the type
                        // body's own and stays for the list
                        let mut depth = 0i32;
                        loop {
                            match p.tok() {
                                Tok::Eof => break,
                                Tok::Semi if depth == 0 => {
                                    p.bump();
                                    break;
                                }
                                Tok::LBrace => {
                                    depth += 1;
                                    p.bump();
                                }
                                Tok::RBrace => {
                                    if depth == 0 {
                                        break;
                                    }
                                    depth -= 1;
                                    p.bump();
                                }
                                _ => {
                                    p.bump();
                                }
                            }
                        }
                        let (before, mark) = (self.before, self.dmark);
                        self.fields.push(FieldRef::Error(p.fence(before, mark)));
                        continue;
                    }
                    match p.tok().clone() {
                        Tok::Ident(_) => {
                            let name = p.expect_ident("a field name").unwrap_or(Name {
                                ident: IdentId(0),
                                span: lo,
                            });
                            p.expect(Tok::Colon);
                            self.stage = TbStage::FieldTy;
                            self.f_lo = lo;
                            self.f_mods = mods;
                            self.f_name = name;
                            return Step::Push(Frame::Type(TypeFrame::new(p)));
                        }
                        _ => {
                            let found = p.peek(0).describe();
                            p.err_here(format!("expected a field, found {found}"));
                            p.sync_stmt();
                            let (before, mark) = (self.before, self.dmark);
                            self.fields.push(FieldRef::Error(p.fence(before, mark)));
                        }
                    }
                }
                BodyMode::Interface => {
                    let lo = p.span();
                    let mut mods: Vec<ModifierNode> = Vec::new();
                    let marker = Self::parse_member_marker(p);
                    while let Tok::Ident(m) = p.tok().clone() {
                        match m.as_str() {
                            "public" | "export" => {
                                p.bump();
                                let _ = public_scope(p);
                                p.err(lo, "interface members carry no `public` or `export` — the interface's visibility rules");
                            }
                            "async" => {
                                let sp = p.span();
                                p.bump();
                                mods.push(ModifierNode {
                                    span: sp,
                                    kind: ModKind::Async,
                                });
                            }
                            _ => break,
                        }
                    }
                    if let Some((_, _word, text)) = marker {
                        p.err(lo, format!(
                            "`[{text}]` marks an inherent member — engine contracts are declared on the type's own body, never an interface"
                        ));
                    }
                    if p.at_kw("function") {
                        self.stage = TbStage::Method;
                        return Step::Push(Frame::Method(MethodFrame::new(
                            mods, lo.lo, false, true,
                        )));
                    }
                    let found = p.peek(0).describe();
                    if mods.iter().any(|m| matches!(m.kind, ModKind::Async)) {
                        p.err_here(format!("expected `function` after `async`, found {found}"));
                    } else {
                        let what = self.mode_noun();
                        p.err_here(format!("{what} — expected `function`, found {found}"));
                    }
                    p.sync_stmt();
                }
            }
        }
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match d {
            Done::Method(m) => {
                self.methods.push(m);
                self.stage = TbStage::Members;
                self.members_top(p)
            }
            Done::Ty(t) => {
                debug_assert!(matches!(self.stage, TbStage::FieldTy));
                self.f_ty = Some(t);
                if p.eat_punct(Tok::Eq) {
                    self.stage = TbStage::FieldInit;
                    Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::Full)))
                } else {
                    self.field_done(p, None)
                }
            }
            Done::Expr(e) => {
                debug_assert!(matches!(self.stage, TbStage::FieldInit));
                self.field_done(p, Some(e))
            }
            Done::Failed => match self.stage {
                // the ladder's member tier: a failed method/field-type
                // fences IN its list; the body survives
                TbStage::Method => {
                    p.sync_stmt();
                    let (before, mark) = (self.before, self.dmark);
                    self.methods.push(MethodRef::Error(p.fence(before, mark)));
                    self.stage = TbStage::Members;
                    self.members_top(p)
                }
                TbStage::FieldTy => {
                    p.sync_stmt();
                    let (before, mark) = (self.before, self.dmark);
                    self.fields.push(FieldRef::Error(p.fence(before, mark)));
                    self.stage = TbStage::Members;
                    self.members_top(p)
                }
                // v1: a failed field initializer bails the whole body
                TbStage::FieldInit => Step::Pop(Done::Failed),
                _ => unreachable!(),
            },
            _ => unreachable!("type body receives methods, types, or expressions"),
        }
    }

    fn field_done(&mut self, p: &mut Parser, init: Option<crate::ExprRef>) -> Step {
        let node = with_doc!(
            p,
            FieldDeclNode {
                span: Span::new(self.f_lo.lo, p.prev_end.max(self.f_lo.lo)),
                modifiers: std::mem::take(&mut self.f_mods),
                name: crate::Name {
                    ident: self.f_name.ident,
                    span: self.f_name.span
                },
                ty: self.f_ty.take().expect("field without a type"),
                init,
                doc: DocData::default(),
            }
        );
        self.fields.push(node.allocate(&mut p.ast));
        if !(p.eat_punct(Tok::Semi) || p.eat_punct(Tok::Comma)) {
            // last field before `}` — allowed; otherwise complain
            if !matches!(p.tok(), Tok::RBrace) {
                p.err_here("expected `;` or `,` after a field");
                p.sync_stmt();
            }
        }
        self.stage = TbStage::Members;
        self.members_top(p)
    }
}

// ---- methods ----

pub(crate) struct MethodFrame {
    /// the member's first-token lo — the span law starts the decl there
    /// (the leading modifier when one is spelled, `function` otherwise)
    lo: u32,
    /// the spelled modifiers, in source order
    modifiers: Vec<ModifierNode>,
    with_body: bool,
    allow_bounds: bool,
    stage: MeStage,
    name: Name,
    generics: Vec<Name>,
    pending: Option<Name>,
    bounds: Vec<(Name, TyRef)>,
    params: Option<Vec<ParamRef>>,
    ret: Option<TyRef>,
    /// `Some(msg)` when a braced body is refused with this message —
    /// the intrinsic member lane (`intrinsic struct`); `new` leaves it
    /// `None`
    body_refusal: Option<&'static str>,
}

#[derive(Clone, Copy)]
enum MeStage {
    GenBound,
    Params,
    Ret,
    Body,
}

impl MethodFrame {
    pub(crate) fn new(
        modifiers: Vec<ModifierNode>,
        member_lo: u32,
        with_body: bool,
        allow_bounds: bool,
    ) -> Self {
        MethodFrame {
            lo: member_lo,
            modifiers,
            with_body,
            allow_bounds,
            stage: MeStage::Params,
            name: Name {
                ident: IdentId(0),
                span: Span::new(0, 0),
            },
            generics: Vec::new(),
            pending: None,
            bounds: Vec::new(),
            params: None,
            ret: None,
            body_refusal: None,
        }
    }

    /// the intrinsic member lane — bodiless by law; a `{` body is
    /// diagnosed and swallowed (the member survives, the body does not)
    pub(crate) fn intrinsic(modifiers: Vec<ModifierNode>, member_lo: u32) -> Self {
        let mut f = MethodFrame::new(modifiers, member_lo, false, true);
        f.body_refusal = Some("an intrinsic member is engine-implemented — no body");
        f
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        p.bump(); // fn — the span already starts at the member's first token
        let Some(name) = p.expect_ident("a method name") else {
            return Step::Pop(Done::Failed);
        };
        self.name = name;
        if matches!(p.tok(), Tok::Lt) {
            let (gens, pending) = generic_params(p, self.allow_bounds, "method");
            self.generics = gens;
            if let Some(n) = pending {
                self.pending = Some(n);
                self.stage = MeStage::GenBound;
                return Step::Push(Frame::Type(TypeFrame::new_bound(p)));
            }
        }
        Step::Push(Frame::Params(ParamsFrame::new()))
    }

    fn after_params(&mut self, p: &mut Parser) -> Step {
        if p.eat_punct(Tok::Arrow) {
            self.stage = MeStage::Ret;
            return Step::Push(Frame::Type(TypeFrame::new(p)));
        }
        self.finish_sig(p)
    }

    fn finish_sig(&mut self, p: &mut Parser) -> Step {
        if self.with_body {
            self.stage = MeStage::Body;
            return Step::Push(Frame::Block(BlockFrame::lax(p, self.lo)));
        }
        if let Some(msg) = self.body_refusal {
            if matches!(p.tok(), Tok::LBrace) {
                p.err(p.span(), msg);
                // swallow the refused body's balanced `{..}` exactly —
                // a statement `;` must not strand the member's `}`
                Self::swallow_body(p);
                return self.pop(p, None);
            }
        }
        p.expect(Tok::Semi);
        self.pop(p, None)
    }

    /// consume a balanced brace body, cursor on its opening `{`; the
    /// closing `}` is consumed and the cursor lands on the token after
    /// it (the member list's next member or the struct's `}`)
    fn swallow_body(p: &mut Parser) {
        let mut depth = 0i32;
        loop {
            match p.tok() {
                Tok::Eof => return,
                Tok::LBrace => depth += 1,
                Tok::RBrace => {
                    if depth <= 1 {
                        p.bump();
                        return;
                    }
                    depth -= 1;
                }
                _ => {}
            }
            p.bump();
        }
    }

    fn pop(&mut self, p: &mut Parser, body: Option<Handle<BlockNode>>) -> Step {
        let d = with_doc!(
            p,
            MethodDeclNode {
                span: p.span_from(self.lo),
                modifiers: std::mem::take(&mut self.modifiers),
                name: crate::Name {
                    ident: self.name.ident,
                    span: self.name.span
                },
                generics: std::mem::take(&mut self.generics),
                bounds: std::mem::take(&mut self.bounds),
                params: self.params.take().expect("method without params"),
                ret: self.ret.take(),
                body,
                doc: DocData::default(),
            }
        );
        Step::Pop(Done::Method(d.allocate(&mut p.ast)))
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match (self.stage, d) {
            (MeStage::GenBound, Done::Ty(t)) => {
                let g = self.pending.take().expect("bound without a parameter");
                self.bounds.push((g, t));
                let pending =
                    generic_params_more(p, self.allow_bounds, "method", &mut self.generics);
                if let Some(n) = pending {
                    self.pending = Some(n);
                    return Step::Push(Frame::Type(TypeFrame::new_bound(p)));
                }
                self.stage = MeStage::Params;
                Step::Push(Frame::Params(ParamsFrame::new()))
            }
            (MeStage::GenBound, Done::Failed) => Step::Pop(Done::Failed),
            (MeStage::Params, Done::Members(ps)) => {
                self.params = Some(ps);
                self.after_params(p)
            }
            (MeStage::Params, Done::Failed) => Step::Pop(Done::Failed),
            (MeStage::Ret, Done::Ty(t)) => {
                self.ret = Some(t);
                self.finish_sig(p)
            }
            // the incomplete rung: the return type is being typed —
            // the method survives with the ABSENT ret
            (MeStage::Ret, Done::Failed) => self.finish_sig(p),
            (MeStage::Body, Done::Block(b)) => self.pop(p, Some(b)),
            (MeStage::Body, Done::Failed) if matches!(p.tok(), Tok::Eof) => {
                // the incomplete rung at EOF: the body is being typed —
                // the bodiless method keeps a real member at the cursor
                self.pop(p, None)
            }
            (MeStage::Body, Done::Failed) => Step::Pop(Done::Failed),
            _ => unreachable!("method frame receives params, types, or a body"),
        }
    }
}

// ---- free functions ----

pub(crate) struct FnFrame {
    /// the item's first-token lo — the span law starts the decl there
    /// (the leading modifier when one is spelled, `function` otherwise)
    lo: u32,
    /// the spelled modifiers, in source order — the node's `vis()`/
    /// `is_async()`/`entry()` derive from them
    modifiers: Vec<ModifierNode>,
    stage: FnSStage,
    name: Name,
    generics: Vec<Name>,
    pending: Option<Name>,
    bounds: Vec<(Name, TyRef)>,
    params: Option<Vec<ParamRef>>,
    ret: Option<TyRef>,
}

#[derive(Clone, Copy)]
enum FnSStage {
    GenBound,
    Params,
    Ret,
    Body,
}

impl FnFrame {
    pub(crate) fn new(modifiers: Vec<ModifierNode>) -> Self {
        FnFrame {
            lo: 0,
            modifiers,
            stage: FnSStage::Params,
            name: Name {
                ident: IdentId(0),
                span: Span::new(0, 0),
            },
            generics: Vec::new(),
            pending: None,
            bounds: Vec::new(),
            params: None,
            ret: None,
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        self.lo = item_lo(&self.modifiers, p.span().lo);
        p.bump(); // fn — the lo already covers a leading modifier
        let Some(name) = p.expect_ident("a function name") else {
            return Step::Pop(Done::Failed);
        };
        self.name = name;
        if matches!(p.tok(), Tok::Lt) {
            let (gens, pending) = generic_params(p, true, "function");
            self.generics = gens;
            if let Some(n) = pending {
                self.pending = Some(n);
                self.stage = FnSStage::GenBound;
                return Step::Push(Frame::Type(TypeFrame::new_bound(p)));
            }
        }
        Step::Push(Frame::Params(ParamsFrame::new()))
    }

    fn after_params(&mut self, p: &mut Parser) -> Step {
        if p.eat_punct(Tok::Arrow) {
            self.stage = FnSStage::Ret;
            return Step::Push(Frame::Type(TypeFrame::new(p)));
        }
        self.body(p)
    }

    /// The fn body. A bodiless signature (`fn f(..);`) is the legal
    /// spelling in every file — the checker gates the bodyless *plain*
    /// fn (it is builtin's compiler-lowered intrinsic surface and the
    /// host rows' shape). A braced body rides the block frame.
    fn body(&mut self, p: &mut Parser) -> Step {
        if matches!(p.tok(), Tok::Semi) {
            p.bump();
            return self.pop(p);
        }
        self.stage = FnSStage::Body;
        Step::Push(Frame::Block(BlockFrame::lax(p, self.lo)))
    }

    /// The bodiless pop (a `fn f(..);` signature and the EOF rung):
    /// the fn node carries NO body (`fn f(..);` is the whole signature).
    fn pop(&mut self, p: &mut Parser) -> Step {
        let f = with_doc!(
            p,
            FnNode {
                span: p.span_from(self.lo),
                modifiers: std::mem::take(&mut self.modifiers),
                name: crate::Name {
                    ident: self.name.ident,
                    span: self.name.span
                },
                generics: std::mem::take(&mut self.generics),
                params: self.params.take().expect("function without params"),
                ret: self.ret.take(),
                bounds: std::mem::take(&mut self.bounds),
                body: None,
                closed: true,
                doc: DocData::default(),
            }
        );
        Step::Pop(Done::Item(f.allocate(&mut p.ast)))
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match (self.stage, d) {
            (FnSStage::GenBound, Done::Ty(t)) => {
                let g = self.pending.take().expect("bound without a parameter");
                self.bounds.push((g, t));
                let pending = generic_params_more(p, true, "function", &mut self.generics);
                if let Some(n) = pending {
                    self.pending = Some(n);
                    return Step::Push(Frame::Type(TypeFrame::new_bound(p)));
                }
                self.stage = FnSStage::Params;
                Step::Push(Frame::Params(ParamsFrame::new()))
            }
            (FnSStage::GenBound, Done::Failed) => Step::Pop(Done::Failed),
            (FnSStage::Params, Done::Members(ps)) => {
                self.params = Some(ps);
                self.after_params(p)
            }
            (FnSStage::Params, Done::Failed) => Step::Pop(Done::Failed),
            (FnSStage::Ret, Done::Ty(t)) => {
                self.ret = Some(t);
                self.body(p)
            }
            // the incomplete rung: the return type is being typed —
            // the fn survives with the ABSENT ret (a normal absent
            // slot); the body stage decides the rest
            (FnSStage::Ret, Done::Failed) => self.body(p),
            (FnSStage::Body, Done::Block(body)) => {
                let closed = body.get(&p.ast).closed;
                let f = with_doc!(
                    p,
                    FnNode {
                        span: p.span_from(self.lo),
                        modifiers: std::mem::take(&mut self.modifiers),
                        name: crate::Name {
                            ident: self.name.ident,
                            span: self.name.span
                        },
                        generics: std::mem::take(&mut self.generics),
                        params: self.params.take().expect("function without params"),
                        ret: self.ret.take(),
                        bounds: std::mem::take(&mut self.bounds),
                        body: Some(body),
                        closed,
                        doc: DocData::default(),
                    }
                );
                Step::Pop(Done::Item(f.allocate(&mut p.ast)))
            }
            (FnSStage::Body, Done::Failed) if matches!(p.tok(), Tok::Eof) => {
                // the incomplete rung at EOF: the body is being typed —
                // the synthesized bodiless fn (the `fn f(..);`
                // precedent) keeps a real item at the cursor
                self.pop(p)
            }
            (FnSStage::Body, Done::Failed) => Step::Pop(Done::Failed),
            _ => unreachable!("function frame receives params, types, or a body"),
        }
    }
}

// ---- the linkage spellings (host rows, intrinsic rows, primitives) ----

pub(crate) struct SurfaceFrame {
    /// the dispatch linkage (the modifier chain's derived view stays
    /// the node's truth — the frame needs it before the members parse)
    linkage: Linkage,
    /// the spelled modifiers, in source order — the node's `vis()`/
    /// `linkage()`/`is_async()` derive from them
    modifiers: Vec<ModifierNode>,
    lo: u32,
    stage: SuStage,
    name: Name,
    generics: Vec<Name>,
    params: Option<Vec<ParamRef>>,
    ret: Option<TyRef>,
}

#[derive(Clone, Copy)]
enum SuStage {
    Params,
    Ret,
    Members,
    /// an intrinsic `primitive` body — the child is the `PrimitiveNode`
    Primitive,
}

impl SurfaceFrame {
    pub(crate) fn new(linkage: Linkage, modifiers: Vec<ModifierNode>) -> Self {
        SurfaceFrame {
            linkage,
            modifiers,
            lo: 0,
            stage: SuStage::Params,
            name: Name {
                ident: IdentId(0),
                span: Span::new(0, 0),
            },
            generics: Vec::new(),
            params: None,
            ret: None,
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        let sp = p.span();
        // the linkage keyword — `host` / `intrinsic` — is the item's
        // own leading modifier; the bare and `pub <linkage>` keywords
        // are still ahead and land here. Diagnostics aimed at the
        // keyword keep its own span.
        match p.tok().clone() {
            Tok::Ident(k) if k == "host" => {
                self.modifiers.push(ModifierNode {
                    span: sp,
                    kind: ModKind::Host,
                });
                p.bump();
            }
            Tok::Ident(k) if k == "intrinsic" => {
                self.modifiers.push(ModifierNode {
                    span: sp,
                    kind: ModKind::Intrinsic,
                });
                p.bump();
            }
            _ => {}
        }
        self.lo = item_lo(&self.modifiers, sp.lo);
        match self.linkage {
            Linkage::Host => self.host_step(p),
            Linkage::Intrinsic => self.intrinsic_step(p),
            // the frame exists only for a spelled linkage
            Linkage::Plain => unreachable!("the surface frame dispatches a spelled linkage"),
        }
    }

    /// The `intrinsic` spellings: a bodiless `function`, a fieldless
    /// `struct` (bodiless members only), and a `primitive` (the one
    /// spelling of a boot primitive).
    fn intrinsic_step(&mut self, p: &mut Parser) -> Step {
        match p.tok().clone() {
            Tok::Ident(k) if k == "function" => {
                p.bump();
                let Some(name) = p.expect_ident("a function name") else {
                    return Step::Pop(Done::Failed);
                };
                self.name = name;
                // a generic `intrinsic function` parses: the launcher
                // rows are generic intrinsics (`completer<T>`) — the
                // collector gates the linkage to the engine package,
                // and the lowering table intercepts every call
                if matches!(p.tok(), Tok::Lt) {
                    let (gens, pending) = generic_params(p, false, "intrinsic function");
                    self.generics = gens;
                    debug_assert!(pending.is_none(), "rejected bounds never suspend");
                }
                self.stage = SuStage::Params;
                Step::Push(Frame::Params(ParamsFrame::new()))
            }
            Tok::Ident(k) if k == "struct" => {
                p.bump();
                let Some(name) = p.expect_ident("a struct name") else {
                    return Step::Pop(Done::Failed);
                };
                self.name = name;
                if matches!(p.tok(), Tok::Lt) {
                    let (gens, pending) = generic_params(p, false, "intrinsic struct");
                    self.generics = gens;
                    debug_assert!(pending.is_none(), "rejected bounds never suspend");
                }
                self.stage = SuStage::Members;
                Step::Push(Frame::TypeBody(TypeBodyFrame::new(
                    BodyMode::IntrinsicStruct,
                )))
            }
            Tok::Ident(k) if k == "primitive" => {
                // the boot vocabulary is ambient by kind — no visibility
                // and no modifier may ride the `primitive` item
                if self
                    .modifiers
                    .iter()
                    .any(|m| !matches!(m.kind, ModKind::Intrinsic))
                {
                    p.err(
                        Span::new(self.lo, p.span().hi),
                        "an intrinsic primitive is ambient by kind — it takes no visibility or modifiers",
                    );
                }
                self.stage = SuStage::Primitive;
                Step::Push(Frame::Primitive(PrimitiveFrame::new(self.lo)))
            }
            _ => {
                let found = p.peek(0).describe();
                p.err_here(format!(
                    "expected `function`, `struct`, or `primitive` after `intrinsic`, found {found}"
                ));
                Step::Pop(Done::Failed)
            }
        }
    }

    fn host_step(&mut self, p: &mut Parser) -> Step {
        match p.tok().clone() {
            Tok::Ident(k) if k == "async" => {
                let sp = p.span();
                p.bump();
                self.modifiers.push(ModifierNode {
                    span: sp,
                    kind: ModKind::Async,
                });
                match p.tok().clone() {
                    Tok::Ident(k) if k == "function" => self.host_fn_tail(p),
                    _ => {
                        let found = p.peek(0).describe();
                        p.err_here(format!(
                            "expected `function` after `host async`, found {found}"
                        ));
                        Step::Pop(Done::Failed)
                    }
                }
            }
            Tok::Ident(k) if k == "function" => self.host_fn_tail(p),
            _ => {
                let found = p.peek(0).describe();
                p.err_here(format!("expected `function` after `host`, found {found}"));
                Step::Pop(Done::Failed)
            }
        }
    }

    /// The `function` spelling after `host` (with or without the `async`
    /// marker): the name, then the params. A host row MAY declare type
    /// parameters (the `__builtin_*`-adjacent host-row type-param law:
    /// the values stay concrete, the type parameters are the
    /// compiler's own lane — each crosses as its linked id, prepended
    /// to the argv).
    fn host_fn_tail(&mut self, p: &mut Parser) -> Step {
        p.bump();
        let Some(name) = p.expect_ident("a function name") else {
            return Step::Pop(Done::Failed);
        };
        self.name = name;
        if matches!(p.tok(), Tok::Lt) {
            let (gens, pending) = generic_params(p, false, "host function");
            self.generics = gens;
            debug_assert!(pending.is_none(), "rejected bounds never suspend");
        }
        self.stage = SuStage::Params;
        Step::Push(Frame::Params(ParamsFrame::new()))
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match (self.stage, d) {
            (SuStage::Params, Done::Members(ps)) => {
                self.params = Some(ps);
                if p.eat_punct(Tok::Arrow) {
                    self.stage = SuStage::Ret;
                    return Step::Push(Frame::Type(TypeFrame::new(p)));
                }
                p.expect(Tok::Semi);
                self.pop_fn(p)
            }
            (SuStage::Params, Done::Failed) => Step::Pop(Done::Failed),
            (SuStage::Ret, Done::Ty(t)) => {
                self.ret = Some(t);
                p.expect(Tok::Semi);
                self.pop_fn(p)
            }
            (SuStage::Ret, Done::Failed) => Step::Pop(Done::Failed),
            // the intrinsic struct's body arrives as (fields, methods)
            (SuStage::Members, Done::Body(fields, methods, body_span, closed)) => {
                // ONE NODE PER KIND: the `intrinsic struct` row is a
                // `StructNode` — the linkage rides the modifier chain;
                // it carries bodiless methods only (the body frame
                // refuses the fields, the fence holes ride along)
                let node = with_doc!(
                    p,
                    StructNode {
                        span: p.span_from(self.lo),
                        body_span,
                        closed,
                        modifiers: std::mem::take(&mut self.modifiers),
                        name: crate::Name {
                            ident: self.name.ident,
                            span: self.name.span
                        },
                        generics: std::mem::take(&mut self.generics),
                        requires: Vec::new(),
                        impls: Vec::new(),
                        fields,
                        methods,
                        doc: DocData::default(),
                    }
                );
                Step::Pop(Done::Item(node.allocate(&mut p.ast)))
            }
            (SuStage::Members, Done::Failed) => {
                p.sync_stmt();
                Step::Pop(Done::Failed)
            }
            // the intrinsic primitive's body frame answers the whole
            // item — pass it through (the span already covers
            // `intrinsic`)
            (SuStage::Primitive, Done::Item(i)) => Step::Pop(Done::Item(i)),
            (SuStage::Primitive, Done::Failed) => Step::Pop(Done::Failed),
            (_, d) => unreachable!("surface frame received the wrong child: {d:?}"),
        }
    }

    fn pop_fn(&mut self, p: &mut Parser) -> Step {
        // ONE NODE PER KIND: the crossing signature (`host fn`) is an
        // `FnNode` — linkage rides the modifier chain, the body stays
        // `None` (the row's body the embedder binds)
        let node = with_doc!(
            p,
            FnNode {
                span: p.span_from(self.lo),
                modifiers: std::mem::take(&mut self.modifiers),
                name: crate::Name {
                    ident: self.name.ident,
                    span: self.name.span
                },
                generics: std::mem::take(&mut self.generics),
                bounds: Vec::new(),
                params: self.params.take().expect("surface fn without params"),
                ret: self.ret.take(),
                body: None,
                closed: true,
                doc: DocData::default(),
            }
        );
        Step::Pop(Done::Item(node.allocate(&mut p.ast)))
    }
}

/// `intrinsic primitive <boot> { fn sig(..); .. }` — the one spelling of
/// a boot primitive. Ambient by kind: no visibility, no modifiers. The
/// body is method signatures only (with and without `self`), exactly
/// the surface primitive body the grammar always parsed.
pub(crate) struct PrimitiveFrame {
    /// the item's first-token lo — the `intrinsic` keyword (the node's
    /// span covers the whole spelling)
    lo: u32,
    name: Name,
    /// `intrinsic primitive map<K, V>` — the type parameters (bounds
    /// rejected, exactly the interface lane)
    generics: Vec<Name>,
    members: Vec<MethodRef>,
    /// the brace body's left boundary — the `{` (hi recorded at the
    /// pop); the node's `body_span`
    body_lo: u32,
    /// the body's own `{` landed — a missing opener was already diagnosed
    /// by `expect(Tok::LBrace)` and owns no second closer row
    braced: bool,
}

impl PrimitiveFrame {
    pub(crate) fn new(lo: u32) -> Self {
        PrimitiveFrame {
            lo,
            name: Name {
                ident: IdentId(0),
                span: Span::new(0, 0),
            },
            generics: Vec::new(),
            members: Vec::new(),
            body_lo: 0,
            braced: false,
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        p.bump(); // primitive — the lo already covers a leading `intrinsic`
        let Some(name) = p.expect_ident("a primitive name") else {
            return Step::Pop(Done::Failed);
        };
        self.name = name;
        if matches!(p.tok(), Tok::Lt) {
            let (generics, _pending) = generic_params(p, false, "primitive");
            self.generics = generics;
        }
        match p.expect(Tok::LBrace) {
            Some(s) => {
                self.body_lo = s.lo;
                self.braced = true;
            }
            None => self.body_lo = p.prev_end,
        }
        self.members_top(p)
    }

    fn members_top(&mut self, p: &mut Parser) -> Step {
        loop {
            let closed = p.eat_punct(Tok::RBrace);
            if closed || p.at_eof() {
                if !closed && self.braced {
                    p.err(
                        Span::new(self.body_lo, self.body_lo + 1),
                        UNCLOSED_BRACE_MSG,
                    );
                }
                let node = with_doc!(
                    p,
                    PrimitiveNode {
                        span: p.span_from(self.lo),
                        body_span: p.span_from(self.body_lo),
                        closed,
                        name: crate::Name {
                            ident: self.name.ident,
                            span: self.name.span
                        },
                        generics: std::mem::take(&mut self.generics),
                        members: std::mem::take(&mut self.members),
                        doc: DocData::default(),
                    }
                );
                return Step::Pop(Done::Item(node.allocate(&mut p.ast)));
            }
            let member_lo = p.span().lo;
            let mut mods: Vec<ModifierNode> = Vec::new();
            if p.at_kw("async") {
                let sp = p.span();
                p.bump();
                mods.push(ModifierNode {
                    span: sp,
                    kind: ModKind::Async,
                });
            }
            if p.at_kw("function") {
                return Step::Push(Frame::Method(MethodFrame::new(
                    mods, member_lo, false, false,
                )));
            }
            let found = p.peek(0).describe();
            p.err_here(format!("expected a method declaration, found {found}"));
            p.sync_stmt();
        }
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match d {
            Done::Method(m) => {
                self.members.push(m);
                self.members_top(p)
            }
            Done::Failed => {
                p.sync_stmt();
                self.members_top(p)
            }
            d => unreachable!("primitive frame received the wrong child: {d:?}"),
        }
    }
}

// ---- parameter list ----

pub(crate) struct ParamsFrame {
    out: Vec<ParamRef>,
    stage: PsStage,
    /// the parameter under construction
    p_lo: Span,
    p_name: Name,
    /// param start + diag watermark (the fence's extent)
    before: usize,
    dmark: usize,
}

#[derive(Clone, Copy)]
enum PsStage {
    List,
    Ty,
}

impl ParamsFrame {
    pub(crate) fn new() -> Self {
        ParamsFrame {
            out: Vec::new(),
            stage: PsStage::List,
            p_lo: Span::new(0, 0),
            p_name: Name {
                ident: IdentId(0),
                span: Span::new(0, 0),
            },
            before: 0,
            dmark: 0,
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        if p.expect(Tok::LParen).is_none() {
            return Step::Pop(Done::Failed);
        }
        self.list_top(p)
    }

    /// resync inside a param list: to the `,`, the `)`, or EOF
    fn sync_param(p: &mut Parser) {
        while !matches!(p.tok(), Tok::Comma | Tok::RParen | Tok::Eof) {
            p.bump();
        }
    }

    fn list_top(&mut self, p: &mut Parser) -> Step {
        loop {
            if p.eat_punct(Tok::RParen) {
                return Step::Pop(Done::Members(std::mem::take(&mut self.out)));
            }
            let (before, dmark) = (p.pos, p.mark());
            self.before = before;
            self.dmark = dmark;
            let lo = p.span();
            if p.at_kw("self") {
                let sp = p.bump().span;
                let node = SelfParamNode {
                    span: Span::new(lo.lo, sp.hi.max(lo.lo)),
                }
                .allocate(&mut p.ast);
                self.out.push(node);
                if !p.eat_punct(Tok::Comma) {
                    p.expect(Tok::RParen);
                    return Step::Pop(Done::Members(std::mem::take(&mut self.out)));
                }
                continue;
            }
            let Some(name) = p.expect_ident("a parameter name") else {
                // the ladder's param tier: a broken param fences IN the
                // list — the signature survives with its hole
                Self::sync_param(p);
                self.out.push(ParamRef::Error(p.fence(before, dmark)));
                if !p.eat_punct(Tok::Comma) {
                    p.expect(Tok::RParen);
                    return Step::Pop(Done::Members(std::mem::take(&mut self.out)));
                }
                continue;
            };
            self.p_lo = lo;
            self.p_name = name;
            if p.eat_punct(Tok::Colon) {
                self.stage = PsStage::Ty;
                return Step::Push(Frame::Type(TypeFrame::new(p)));
            }
            let node = ParamNode {
                span: Span::new(lo.lo, p.prev_end.max(lo.lo)),
                name,
                ty: None,
            }
            .allocate(&mut p.ast);
            self.out.push(node);
            if !p.eat_punct(Tok::Comma) {
                p.expect(Tok::RParen);
                return Step::Pop(Done::Members(std::mem::take(&mut self.out)));
            }
        }
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match d {
            Done::Ty(t) => {
                debug_assert!(matches!(self.stage, PsStage::Ty));
                self.stage = PsStage::List;
                let (lo, name) = (self.p_lo, self.p_name);
                let node = ParamNode {
                    span: Span::new(lo.lo, p.prev_end.max(lo.lo)),
                    name,
                    ty: Some(t),
                }
                .allocate(&mut p.ast);
                self.out.push(node);
                if !p.eat_punct(Tok::Comma) {
                    p.expect(Tok::RParen);
                    return Step::Pop(Done::Members(std::mem::take(&mut self.out)));
                }
                self.list_top(p)
            }
            Done::Failed => {
                // the failed param's TYPE: fence in place, continue the
                // list (the ladder's param tier)
                Self::sync_param(p);
                let (before, mark) = (self.before, self.dmark);
                self.out.push(ParamRef::Error(p.fence(before, mark)));
                self.stage = PsStage::List;
                if !p.eat_punct(Tok::Comma) {
                    p.expect(Tok::RParen);
                    return Step::Pop(Done::Members(std::mem::take(&mut self.out)));
                }
                self.list_top(p)
            }
            _ => unreachable!("params frame receives types"),
        }
    }
}
