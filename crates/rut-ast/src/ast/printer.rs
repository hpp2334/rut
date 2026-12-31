//! AstPrinter — the tree renderer (was `dump`): one mapping, two
//! renderers. [`AstPrinter::tree`] maps the whole tree from the root,
//! [`AstPrinter::subtree`] maps any node (an `AnyHandle` window —
//! `node_at` debugging, per-window ≡ comparisons); [`AstPrinter::json`]
//! emits the flattened tagged objects the demo's tree UI consumes (no
//! display strings on the wire — the demo derives every label from
//! `source` + small tables); [`AstPrinter::text`] renders the same
//! tree for the CLI `rut dump` in the labeled `label: value` /
//! `- item` style.
//!
//! The mapping dispatches the SLOT enums (`ItemRef`, `StmtRef`, …);
//! node ids are assigned in DFS pre-order (unique across the per-kind
//! arenas). `Error` slots print as `Error` rows carrying their diag
//! messages — the positional recovery view. The kind labels read the
//! `arenas!` macro's single `NodeKind::NAME` table — a new kind cannot
//! lack a printable name. An `AnyHandle` addressing a dead slot prints
//! the explicit `dead` leaf row — never a panic, never a wrong-arena
//! read. The WIRE IS FROZEN: the emitted JSON and text bytes are the
//! demo's and the corpus oracle's contract.

use crate::ast::error::ErrorNode;
use crate::ast::expr::ExprRef;
use crate::ast::handle::{AnyHandle, Handle, NodeKind};
use crate::ast::item::{AliasNode, EnumMemberNode, ImportNode, Linkage, PrimitiveNode};
use crate::ast::item::{
    EnumNode, FieldDeclNode, FieldRef, FnNode, InterfaceNode, ItemRef, MemberRef, MethodDeclNode,
    MethodRef, ModuleConstNode, ModuleNode, ParamNode, ParamRef, SelfParamNode, StructNode, Vis,
};
use crate::ast::pat::{PatElseNode, PatRef, PatWildNode};
use crate::ast::stmt::{
    BreakNode, ContinueNode, ElseBranch, ForCNode, ForOfNode, IfNode, LetStmtNode, ReturnNode,
    StmtRef, WhenStmtNode, WhileNode,
};
use crate::ast::store::span_of_any;
use crate::ast::ty::TyRef;
use crate::lexer::MAX_DEPTH;
use crate::{
    ArrayLitNode, ArrayRepeatNode, AssertNode, AssignNode, AsyncBlockNode, AwaitNode, BinOp,
    BinaryNode, BlockNode, CallNode, CastNode, Doc, FPartAst, FStrNode, FieldNode, IfExprNode,
    IndexNode, InterpolationExpr, LambdaNode, LitNode, MethodNode, Name, PatLitNode, PatPathNode,
    PathNode, PathSeg, RecordLitNode, TupleNode, TyArrayNode, TyFnNode, TyOptNode, TyPathNode,
    TyTupleNode, TyUnionNode, TypeidNode, UnOp, UnaryNode, WhenArmNode, WhenExprNode,
};

// ---- the print tree ----

pub struct PrintNode {
    id: u32,
    kind: &'static str,
    span: (u32, u32),
    fields: Vec<PrintField>,
}
struct PrintField {
    pub label: &'static str,
    pub val: PrintVal,
}

/// Concrete companions — the Rust mirror of the demo's `d.ts` companion
/// interfaces. The JSON writer is a dumb serializer over these.
struct PrintSeg {
    pub name: String,
    /// the segment ident's recorded span
    pub span: (u32, u32),
    pub generics: Vec<PrintNode>,
}
struct PrintMember {
    pub ident: String,
}
struct PrintRecordField {
    pub ident: String,
    /// the key expression's recorded span
    pub span: (u32, u32),
    /// the written key expression
    pub key: PrintNode,
    /// `Some` = a bare single-segment key (a data field name)
    pub field: Option<String>,
    /// the entry spelled `key: value`
    pub colon: bool,
    pub node: PrintNode,
}
struct PrintBound {
    pub ident: String,
    pub ty: PrintNode,
}
enum PrintFPart {
    Lit(String),
    Interpolation(PrintNode),
}

enum PrintVal {
    Node(Box<PrintNode>),
    Nodes(Vec<PrintNode>),
    Idents(Vec<String>),
    Members(Vec<PrintMember>),
    RecordFields(Vec<PrintRecordField>),
    Bounds(Vec<PrintBound>),
    Segs(Vec<PrintSeg>),
    FParts(Vec<PrintFPart>),
    /// stored strings: interned names
    Str(String),
    /// a raw span pair (`body` — the brace region): `[lo,hi]`, no
    /// fabrication
    Span(u32, u32),
    /// only emitted when true (quietness, not fabrication)
    Flag(bool),
    Vis(Vis),
    /// member visibility — only pushed when annotated (None = the
    /// unannotated module-private default)
    OptVis(Option<Vis>),
    Op(BinOp),
    UnOp(UnOp),
}

// ---- the single mapping ----

fn segs_dump(doc: &Doc, segs: &[PathSeg], next: &mut u32, depth: u32) -> Vec<PrintSeg> {
    segs.iter()
        .map(|s| PrintSeg {
            name: doc.text(s.name.span).to_string(),
            span: (s.name.span.lo, s.name.span.hi),
            generics: s
                .generics
                .iter()
                .map(|&g| ty_dump(doc, g, next, depth + 1))
                .collect(),
        })
        .collect()
}

fn field(label: &'static str, val: PrintVal) -> PrintField {
    PrintField { label, val }
}

/// the dump's linkage words — `Plain` prints nothing (the caller only
/// asks for the crossing rows)
fn linkage_text(l: Linkage) -> &'static str {
    match l {
        Linkage::Plain => "plain",
        Linkage::Host => "host",
        Linkage::Intrinsic => "intrinsic",
    }
}

fn bounds_dump(doc: &Doc, bounds: &[(Name, TyRef)], next: &mut u32, depth: u32) -> PrintVal {
    PrintVal::Bounds(
        bounds
            .iter()
            .map(|(n, t)| PrintBound {
                ident: doc.text(n.span).to_string(),
                ty: ty_dump(doc, *t, next, depth + 1),
            })
            .collect(),
    )
}

/// the head's `impl` clause — type rows in source order
fn impls_dump(doc: &Doc, impls: &[TyRef], next: &mut u32, depth: u32) -> PrintVal {
    PrintVal::Nodes(
        impls
            .iter()
            .map(|&t| ty_dump(doc, t, next, depth + 1))
            .collect(),
    )
}

fn error_dump(doc: &Doc, h: Handle<ErrorNode>, next: &mut u32, depth: u32) -> PrintNode {
    let a = doc.ast();
    let e = h.get(a);
    let span = (e.span.lo, e.span.hi);
    if depth >= MAX_DEPTH {
        return truncated_node(span, next);
    }
    let mut fields = Vec::new();
    for d in &e.diags {
        fields.push(field("diag", PrintVal::Str(d.msg.clone())));
    }
    PrintNode {
        id: take_id(next),
        kind: <ErrorNode as NodeKind>::NAME,
        span,
        fields,
    }
}

fn take_id(next: &mut u32) -> u32 {
    let id = *next;
    *next += 1;
    id
}

/// Beyond the printer's depth budget a node is replaced by this leaf
/// placeholder carrying its span and no children, so a malformed (or
/// merely enormous) recovered tree never recurses without bound.
fn truncated_node(span: (u32, u32), next: &mut u32) -> PrintNode {
    PrintNode {
        id: take_id(next),
        kind: "truncated",
        span,
        fields: Vec::new(),
    }
}

fn item_dump(doc: &Doc, r: ItemRef, next: &mut u32, depth: u32) -> PrintNode {
    let a = doc.ast();
    let span = (r.span(a).lo, r.span(a).hi);
    if depth >= MAX_DEPTH {
        return truncated_node(span, next);
    }
    let id = take_id(next);
    let mut fields: Vec<PrintField> = Vec::new();
    let kind: &'static str = match r {
        ItemRef::Module(h) => {
            module_fields(doc, h.get(a), &mut fields, next, depth);
            <ModuleNode as NodeKind>::NAME
        }
        ItemRef::Import(h) => {
            let d = h.get(a);
            fields.push(field("vis", PrintVal::Vis(d.vis())));
            fields.push(field(
                "names",
                PrintVal::Idents(
                    d.local_names()
                        .map(|n| doc.text(n.span).to_string())
                        .collect(),
                ),
            ));
            fields.push(field("spec", PrintVal::Str(d.spec.text.clone())));
            <ImportNode as NodeKind>::NAME
        }
        ItemRef::Alias(h) => {
            let d: &AliasNode = h.get(a);
            fields.push(field("vis", PrintVal::Vis(d.vis())));
            fields.push(field(
                "name",
                PrintVal::Str(doc.text(d.name.span).to_string()),
            ));
            fields.push(field(
                "target",
                PrintVal::Node(Box::new(ty_dump(doc, d.target, next, depth + 1))),
            ));
            <AliasNode as NodeKind>::NAME
        }
        ItemRef::ModuleConst(h) => {
            let d: &ModuleConstNode = h.get(a);
            fields.push(field("vis", PrintVal::Vis(d.vis())));
            fields.push(field(
                "name",
                PrintVal::Str(doc.text(d.name.span).to_string()),
            ));
            if let Some(t) = d.ty {
                fields.push(field(
                    "ty",
                    PrintVal::Node(Box::new(ty_dump(doc, t, next, depth + 1))),
                ));
            }
            fields.push(field(
                "init",
                PrintVal::Node(Box::new(expr_dump(doc, d.init, next, depth + 1))),
            ));
            <ModuleConstNode as NodeKind>::NAME
        }
        ItemRef::Enum(h) => {
            let d: &EnumNode = h.get(a);
            fields.push(field("vis", PrintVal::Vis(d.vis())));
            fields.push(field(
                "name",
                PrintVal::Str(doc.text(d.name.span).to_string()),
            ));
            fields.push(field(
                "body",
                PrintVal::Span(d.body_span.lo, d.body_span.hi),
            ));
            fields.push(field(
                "members",
                PrintVal::Members(
                    d.members
                        .iter()
                        .map(|m| match m {
                            MemberRef::Member(mh) => PrintMember {
                                ident: doc.text(mh.get(a).name.span).to_string(),
                            },
                            MemberRef::Error(_) => PrintMember {
                                ident: "<error>".to_string(),
                            },
                        })
                        .collect(),
                ),
            ));
            <EnumNode as NodeKind>::NAME
        }
        ItemRef::Struct(h) => {
            let d: &StructNode = h.get(a);
            decl_fields(
                doc,
                &mut fields,
                (d.body_span.lo, d.body_span.hi),
                d.vis(),
                d.name,
                &d.generics,
                &d.fields,
                &d.methods,
                next,
                depth,
            );
            if !matches!(d.linkage(), Linkage::Plain) {
                fields.push(field(
                    "linkage",
                    PrintVal::Str(linkage_text(d.linkage()).to_string()),
                ));
            }
            if !d.requires.is_empty() {
                fields.push(field(
                    "bounds",
                    bounds_dump(doc, &d.requires, next, depth + 1),
                ));
            }
            if !d.impls.is_empty() {
                fields.push(field("impls", impls_dump(doc, &d.impls, next, depth + 1)));
            }
            <StructNode as NodeKind>::NAME
        }
        ItemRef::Interface(h) => {
            let d: &InterfaceNode = h.get(a);
            fields.push(field("vis", PrintVal::Vis(d.vis())));
            fields.push(field(
                "name",
                PrintVal::Str(doc.text(d.name.span).to_string()),
            ));
            fields.push(field(
                "body",
                PrintVal::Span(d.body_span.lo, d.body_span.hi),
            ));
            if !d.generics.is_empty() {
                fields.push(field(
                    "generics",
                    PrintVal::Idents(
                        d.generics
                            .iter()
                            .map(|g| doc.text(g.span).to_string())
                            .collect(),
                    ),
                ));
            }
            fields.push(field(
                "methods",
                PrintVal::Nodes(
                    d.methods
                        .iter()
                        .map(|m| method_dump(doc, *m, next, depth + 1))
                        .collect(),
                ),
            ));
            <InterfaceNode as NodeKind>::NAME
        }
        ItemRef::Fn(h) => {
            let f: &FnNode = h.get(a);
            fields.push(field("vis", PrintVal::Vis(f.vis())));
            if !matches!(f.linkage(), Linkage::Plain) {
                fields.push(field(
                    "linkage",
                    PrintVal::Str(linkage_text(f.linkage()).to_string()),
                ));
            }
            if f.is_async() {
                fields.push(field("async", PrintVal::Flag(true)));
            }
            fields.push(field(
                "name",
                PrintVal::Str(doc.text(f.name.span).to_string()),
            ));
            if !f.generics.is_empty() {
                fields.push(field(
                    "generics",
                    PrintVal::Idents(
                        f.generics
                            .iter()
                            .map(|g| doc.text(g.span).to_string())
                            .collect(),
                    ),
                ));
            }
            fields.push(field(
                "params",
                PrintVal::Nodes(
                    f.params
                        .iter()
                        .map(|p| param_dump(doc, *p, next, depth + 1))
                        .collect(),
                ),
            ));
            if let Some(r) = f.ret {
                fields.push(field(
                    "ret",
                    PrintVal::Node(Box::new(ty_dump(doc, r, next, depth + 1))),
                ));
            }
            if !f.bounds.is_empty() {
                fields.push(field(
                    "bounds",
                    bounds_dump(doc, &f.bounds, next, depth + 1),
                ));
            }
            if let Some(b) = f.body {
                fields.push(field(
                    "body",
                    PrintVal::Node(Box::new(block_dump(doc, b, next, depth + 1))),
                ));
            }
            <FnNode as NodeKind>::NAME
        }
        ItemRef::Primitive(h) => {
            let d: &PrimitiveNode = h.get(a);
            fields.push(field(
                "name",
                PrintVal::Str(doc.text(d.name.span).to_string()),
            ));
            if !d.generics.is_empty() {
                fields.push(field(
                    "generics",
                    PrintVal::Idents(
                        d.generics
                            .iter()
                            .map(|g| doc.text(g.span).to_string())
                            .collect(),
                    ),
                ));
            }
            fields.push(field(
                "body",
                PrintVal::Span(d.body_span.lo, d.body_span.hi),
            ));
            fields.push(field(
                "members",
                PrintVal::Nodes(
                    d.members
                        .iter()
                        .map(|m| method_dump(doc, *m, next, depth + 1))
                        .collect(),
                ),
            ));
            <PrimitiveNode as NodeKind>::NAME
        }
        ItemRef::Error(h) => return error_dump(doc, h, next, depth),
    };
    PrintNode {
        id,
        kind,
        span,
        fields,
    }
}

fn module_fields(
    doc: &Doc,
    d: &ModuleNode,
    fields: &mut Vec<PrintField>,
    next: &mut u32,
    depth: u32,
) {
    fields.push(field(
        "items",
        PrintVal::Nodes(
            d.items
                .iter()
                .map(|&i| item_dump(doc, i, next, depth + 1))
                .collect(),
        ),
    ));
}

#[allow(clippy::too_many_arguments)]
fn decl_fields(
    doc: &Doc,
    fields: &mut Vec<PrintField>,
    body: (u32, u32),
    vis: Vis,
    name: Name,
    generics: &[Name],
    fs: &[FieldRef],
    methods: &[MethodRef],
    next: &mut u32,
    depth: u32,
) {
    fields.push(field("vis", PrintVal::Vis(vis)));
    fields.push(field(
        "name",
        PrintVal::Str(doc.text(name.span).to_string()),
    ));
    fields.push(field("body", PrintVal::Span(body.0, body.1)));
    if !generics.is_empty() {
        fields.push(field(
            "generics",
            PrintVal::Idents(
                generics
                    .iter()
                    .map(|g| doc.text(g.span).to_string())
                    .collect(),
            ),
        ));
    }
    fields.push(field(
        "fields",
        PrintVal::Nodes(
            fs.iter()
                .map(|f| field_dump(doc, *f, next, depth + 1))
                .collect(),
        ),
    ));
    fields.push(field(
        "methods",
        PrintVal::Nodes(
            methods
                .iter()
                .map(|m| method_dump(doc, *m, next, depth + 1))
                .collect(),
        ),
    ));
}

fn field_dump(doc: &Doc, r: FieldRef, next: &mut u32, depth: u32) -> PrintNode {
    match r {
        FieldRef::Field(h) => field_decl_dump(doc, h, next, depth),
        FieldRef::Error(h) => error_dump(doc, h, next, depth),
    }
}

fn field_decl_dump(doc: &Doc, h: Handle<FieldDeclNode>, next: &mut u32, depth: u32) -> PrintNode {
    let a = doc.ast();
    let d = h.get(a);
    if depth >= MAX_DEPTH {
        return truncated_node((d.span.lo, d.span.hi), next);
    }
    let mut fields = Vec::new();
    if let Some(v) = d.vis() {
        fields.push(field("vis", PrintVal::OptVis(Some(v))));
    }
    if d.is_static() {
        fields.push(field("static", PrintVal::Flag(true)));
    }
    if d.is_const() {
        fields.push(field("const", PrintVal::Flag(true)));
    }
    fields.push(field(
        "name",
        PrintVal::Str(doc.text(d.name.span).to_string()),
    ));
    fields.push(field(
        "ty",
        PrintVal::Node(Box::new(ty_dump(doc, d.ty, next, depth + 1))),
    ));
    if let Some(i) = d.init {
        fields.push(field(
            "init",
            PrintVal::Node(Box::new(expr_dump(doc, i, next, depth + 1))),
        ));
    }
    PrintNode {
        id: take_id(next),
        kind: <FieldDeclNode as NodeKind>::NAME,
        span: (d.span.lo, d.span.hi),
        fields,
    }
}

fn method_dump(doc: &Doc, r: MethodRef, next: &mut u32, depth: u32) -> PrintNode {
    match r {
        MethodRef::Method(h) => method_decl_dump(doc, h, next, depth),
        MethodRef::Error(h) => error_dump(doc, h, next, depth),
    }
}

fn method_decl_dump(doc: &Doc, h: Handle<MethodDeclNode>, next: &mut u32, depth: u32) -> PrintNode {
    let a = doc.ast();
    let d = h.get(a);
    if depth >= MAX_DEPTH {
        return truncated_node((d.span.lo, d.span.hi), next);
    }
    let mut fields = Vec::new();
    if let Some(v) = d.vis() {
        fields.push(field("vis", PrintVal::OptVis(Some(v))));
    }
    if d.is_async() {
        fields.push(field("async", PrintVal::Flag(true)));
    }
    if let Some(m) = d.marker() {
        fields.push(field("marker", PrintVal::Str(doc.text(m.span).to_string())));
    }
    fields.push(field(
        "name",
        PrintVal::Str(doc.text(d.name.span).to_string()),
    ));
    if !d.generics.is_empty() {
        fields.push(field(
            "generics",
            PrintVal::Idents(
                d.generics
                    .iter()
                    .map(|g| doc.text(g.span).to_string())
                    .collect(),
            ),
        ));
    }
    fields.push(field(
        "params",
        PrintVal::Nodes(
            d.params
                .iter()
                .map(|p| param_dump(doc, *p, next, depth + 1))
                .collect(),
        ),
    ));
    if let Some(r) = d.ret {
        fields.push(field(
            "ret",
            PrintVal::Node(Box::new(ty_dump(doc, r, next, depth + 1))),
        ));
    }
    if !d.bounds.is_empty() {
        fields.push(field(
            "bounds",
            bounds_dump(doc, &d.bounds, next, depth + 1),
        ));
    }
    if let Some(b) = d.body {
        fields.push(field(
            "body",
            PrintVal::Node(Box::new(block_dump(doc, b, next, depth + 1))),
        ));
    }
    PrintNode {
        id: take_id(next),
        kind: <MethodDeclNode as NodeKind>::NAME,
        span: (d.span.lo, d.span.hi),
        fields,
    }
}

fn param_dump(doc: &Doc, r: ParamRef, next: &mut u32, depth: u32) -> PrintNode {
    let a = doc.ast();
    let span = (r.span(a).lo, r.span(a).hi);
    if depth >= MAX_DEPTH {
        return truncated_node(span, next);
    }
    match r {
        ParamRef::Param(h) => {
            let d: &ParamNode = h.get(a);
            let mut fields = Vec::new();
            fields.push(field(
                "name",
                PrintVal::Str(doc.text(d.name.span).to_string()),
            ));
            if let Some(t) = d.ty {
                fields.push(field(
                    "ty",
                    PrintVal::Node(Box::new(ty_dump(doc, t, next, depth + 1))),
                ));
            }
            PrintNode {
                id: take_id(next),
                kind: <ParamNode as NodeKind>::NAME,
                span: (d.span.lo, d.span.hi),
                fields,
            }
        }
        ParamRef::SelfParam(h) => {
            let d: &SelfParamNode = h.get(a);
            let fields = Vec::new();
            PrintNode {
                id: take_id(next),
                kind: <SelfParamNode as NodeKind>::NAME,
                span: (d.span.lo, d.span.hi),
                fields,
            }
        }
        ParamRef::Error(h) => error_dump(doc, h, next, depth),
    }
}

fn block_dump(doc: &Doc, h: Handle<BlockNode>, next: &mut u32, depth: u32) -> PrintNode {
    let a = doc.ast();
    let d = h.get(a);
    if depth >= MAX_DEPTH {
        return truncated_node((d.span.lo, d.span.hi), next);
    }
    let mut fields = Vec::new();
    fields.push(field(
        "stmts",
        PrintVal::Nodes(
            d.stmts
                .iter()
                .map(|s| stmt_dump(doc, *s, next, depth + 1))
                .collect(),
        ),
    ));
    if let Some(t) = d.tail {
        fields.push(field(
            "tail",
            PrintVal::Node(Box::new(expr_dump(doc, t, next, depth + 1))),
        ));
    }
    PrintNode {
        id: take_id(next),
        kind: <BlockNode as NodeKind>::NAME,
        span: (d.span.lo, d.span.hi),
        fields,
    }
}

fn stmt_dump(doc: &Doc, r: StmtRef, next: &mut u32, depth: u32) -> PrintNode {
    let a = doc.ast();
    let span = (r.span(a).lo, r.span(a).hi);
    if depth >= MAX_DEPTH {
        return truncated_node(span, next);
    }
    let id = take_id(next);
    let mut fields: Vec<PrintField> = Vec::new();
    let kind: &'static str = match r {
        StmtRef::Let(h) => {
            let d: &LetStmtNode = h.get(a);
            if d.is_const {
                fields.push(field("const", PrintVal::Flag(true)));
            }
            fields.push(field(
                "name",
                PrintVal::Str(doc.text(d.name.span).to_string()),
            ));
            if let Some(names) = &d.destructure {
                fields.push(field(
                    "destructure",
                    PrintVal::Str(
                        names
                            .iter()
                            .map(|n| doc.text(n.span).to_string())
                            .collect::<Vec<_>>()
                            .join(", "),
                    ),
                ));
            }
            if let Some(t) = d.ty {
                fields.push(field(
                    "ty",
                    PrintVal::Node(Box::new(ty_dump(doc, t, next, depth + 1))),
                ));
            }
            fields.push(field(
                "init",
                PrintVal::Node(Box::new(expr_dump(doc, d.init, next, depth + 1))),
            ));
            <LetStmtNode as NodeKind>::NAME
        }
        StmtRef::If(h) => {
            let d: &IfNode = h.get(a);
            fields.push(field(
                "cond",
                PrintVal::Node(Box::new(expr_dump(doc, d.cond, next, depth + 1))),
            ));
            fields.push(field(
                "then",
                PrintVal::Node(Box::new(block_dump(doc, d.then, next, depth + 1))),
            ));
            if let Some(e) = d.els {
                fields.push(field(
                    "els",
                    PrintVal::Node(Box::new(else_dump(doc, e, next, depth + 1))),
                ));
            }
            <IfNode as NodeKind>::NAME
        }
        StmtRef::While(h) => {
            let d: &WhileNode = h.get(a);
            fields.push(field(
                "cond",
                PrintVal::Node(Box::new(expr_dump(doc, d.cond, next, depth + 1))),
            ));
            fields.push(field(
                "body",
                PrintVal::Node(Box::new(block_dump(doc, d.body, next, depth + 1))),
            ));
            <WhileNode as NodeKind>::NAME
        }
        StmtRef::ForOf(h) => {
            let d: &ForOfNode = h.get(a);
            if d.is_const {
                fields.push(field("const", PrintVal::Flag(true)));
            }
            fields.push(field(
                "var",
                PrintVal::Str(doc.text(d.var.span).to_string()),
            ));
            if let Some(names) = &d.destructure {
                fields.push(field(
                    "destructure",
                    PrintVal::Str(
                        names
                            .iter()
                            .map(|n| doc.text(n.span).to_string())
                            .collect::<Vec<_>>()
                            .join(", "),
                    ),
                ));
            }
            fields.push(field(
                "iter",
                PrintVal::Node(Box::new(expr_dump(doc, d.iter, next, depth + 1))),
            ));
            fields.push(field(
                "body",
                PrintVal::Node(Box::new(block_dump(doc, d.body, next, depth + 1))),
            ));
            <ForOfNode as NodeKind>::NAME
        }
        StmtRef::ForC(h) => {
            let d: &ForCNode = h.get(a);
            fields.push(field(
                "var",
                PrintVal::Str(doc.text(d.var.span).to_string()),
            ));
            fields.push(field(
                "init",
                PrintVal::Node(Box::new(expr_dump(doc, d.init, next, depth + 1))),
            ));
            fields.push(field(
                "cond",
                PrintVal::Node(Box::new(expr_dump(doc, d.cond, next, depth + 1))),
            ));
            fields.push(field(
                "update",
                PrintVal::Node(Box::new(expr_dump(doc, d.update, next, depth + 1))),
            ));
            fields.push(field(
                "body",
                PrintVal::Node(Box::new(block_dump(doc, d.body, next, depth + 1))),
            ));
            <ForCNode as NodeKind>::NAME
        }
        StmtRef::Return(h) => {
            let d: &ReturnNode = h.get(a);
            if let Some(v) = d.value {
                fields.push(field(
                    "value",
                    PrintVal::Node(Box::new(expr_dump(doc, v, next, depth + 1))),
                ));
            }
            <ReturnNode as NodeKind>::NAME
        }
        StmtRef::Break(_) => <BreakNode as NodeKind>::NAME,
        StmtRef::Continue(_) => <ContinueNode as NodeKind>::NAME,
        StmtRef::When(h) => {
            let d: &WhenStmtNode = h.get(a);
            fields.push(field(
                "scrut",
                PrintVal::Node(Box::new(expr_dump(doc, d.scrut, next, depth + 1))),
            ));
            fields.push(field(
                "arms",
                PrintVal::Nodes(
                    d.arms
                        .iter()
                        .map(|&x| arm_dump(doc, x, next, depth + 1))
                        .collect(),
                ),
            ));
            <WhenStmtNode as NodeKind>::NAME
        }
        StmtRef::Expr(e) => {
            fields.push(field(
                "expr",
                PrintVal::Node(Box::new(expr_dump(doc, e, next, depth + 1))),
            ));
            "ExprStmt"
        }
        StmtRef::Error(h) => return error_dump(doc, h, next, depth),
    };
    PrintNode {
        id,
        kind,
        span,
        fields,
    }
}

fn else_dump(doc: &Doc, e: ElseBranch, next: &mut u32, depth: u32) -> PrintNode {
    match e {
        ElseBranch::If(h) => stmt_dump(doc, StmtRef::If(h), next, depth),
        ElseBranch::Block(h) => block_dump(doc, h, next, depth),
    }
}

fn arm_dump(doc: &Doc, h: Handle<WhenArmNode>, next: &mut u32, depth: u32) -> PrintNode {
    let a = doc.ast();
    let d = h.get(a);
    if depth >= MAX_DEPTH {
        return truncated_node((d.span.lo, d.span.hi), next);
    }
    let fields = vec![
        field(
            "pats",
            PrintVal::Nodes(
                d.pats
                    .iter()
                    .map(|p| pat_dump(doc, *p, next, depth + 1))
                    .collect(),
            ),
        ),
        field(
            "body",
            PrintVal::Node(Box::new(expr_dump(doc, d.body, next, depth + 1))),
        ),
    ];
    PrintNode {
        id: take_id(next),
        kind: <WhenArmNode as NodeKind>::NAME,
        span: (d.span.lo, d.span.hi),
        fields,
    }
}

fn pat_dump(doc: &Doc, r: PatRef, next: &mut u32, depth: u32) -> PrintNode {
    let a = doc.ast();
    let span = (r.span(a).lo, r.span(a).hi);
    if depth >= MAX_DEPTH {
        return truncated_node(span, next);
    }
    let id = take_id(next);
    let mut fields: Vec<PrintField> = Vec::new();
    let kind: &'static str = match r {
        PatRef::Lit(h) => {
            let d: &PatLitNode = h.get(a);
            fields.push(field(
                "expr",
                PrintVal::Node(Box::new(expr_dump(doc, d.expr, next, depth + 1))),
            ));
            <PatLitNode as NodeKind>::NAME
        }
        PatRef::Path(h) => {
            let d: &PatPathNode = h.get(a);
            fields.push(field(
                "segs",
                PrintVal::Segs(segs_dump(doc, &d.segs, next, depth + 1)),
            ));
            <PatPathNode as NodeKind>::NAME
        }
        PatRef::Wild(_) => <PatWildNode as NodeKind>::NAME,
        PatRef::Else(_) => <PatElseNode as NodeKind>::NAME,
        PatRef::Error(h) => return error_dump(doc, h, next, depth),
    };
    PrintNode {
        id,
        kind,
        span,
        fields,
    }
}

fn ty_dump(doc: &Doc, r: TyRef, next: &mut u32, depth: u32) -> PrintNode {
    let a = doc.ast();
    let span = (r.span(a).lo, r.span(a).hi);
    if depth >= MAX_DEPTH {
        return truncated_node(span, next);
    }
    let id = take_id(next);
    let mut fields: Vec<PrintField> = Vec::new();
    let kind: &'static str = match r {
        TyRef::Path(h) => {
            let d: &TyPathNode = h.get(a);
            fields.push(field(
                "segs",
                PrintVal::Segs(segs_dump(doc, &d.segs, next, depth + 1)),
            ));
            <TyPathNode as NodeKind>::NAME
        }
        TyRef::Self_(h) => {
            let _d: &crate::ast::ty::SelfTyNode = h.get(a);
            <crate::ast::ty::SelfTyNode as NodeKind>::NAME
        }
        TyRef::Fn(h) => {
            let d: &TyFnNode = h.get(a);
            fields.push(field(
                "params",
                PrintVal::Nodes(
                    d.params
                        .iter()
                        .map(|p| ty_dump(doc, *p, next, depth + 1))
                        .collect(),
                ),
            ));
            // an omitted return is STRUCTURE (`ret: None`); the wire is
            // FROZEN, so the row is the one the parse synthesized
            // before — a `TyPath` at the fn-type's own span (the
            // degenerate nil seg shared it by construction) with one
            // segment spelled `nil`
            let ret = match d.ret {
                Some(t) => ty_dump(doc, t, next, depth + 1),
                None => {
                    let id = take_id(next);
                    PrintNode {
                        id,
                        kind: <TyPathNode as NodeKind>::NAME,
                        span: (d.span.lo, d.span.hi),
                        fields: vec![field(
                            "segs",
                            PrintVal::Segs(vec![PrintSeg {
                                name: "nil".to_string(),
                                span: (d.span.lo, d.span.hi),
                                generics: Vec::new(),
                            }]),
                        )],
                    }
                }
            };
            fields.push(field("ret", PrintVal::Node(Box::new(ret))));
            <TyFnNode as NodeKind>::NAME
        }
        TyRef::Opt(h) => {
            let d: &TyOptNode = h.get(a);
            fields.push(field(
                "inner",
                PrintVal::Node(Box::new(ty_dump(doc, d.inner, next, depth + 1))),
            ));
            <TyOptNode as NodeKind>::NAME
        }
        TyRef::Array(h) => {
            let d: &TyArrayNode = h.get(a);
            fields.push(field(
                "elem",
                PrintVal::Node(Box::new(ty_dump(doc, d.elem, next, depth + 1))),
            ));
            <TyArrayNode as NodeKind>::NAME
        }
        TyRef::Tuple(h) => {
            let d: &TyTupleNode = h.get(a);
            fields.push(field(
                "elems",
                PrintVal::Nodes(
                    d.elems
                        .iter()
                        .map(|e| ty_dump(doc, *e, next, depth + 1))
                        .collect(),
                ),
            ));
            <TyTupleNode as NodeKind>::NAME
        }
        TyRef::Union(h) => {
            let d: &TyUnionNode = h.get(a);
            fields.push(field(
                "elems",
                PrintVal::Nodes(
                    d.elems
                        .iter()
                        .map(|e| ty_dump(doc, *e, next, depth + 1))
                        .collect(),
                ),
            ));
            <TyUnionNode as NodeKind>::NAME
        }
        TyRef::Error(h) => return error_dump(doc, h, next, depth),
    };
    PrintNode {
        id,
        kind,
        span,
        fields,
    }
}

fn interpolation_dump(
    doc: &Doc,
    h: Handle<InterpolationExpr>,
    next: &mut u32,
    depth: u32,
) -> PrintNode {
    let a = doc.ast();
    let d = h.get(a);
    let span = (d.span.lo, d.span.hi);
    if depth >= MAX_DEPTH {
        return truncated_node(span, next);
    }
    let id = take_id(next);
    let target = match d.target {
        crate::InterpolationRef::Path(p) => expr_dump(doc, ExprRef::Path(p), next, depth + 1),
        crate::InterpolationRef::Self_(s) => expr_dump(doc, ExprRef::Self_(s), next, depth + 1),
        crate::InterpolationRef::Error(e) => error_dump(doc, e, next, depth + 1),
    };
    PrintNode {
        id,
        kind: <InterpolationExpr as NodeKind>::NAME,
        span,
        fields: vec![field("target", PrintVal::Node(Box::new(target)))],
    }
}

fn expr_dump(doc: &Doc, r: ExprRef, next: &mut u32, depth: u32) -> PrintNode {
    let a = doc.ast();
    let span = (r.span(a).lo, r.span(a).hi);
    if depth >= MAX_DEPTH {
        return truncated_node(span, next);
    }
    let id = take_id(next);
    let mut fields: Vec<PrintField> = Vec::new();
    let kind: &'static str = match r {
        ExprRef::Block(h) => return block_dump(doc, h, next, depth + 1),
        ExprRef::AsyncBlock(h) => {
            let d: &AsyncBlockNode = h.get(a);
            fields.push(field(
                "body",
                PrintVal::Node(Box::new(block_dump(doc, d.body, next, depth + 1))),
            ));
            <AsyncBlockNode as NodeKind>::NAME
        }
        ExprRef::Lit(h) => {
            let _d: &LitNode = h.get(a);
            "Lit" // value derived: src[lo..hi]
        }
        ExprRef::Path(h) => {
            let d: &crate::ast::expr::PathNode = h.get(a);
            fields.push(field(
                "segs",
                PrintVal::Segs(segs_dump(doc, &d.segs, next, depth + 1)),
            ));
            <PathNode as NodeKind>::NAME
        }
        ExprRef::Self_(h) => {
            let _d: &crate::ast::expr::SelfNode = h.get(a);
            <crate::ast::expr::SelfNode as NodeKind>::NAME // value derived: src[lo..hi]
        }
        ExprRef::Call(h) => {
            let d: &CallNode = h.get(a);
            fields.push(field(
                "callee",
                PrintVal::Node(Box::new(expr_dump(doc, d.callee, next, depth + 1))),
            ));
            fields.push(field(
                "args",
                PrintVal::Nodes(
                    d.args
                        .iter()
                        .map(|x| expr_dump(doc, *x, next, depth + 1))
                        .collect(),
                ),
            ));
            <CallNode as NodeKind>::NAME
        }
        ExprRef::Method(h) => {
            let d: &MethodNode = h.get(a);
            fields.push(field(
                "recv",
                PrintVal::Node(Box::new(expr_dump(doc, d.recv, next, depth + 1))),
            ));
            if let Some(m) = d.member {
                fields.push(field("name", PrintVal::Str(doc.text(m.span).to_string())));
            }
            if !d.generics.is_empty() {
                fields.push(field(
                    "generics",
                    PrintVal::Nodes(
                        d.generics
                            .iter()
                            .map(|g| ty_dump(doc, *g, next, depth + 1))
                            .collect(),
                    ),
                ));
            }
            fields.push(field(
                "args",
                PrintVal::Nodes(
                    d.args
                        .iter()
                        .map(|x| expr_dump(doc, *x, next, depth + 1))
                        .collect(),
                ),
            ));
            <MethodNode as NodeKind>::NAME
        }
        ExprRef::Field(h) => {
            let d: &FieldNode = h.get(a);
            fields.push(field(
                "recv",
                PrintVal::Node(Box::new(expr_dump(doc, d.recv, next, depth + 1))),
            ));
            fields.push(field(
                "name",
                PrintVal::Str(doc.text(d.name.span).to_string()),
            ));
            <FieldNode as NodeKind>::NAME
        }
        ExprRef::Index(h) => {
            let d: &IndexNode = h.get(a);
            fields.push(field(
                "recv",
                PrintVal::Node(Box::new(expr_dump(doc, d.recv, next, depth + 1))),
            ));
            fields.push(field(
                "idx",
                PrintVal::Node(Box::new(expr_dump(doc, d.idx, next, depth + 1))),
            ));
            <IndexNode as NodeKind>::NAME
        }
        ExprRef::Unary(h) => {
            let d: &UnaryNode = h.get(a);
            fields.push(field("op", PrintVal::UnOp(d.op)));
            fields.push(field(
                "expr",
                PrintVal::Node(Box::new(expr_dump(doc, d.expr, next, depth + 1))),
            ));
            <UnaryNode as NodeKind>::NAME
        }
        ExprRef::Binary(h) => {
            let d: &BinaryNode = h.get(a);
            fields.push(field("op", PrintVal::Op(d.op)));
            fields.push(field(
                "lhs",
                PrintVal::Node(Box::new(expr_dump(doc, d.lhs, next, depth + 1))),
            ));
            fields.push(field(
                "rhs",
                PrintVal::Node(Box::new(expr_dump(doc, d.rhs, next, depth + 1))),
            ));
            <BinaryNode as NodeKind>::NAME
        }
        ExprRef::Assign(h) => {
            let d: &AssignNode = h.get(a);
            if let Some(o) = d.op {
                fields.push(field("op", PrintVal::Op(o)));
            }
            fields.push(field(
                "target",
                PrintVal::Node(Box::new(expr_dump(doc, d.target, next, depth + 1))),
            ));
            fields.push(field(
                "value",
                PrintVal::Node(Box::new(expr_dump(doc, d.value, next, depth + 1))),
            ));
            <AssignNode as NodeKind>::NAME
        }
        ExprRef::Lambda(h) => {
            let d: &LambdaNode = h.get(a);
            fields.push(field(
                "params",
                PrintVal::Nodes(
                    d.params
                        .iter()
                        .map(|p| param_dump(doc, *p, next, depth + 1))
                        .collect(),
                ),
            ));
            if let Some(r) = d.ret {
                fields.push(field(
                    "ret",
                    PrintVal::Node(Box::new(ty_dump(doc, r, next, depth + 1))),
                ));
            }
            fields.push(field(
                "body",
                PrintVal::Node(Box::new(expr_dump(doc, d.body, next, depth + 1))),
            ));
            <LambdaNode as NodeKind>::NAME
        }
        ExprRef::FStr(h) => {
            let d: &FStrNode = h.get(a);
            fields.push(field(
                "parts",
                PrintVal::FParts(
                    d.parts
                        .iter()
                        .map(|p| match p {
                            FPartAst::Lit(s) => PrintFPart::Lit(s.clone()),
                            FPartAst::Interpolation(interp) => PrintFPart::Interpolation(
                                interpolation_dump(doc, *interp, next, depth + 1),
                            ),
                        })
                        .collect(),
                ),
            ));
            <FStrNode as NodeKind>::NAME
        }
        ExprRef::Record(h) => {
            let d: &RecordLitNode = h.get(a);
            fields.push(field(
                "ty",
                PrintVal::Node(Box::new(ty_dump(doc, d.ty, next, depth + 1))),
            ));
            fields.push(field(
                "fields",
                PrintVal::RecordFields(
                    d.fields
                        .iter()
                        .map(|fi| PrintRecordField {
                            ident: fi
                                .field
                                .map(|f| doc.text(f.span).to_string())
                                .unwrap_or_default(),
                            span: (fi.key.span(a).lo, fi.key.span(a).hi),
                            key: expr_dump(doc, fi.key, next, depth + 1),
                            field: fi.field.map(|f| doc.text(f.span).to_string()),
                            colon: fi.colon,
                            node: expr_dump(doc, fi.value, next, depth + 1),
                        })
                        .collect(),
                ),
            ));
            <RecordLitNode as NodeKind>::NAME
        }
        ExprRef::Tuple(h) => {
            let d: &TupleNode = h.get(a);
            fields.push(field(
                "elems",
                PrintVal::Nodes(
                    d.elems
                        .iter()
                        .map(|e| expr_dump(doc, *e, next, depth + 1))
                        .collect(),
                ),
            ));
            <TupleNode as NodeKind>::NAME
        }
        ExprRef::ArrayLit(h) => {
            let d: &ArrayLitNode = h.get(a);
            fields.push(field(
                "elems",
                PrintVal::Nodes(
                    d.elems
                        .iter()
                        .map(|e| expr_dump(doc, *e, next, depth + 1))
                        .collect(),
                ),
            ));
            <ArrayLitNode as NodeKind>::NAME
        }
        ExprRef::ArrayRepeat(h) => {
            let d: &ArrayRepeatNode = h.get(a);
            fields.push(field(
                "value",
                PrintVal::Node(Box::new(expr_dump(doc, d.value, next, depth + 1))),
            ));
            fields.push(field(
                "count",
                PrintVal::Node(Box::new(expr_dump(doc, d.count, next, depth + 1))),
            ));
            <ArrayRepeatNode as NodeKind>::NAME
        }
        ExprRef::WhenExpr(h) => {
            let d: &WhenExprNode = h.get(a);
            fields.push(field(
                "scrut",
                PrintVal::Node(Box::new(expr_dump(doc, d.scrut, next, depth + 1))),
            ));
            fields.push(field(
                "arms",
                PrintVal::Nodes(
                    d.arms
                        .iter()
                        .map(|&x| arm_dump(doc, x, next, depth + 1))
                        .collect(),
                ),
            ));
            <WhenExprNode as NodeKind>::NAME
        }
        ExprRef::If(h) => {
            let d: &IfExprNode = h.get(a);
            fields.push(field(
                "cond",
                PrintVal::Node(Box::new(expr_dump(doc, d.cond, next, depth + 1))),
            ));
            fields.push(field(
                "then",
                PrintVal::Node(Box::new(block_dump(doc, d.then, next, depth + 1))),
            ));
            if let Some(e) = d.els {
                fields.push(field(
                    "els",
                    PrintVal::Node(Box::new(else_dump(doc, e, next, depth + 1))),
                ));
            }
            <IfExprNode as NodeKind>::NAME
        }
        ExprRef::Await(h) => {
            let d: &AwaitNode = h.get(a);
            fields.push(field(
                "expr",
                PrintVal::Node(Box::new(expr_dump(doc, d.expr, next, depth + 1))),
            ));
            <AwaitNode as NodeKind>::NAME
        }
        ExprRef::Assert(h) => {
            let d: &AssertNode = h.get(a);
            fields.push(field(
                "expr",
                PrintVal::Node(Box::new(expr_dump(doc, d.expr, next, depth + 1))),
            ));
            <AssertNode as NodeKind>::NAME
        }
        ExprRef::Typeid(h) => {
            let d: &TypeidNode = h.get(a);
            fields.push(field(
                "ty",
                PrintVal::Node(Box::new(ty_dump(doc, d.ty, next, depth + 1))),
            ));
            <TypeidNode as NodeKind>::NAME
        }
        ExprRef::Cast(h) => {
            let d: &CastNode = h.get(a);
            fields.push(field(
                "expr",
                PrintVal::Node(Box::new(expr_dump(doc, d.expr, next, depth + 1))),
            ));
            fields.push(field(
                "ty",
                PrintVal::Node(Box::new(ty_dump(doc, d.ty, next, depth + 1))),
            ));
            <CastNode as NodeKind>::NAME
        }
        ExprRef::Error(h) => return error_dump(doc, h, next, depth),
    };
    PrintNode {
        id,
        kind,
        span,
        fields,
    }
}

/// the whole tree from the root — the one mapping.
fn tree_of(doc: &Doc) -> PrintNode {
    let mut next = 0u32;
    item_dump(doc, ItemRef::Module(doc.ast().root()), &mut next, 0)
}

// ---- renderer 1: JSON (flattened tagged objects, no display strings) ----

fn json_escape(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// the JSON tag of an ITEM's visibility tier — the spelled keyword
/// (`export`, `export(pkg)`, `private`). The demo's `VisTag` union is
/// this exact vocabulary.
fn vis_tag(v: Vis) -> &'static str {
    match v {
        Vis::Pub => "export",
        Vis::Pkg => "export(pkg)",
        Vis::Self_ => "private",
    }
}

/// the JSON tag of a MEMBER's visibility dial — the member spelling
/// (`public`, `public(pkg)`); `None` is the unannotated default and
/// emits nothing
fn member_tag(v: Vis) -> &'static str {
    match v {
        Vis::Pub => "public",
        Vis::Pkg => "public(pkg)",
        Vis::Self_ => "private",
    }
}

fn node_json(n: &PrintNode, out: &mut String) {
    out.push_str(&format!("{{\"id\":{},\"kind\":", n.id));
    json_escape(n.kind, out);
    out.push_str(&format!(",\"span\":[{},{}]", n.span.0, n.span.1));
    for f in &n.fields {
        out.push(',');
        json_escape(f.label, out);
        out.push(':');
        val_json(&f.val, out);
    }
    out.push('}');
}

fn val_json(v: &PrintVal, out: &mut String) {
    match v {
        PrintVal::Node(n) => node_json(n, out),
        PrintVal::Nodes(ns) => {
            out.push('[');
            for (i, n) in ns.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                node_json(n, out);
            }
            out.push(']');
        }
        PrintVal::Idents(xs) => {
            out.push('[');
            for (i, x) in xs.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                json_escape(x, out);
            }
            out.push(']');
        }
        PrintVal::Members(ms) => {
            out.push('[');
            for (i, m) in ms.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push('{');
                json_escape("ident", out);
                out.push(':');
                json_escape(&m.ident, out);
                out.push('}');
            }
            out.push(']');
        }
        PrintVal::RecordFields(fs) => {
            out.push('[');
            for (i, f) in fs.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push('{');
                json_escape("ident", out);
                out.push(':');
                json_escape(&f.ident, out);
                out.push_str(&format!(",\"span\":[{},{}],", f.span.0, f.span.1));
                if let Some(field) = &f.field {
                    json_escape("field", out);
                    out.push(':');
                    json_escape(field, out);
                    out.push(',');
                }
                out.push_str(&format!("\"colon\":{},", f.colon));
                json_escape("key", out);
                out.push(':');
                node_json(&f.key, out);
                out.push_str(",\"node\":");
                node_json(&f.node, out);
                out.push('}');
            }
            out.push(']');
        }
        PrintVal::Bounds(ws) => {
            out.push('[');
            for (i, w) in ws.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push('{');
                json_escape("ident", out);
                out.push(':');
                json_escape(&w.ident, out);
                out.push_str(",\"ty\":");
                node_json(&w.ty, out);
                out.push('}');
            }
            out.push(']');
        }
        PrintVal::Segs(segs) => {
            out.push('[');
            for (i, s) in segs.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push('{');
                json_escape("name", out);
                out.push(':');
                json_escape(&s.name, out);
                out.push_str(&format!(",\"span\":[{},{}]", s.span.0, s.span.1));
                if !s.generics.is_empty() {
                    out.push_str(",\"generics\":[");
                    for (j, g) in s.generics.iter().enumerate() {
                        if j > 0 {
                            out.push(',');
                        }
                        node_json(g, out);
                    }
                    out.push(']');
                }
                out.push('}');
            }
            out.push(']');
        }
        PrintVal::FParts(ps) => {
            out.push('[');
            for (i, p) in ps.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                match p {
                    PrintFPart::Lit(s) => {
                        out.push_str("{\"kind\":\"FStrLit\",\"str\":");
                        json_escape(s, out);
                        out.push('}');
                    }
                    PrintFPart::Interpolation(n) => node_json(n, out),
                }
            }
            out.push(']');
        }
        PrintVal::Str(s) => json_escape(s, out),
        PrintVal::Span(lo, hi) => out.push_str(&format!("[{lo},{hi}]")),
        PrintVal::Flag(b) => out.push_str(if *b { "true" } else { "false" }),
        PrintVal::Vis(v) => out.push_str(&format!("\"{}\"", vis_tag(*v))),
        PrintVal::OptVis(v) => match v {
            Some(v) => out.push_str(&format!("\"{}\"", member_tag(*v))),
            None => out.push_str("null"),
        },
        PrintVal::Op(op) => out.push_str(&format!("\"{:?}\"", op)),
        PrintVal::UnOp(op) => out.push_str(&format!("\"{:?}\"", op)),
    }
}

/// The demo tree: `{"id":..,"kind":..,"span":[lo,hi],<label>:<val>,...}`.
fn render_json(root: &PrintNode) -> String {
    let mut out = String::new();
    node_json(root, &mut out);
    out
}

// ---- renderer 2: text (CLI `rut dump`) ----

/// an ITEM's visibility tier, spelled — the text renderer's word
fn vis_str(v: Vis) -> &'static str {
    match v {
        Vis::Pub => "export",
        Vis::Pkg => "export(pkg)",
        // the unannotated default
        Vis::Self_ => "private",
    }
}

/// a MEMBER's visibility dial, spelled — the text renderer's word
fn member_str(v: Vis) -> &'static str {
    match v {
        Vis::Pub => "public",
        Vis::Pkg => "public(pkg)",
        Vis::Self_ => "private",
    }
}

fn binop_str(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Mod => "%",
        BinOp::Eq => "==",
        BinOp::Ne => "!=",
        BinOp::Lt => "<",
        BinOp::Gt => ">",
        BinOp::Le => "<=",
        BinOp::Ge => ">=",
        BinOp::And => "&&",
        BinOp::Or => "||",
        BinOp::BitAnd => "&",
        BinOp::BitOr => "|",
        BinOp::BitXor => "^",
        BinOp::Shl => "<<",
        BinOp::Shr => ">>",
    }
}

fn unop_str(op: UnOp) -> &'static str {
    match op {
        UnOp::Neg => "-",
        UnOp::Not => "!",
    }
}

fn ind(n: usize) -> String {
    "  ".repeat(n)
}

fn header(n: &PrintNode, src: &str) -> String {
    // collapsed-row label: prefer the `name` field; literals slice the source
    let name = n
        .fields
        .iter()
        .find(|f| f.label == "name")
        .and_then(|f| match &f.val {
            PrintVal::Str(s) => Some(s.clone()),
            _ => None,
        });
    let name = name.unwrap_or_else(|| {
        if n.kind == <LitNode as NodeKind>::NAME {
            src.get(n.span.0 as usize..n.span.1 as usize)
                .unwrap_or("")
                .to_string()
        } else {
            String::new()
        }
    });
    if name.is_empty() {
        format!("@{} {} [{},{})", n.id, n.kind, n.span.0, n.span.1)
    } else {
        format!("@{} {} {} [{},{})", n.id, n.kind, name, n.span.0, n.span.1)
    }
}

fn node_text(n: &PrintNode, d: usize, src: &str, out: &mut String) {
    out.push_str(&format!("{}{}\n", ind(d), header(n, src)));
    for f in &n.fields {
        val_text(f.label, &f.val, d + 1, src, out);
    }
}

fn val_text(label: &str, v: &PrintVal, d: usize, src: &str, out: &mut String) {
    let i = ind(d);
    match v {
        PrintVal::Node(n) => {
            out.push_str(&format!("{i}{label}:\n"));
            node_text(n, d + 1, src, out);
        }
        PrintVal::Nodes(ns) => {
            out.push_str(&format!("{i}{label}:\n"));
            for n in ns {
                node_text(n, d + 1, src, out);
            }
        }
        PrintVal::Idents(xs) => {
            out.push_str(&format!("{i}{label}:\n"));
            for x in xs {
                out.push_str(&format!("{}- {x}\n", ind(d + 1)));
            }
        }
        PrintVal::Members(ms) => {
            out.push_str(&format!("{i}{label}:\n"));
            for m in ms {
                out.push_str(&format!("{}- {}\n", ind(d + 1), m.ident));
            }
        }
        PrintVal::RecordFields(fs) => {
            out.push_str(&format!("{i}{label}:\n"));
            for f in fs {
                if let Some(field) = &f.field {
                    out.push_str(&format!("{}- {field}:\n", ind(d + 1)));
                } else {
                    out.push_str(&format!("{}- key:\n", ind(d + 1)));
                    node_text(&f.key, d + 2, src, out);
                }
                node_text(&f.node, d + 2, src, out);
            }
        }
        PrintVal::Bounds(ws) => {
            out.push_str(&format!("{i}{label}:\n"));
            for w in ws {
                out.push_str(&format!("{}- {} requires\n", ind(d + 1), w.ident));
                node_text(&w.ty, d + 2, src, out);
            }
        }
        PrintVal::Segs(segs) => {
            out.push_str(&format!("{i}{label}:\n"));
            for s in segs {
                if s.generics.is_empty() {
                    out.push_str(&format!("{}- {}\n", ind(d + 1), s.name));
                } else {
                    out.push_str(&format!(
                        "{}- {}<{} generics>\n",
                        ind(d + 1),
                        s.name,
                        s.generics.len()
                    ));
                    for g in &s.generics {
                        node_text(g, d + 2, src, out);
                    }
                }
            }
        }
        PrintVal::FParts(ps) => {
            out.push_str(&format!("{i}{label}:\n"));
            for p in ps {
                match p {
                    PrintFPart::Lit(s) => out.push_str(&format!("{}- {s:?}\n", ind(d + 1))),
                    PrintFPart::Interpolation(n) => node_text(n, d + 1, src, out),
                }
            }
        }
        PrintVal::Str(s) => out.push_str(&format!("{i}{label}: {s}\n")),
        PrintVal::Span(lo, hi) => out.push_str(&format!("{i}{label}: [{lo},{hi})\n")),
        PrintVal::Flag(b) => out.push_str(&format!("{i}{label}: {b}\n")),
        PrintVal::Vis(v) => out.push_str(&format!("{i}{label}: {}\n", vis_str(*v))),
        PrintVal::OptVis(v) => {
            if let Some(v) = v {
                out.push_str(&format!("{i}{label}: {}\n", member_str(*v)))
            }
        }
        PrintVal::Op(op) => out.push_str(&format!("{i}{label}: {}\n", binop_str(*op))),
        PrintVal::UnOp(op) => out.push_str(&format!("{i}{label}: {}\n", unop_str(*op))),
    }
}

/// CLI text style — same tree, labeled. Spans on every node header;
/// `Lit` values are sliced from the source.
fn render_text(root: &PrintNode, src: &str) -> String {
    let mut out = String::new();
    node_text(root, 0, src, &mut out);
    out
}

// ---- the printer's face: the named doors over the one mapping ----

/// The tree renderer — stateless; the doors are associated functions.
/// `tree`/`subtree` map, `json`/`text` render; `json_of`/`text_of`
/// are the conveniences (one call, no juggling the pair).
pub struct AstPrinter;

impl AstPrinter {
    /// the whole tree from the root — the one mapping (the demo wire's
    /// source; the ids are this single walk's DFS order)
    pub fn tree(doc: &Doc) -> PrintNode {
        tree_of(doc)
    }

    /// any node's window — the same mapping from an arbitrary address
    /// (serves `node_at` debugging and per-window comparisons in the
    /// edit≡cold property tests). A stale address prints the explicit
    /// `dead` leaf row.
    pub fn subtree(doc: &Doc, h: AnyHandle) -> PrintNode {
        let mut next = 0u32;
        print_node_of(doc, h, &mut next, 0)
    }

    /// the flattened tagged objects the demo's tree UI consumes —
    /// FROZEN bytes
    pub fn json(t: &PrintNode) -> String {
        render_json(t)
    }

    /// the CLI's labeled text style (spans on every header; `Lit`
    /// values sliced from the source)
    pub fn text(t: &PrintNode, src: &str) -> String {
        render_text(t, src)
    }

    /// tree → json in one call
    pub fn json_of(doc: &Doc) -> String {
        Self::json(&Self::tree(doc))
    }

    /// tree → text in one call
    pub fn text_of(doc: &Doc) -> String {
        Self::text(&Self::tree(doc), doc.text(doc.span()))
    }
}

/// the dead hole — an address whose slot holds no node (or whose kind
/// id is bogus). Explicit, debuggable, never a panic, never a
/// wrong-arena read.
fn dead_node(next: &mut u32) -> PrintNode {
    PrintNode {
        id: take_id(next),
        kind: "dead",
        span: (0, 0),
        fields: Vec::new(),
    }
}

/// one enum member row — the tree index treats members as real nodes
/// (they own spans), though the whole-tree mapping renders them as
/// ident strings inside `Enum`. Reachable only through `subtree`.
fn enum_member_print(doc: &Doc, h: Handle<EnumMemberNode>, next: &mut u32) -> PrintNode {
    let a = doc.ast();
    let d = h.get(a);
    let fields = vec![field(
        "name",
        PrintVal::Str(doc.text(d.name.span).to_string()),
    )];
    PrintNode {
        id: take_id(next),
        kind: <EnumMemberNode as NodeKind>::NAME,
        span: (d.span.lo, d.span.hi),
        fields,
    }
}

/// the `AnyHandle` dispatch — the kind check picks the mapping arm
/// (never a handle into the wrong arena); a dead slot falls to the
/// `dead` row.
fn print_node_of(doc: &Doc, h: AnyHandle, next: &mut u32, depth: u32) -> PrintNode {
    let a = doc.ast();
    let Some(span) = span_of_any(a, h) else {
        return dead_node(next);
    };
    if depth >= MAX_DEPTH {
        return truncated_node((span.lo, span.hi), next);
    }
    // items
    if let Some(x) = h.downcast::<ModuleNode>() {
        return item_dump(doc, ItemRef::Module(x), next, depth);
    }
    if let Some(x) = h.downcast::<ImportNode>() {
        return item_dump(doc, ItemRef::Import(x), next, depth);
    }
    if let Some(x) = h.downcast::<AliasNode>() {
        return item_dump(doc, ItemRef::Alias(x), next, depth);
    }
    if let Some(x) = h.downcast::<ModuleConstNode>() {
        return item_dump(doc, ItemRef::ModuleConst(x), next, depth);
    }
    if let Some(x) = h.downcast::<EnumNode>() {
        return item_dump(doc, ItemRef::Enum(x), next, depth);
    }
    if let Some(x) = h.downcast::<StructNode>() {
        return item_dump(doc, ItemRef::Struct(x), next, depth);
    }
    if let Some(x) = h.downcast::<InterfaceNode>() {
        return item_dump(doc, ItemRef::Interface(x), next, depth);
    }
    if let Some(x) = h.downcast::<FnNode>() {
        return item_dump(doc, ItemRef::Fn(x), next, depth);
    }
    if let Some(x) = h.downcast::<PrimitiveNode>() {
        return item_dump(doc, ItemRef::Primitive(x), next, depth);
    }
    if let Some(x) = h.downcast::<ErrorNode>() {
        return error_dump(doc, x, next, depth);
    }
    // members
    if let Some(x) = h.downcast::<FieldDeclNode>() {
        return field_decl_dump(doc, x, next, depth);
    }
    if let Some(x) = h.downcast::<MethodDeclNode>() {
        return method_decl_dump(doc, x, next, depth);
    }
    if let Some(x) = h.downcast::<EnumMemberNode>() {
        return enum_member_print(doc, x, next);
    }
    if let Some(x) = h.downcast::<ParamNode>() {
        return param_dump(doc, ParamRef::Param(x), next, depth);
    }
    if let Some(x) = h.downcast::<SelfParamNode>() {
        return param_dump(doc, ParamRef::SelfParam(x), next, depth);
    }
    // statements
    if let Some(x) = h.downcast::<LetStmtNode>() {
        return stmt_dump(doc, StmtRef::Let(x), next, depth);
    }
    if let Some(x) = h.downcast::<IfNode>() {
        return stmt_dump(doc, StmtRef::If(x), next, depth);
    }
    if let Some(x) = h.downcast::<WhileNode>() {
        return stmt_dump(doc, StmtRef::While(x), next, depth);
    }
    if let Some(x) = h.downcast::<ForOfNode>() {
        return stmt_dump(doc, StmtRef::ForOf(x), next, depth);
    }
    if let Some(x) = h.downcast::<ForCNode>() {
        return stmt_dump(doc, StmtRef::ForC(x), next, depth);
    }
    if let Some(x) = h.downcast::<ReturnNode>() {
        return stmt_dump(doc, StmtRef::Return(x), next, depth);
    }
    if let Some(x) = h.downcast::<BreakNode>() {
        return stmt_dump(doc, StmtRef::Break(x), next, depth);
    }
    if let Some(x) = h.downcast::<ContinueNode>() {
        return stmt_dump(doc, StmtRef::Continue(x), next, depth);
    }
    if let Some(x) = h.downcast::<WhenStmtNode>() {
        return stmt_dump(doc, StmtRef::When(x), next, depth);
    }
    // expressions
    if let Some(x) = h.downcast::<BlockNode>() {
        return block_dump(doc, x, next, depth);
    }
    if let Some(x) = h.downcast::<LitNode>() {
        return expr_dump(doc, ExprRef::Lit(x), next, depth);
    }
    if let Some(x) = h.downcast::<PathNode>() {
        return expr_dump(doc, ExprRef::Path(x), next, depth);
    }
    if let Some(x) = h.downcast::<CallNode>() {
        return expr_dump(doc, ExprRef::Call(x), next, depth);
    }
    if let Some(x) = h.downcast::<MethodNode>() {
        return expr_dump(doc, ExprRef::Method(x), next, depth);
    }
    if let Some(x) = h.downcast::<FieldNode>() {
        return expr_dump(doc, ExprRef::Field(x), next, depth);
    }
    if let Some(x) = h.downcast::<IndexNode>() {
        return expr_dump(doc, ExprRef::Index(x), next, depth);
    }
    if let Some(x) = h.downcast::<UnaryNode>() {
        return expr_dump(doc, ExprRef::Unary(x), next, depth);
    }
    if let Some(x) = h.downcast::<BinaryNode>() {
        return expr_dump(doc, ExprRef::Binary(x), next, depth);
    }
    if let Some(x) = h.downcast::<AssignNode>() {
        return expr_dump(doc, ExprRef::Assign(x), next, depth);
    }
    if let Some(x) = h.downcast::<LambdaNode>() {
        return expr_dump(doc, ExprRef::Lambda(x), next, depth);
    }
    if let Some(x) = h.downcast::<FStrNode>() {
        return expr_dump(doc, ExprRef::FStr(x), next, depth);
    }
    if let Some(x) = h.downcast::<InterpolationExpr>() {
        return interpolation_dump(doc, x, next, depth);
    }
    if let Some(x) = h.downcast::<RecordLitNode>() {
        return expr_dump(doc, ExprRef::Record(x), next, depth);
    }
    if let Some(x) = h.downcast::<TupleNode>() {
        return expr_dump(doc, ExprRef::Tuple(x), next, depth);
    }
    if let Some(x) = h.downcast::<ArrayLitNode>() {
        return expr_dump(doc, ExprRef::ArrayLit(x), next, depth);
    }
    if let Some(x) = h.downcast::<ArrayRepeatNode>() {
        return expr_dump(doc, ExprRef::ArrayRepeat(x), next, depth);
    }
    if let Some(x) = h.downcast::<WhenExprNode>() {
        return expr_dump(doc, ExprRef::WhenExpr(x), next, depth);
    }
    if let Some(x) = h.downcast::<IfExprNode>() {
        return expr_dump(doc, ExprRef::If(x), next, depth);
    }
    if let Some(x) = h.downcast::<AwaitNode>() {
        return expr_dump(doc, ExprRef::Await(x), next, depth);
    }
    if let Some(x) = h.downcast::<AssertNode>() {
        return expr_dump(doc, ExprRef::Assert(x), next, depth);
    }
    if let Some(x) = h.downcast::<AsyncBlockNode>() {
        return expr_dump(doc, ExprRef::AsyncBlock(x), next, depth);
    }
    if let Some(x) = h.downcast::<TypeidNode>() {
        return expr_dump(doc, ExprRef::Typeid(x), next, depth);
    }
    if let Some(x) = h.downcast::<CastNode>() {
        return expr_dump(doc, ExprRef::Cast(x), next, depth);
    }
    // types
    if let Some(x) = h.downcast::<TyPathNode>() {
        return ty_dump(doc, TyRef::Path(x), next, depth);
    }
    if let Some(x) = h.downcast::<TyFnNode>() {
        return ty_dump(doc, TyRef::Fn(x), next, depth);
    }
    if let Some(x) = h.downcast::<TyOptNode>() {
        return ty_dump(doc, TyRef::Opt(x), next, depth);
    }
    if let Some(x) = h.downcast::<TyArrayNode>() {
        return ty_dump(doc, TyRef::Array(x), next, depth);
    }
    if let Some(x) = h.downcast::<TyTupleNode>() {
        return ty_dump(doc, TyRef::Tuple(x), next, depth);
    }
    if let Some(x) = h.downcast::<TyUnionNode>() {
        return ty_dump(doc, TyRef::Union(x), next, depth);
    }
    // patterns
    if let Some(x) = h.downcast::<PatLitNode>() {
        return pat_dump(doc, PatRef::Lit(x), next, depth);
    }
    if let Some(x) = h.downcast::<PatPathNode>() {
        return pat_dump(doc, PatRef::Path(x), next, depth);
    }
    if let Some(x) = h.downcast::<PatWildNode>() {
        return pat_dump(doc, PatRef::Wild(x), next, depth);
    }
    if let Some(x) = h.downcast::<PatElseNode>() {
        return pat_dump(doc, PatRef::Else(x), next, depth);
    }
    // arms
    if let Some(x) = h.downcast::<WhenArmNode>() {
        return arm_dump(doc, x, next, depth);
    }
    // the inventory covers every stamped id — unreachable in practice
    dead_node(next)
}
