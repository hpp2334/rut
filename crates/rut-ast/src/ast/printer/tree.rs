//! The one mapping — `impl AstPrinter` over the printed tree
//! records: the DFS walk that turns every slot and node into
//! `PrintNode`s (the per-kind dump methods) and `tree_of`, the whole
//! tree from the root.

use super::{
    AstPrinter, PrintBound, PrintFPart, PrintField, PrintMember, PrintNode, PrintRecordField,
    PrintSeg, PrintVal,
};
use crate::ast::error::ErrorNode;
use crate::ast::expr::ExprRef;
use crate::ast::handle::{Handle, NodeKind};
use crate::ast::item::{AliasNode, ImportNode, Linkage, PrimitiveNode};
use crate::ast::item::{
    EnumNode, FieldDeclNode, FieldRef, FnNode, InterfaceNode, ItemRef, MemberRef, MethodDeclNode,
    MethodRef, ModuleConstNode, ModuleNode, ParamNode, ParamRef, SelfParamNode, StructNode, Vis,
};
use crate::ast::pat::{PatElseNode, PatRef, PatWildNode};
use crate::ast::stmt::{
    BreakNode, ContinueNode, ElseBranch, ForCNode, ForOfNode, IfNode, LetStmtNode, ReturnNode,
    StmtRef, WhenStmtNode, WhileNode,
};
use crate::ast::ty::TyRef;
use crate::{
    ArrayLitNode, ArrayRepeatNode, AssertNode, AssignNode, AsyncBlockNode, AwaitNode, BinaryNode,
    BlockNode, CallNode, CastNode, Doc, FPartAst, FStrNode, FieldNode, IfExprNode, IndexNode,
    InterpolationExpr, LambdaNode, LitNode, MethodNode, Name, PatLitNode, PatPathNode, PathNode,
    PathSeg, RecordLitNode, TupleNode, TyArrayNode, TyFnNode, TyOptNode, TyPathNode, TyTupleNode,
    TyUnionNode, TypeidNode, UnaryNode, WhenArmNode, WhenExprNode,
};

// ---- the single mapping ----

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

impl AstPrinter {
    fn segs_dump(&mut self, doc: &Doc, segs: &[PathSeg]) -> Vec<PrintSeg> {
        segs.iter()
            .map(|s| PrintSeg {
                name: doc.text(s.name.span).to_string(),
                span: (s.name.span.lo, s.name.span.hi),
                generics: s.generics.iter().map(|&g| self.ty_dump(doc, g)).collect(),
            })
            .collect()
    }

    fn bounds_dump(&mut self, doc: &Doc, bounds: &[(Name, TyRef)]) -> PrintVal {
        PrintVal::Bounds(
            bounds
                .iter()
                .map(|(n, t)| PrintBound {
                    ident: doc.text(n.span).to_string(),
                    ty: self.ty_dump(doc, *t),
                })
                .collect(),
        )
    }

    /// the head's `impl` clause — type rows in source order
    fn impls_dump(&mut self, doc: &Doc, impls: &[TyRef]) -> PrintVal {
        PrintVal::Nodes(impls.iter().map(|&t| self.ty_dump(doc, t)).collect())
    }

    fn error_dump(&mut self, doc: &Doc, h: Handle<ErrorNode>) -> PrintNode {
        let a = doc.ast();
        let e = h.get(a);
        let span = (e.span.lo, e.span.hi);
        let mut fields = Vec::new();
        for d in &e.diags {
            fields.push(field("diag", PrintVal::Str(d.message.clone())));
        }
        PrintNode {
            id: self.take_id(),
            kind: <ErrorNode as NodeKind>::NAME,
            span,
            fields,
        }
    }

    fn take_id(&mut self) -> u32 {
        let id = self.next;
        self.next += 1;
        id
    }

    fn item_dump(&mut self, doc: &Doc, r: ItemRef) -> PrintNode {
        let a = doc.ast();
        let span = (r.span(a).lo, r.span(a).hi);
        let id = self.take_id();
        let mut fields: Vec<PrintField> = Vec::new();
        let kind: &'static str = match r {
            ItemRef::Module(h) => {
                self.module_fields(doc, h.get(a), &mut fields);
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
                    PrintVal::Node(Box::new(self.ty_dump(doc, d.target))),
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
                    fields.push(field("ty", PrintVal::Node(Box::new(self.ty_dump(doc, t)))));
                }
                fields.push(field(
                    "init",
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.init))),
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
                self.decl_fields(
                    doc,
                    &mut fields,
                    (d.body_span.lo, d.body_span.hi),
                    d.vis(),
                    d.name,
                    &d.generics,
                    &d.fields,
                    &d.methods,
                );
                if !matches!(d.linkage(), Linkage::Plain) {
                    fields.push(field(
                        "linkage",
                        PrintVal::Str(linkage_text(d.linkage()).to_string()),
                    ));
                }
                if !d.requires.is_empty() {
                    fields.push(field("bounds", self.bounds_dump(doc, &d.requires)));
                }
                if !d.impls.is_empty() {
                    fields.push(field("impls", self.impls_dump(doc, &d.impls)));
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
                            .map(|m| self.method_dump(doc, *m))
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
                    PrintVal::Nodes(f.params.iter().map(|p| self.param_dump(doc, *p)).collect()),
                ));
                if let Some(r) = f.ret {
                    fields.push(field("ret", PrintVal::Node(Box::new(self.ty_dump(doc, r)))));
                }
                if !f.bounds.is_empty() {
                    fields.push(field("bounds", self.bounds_dump(doc, &f.bounds)));
                }
                if let Some(b) = f.body {
                    fields.push(field(
                        "body",
                        PrintVal::Node(Box::new(self.block_dump(doc, b))),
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
                            .map(|m| self.method_dump(doc, *m))
                            .collect(),
                    ),
                ));
                <PrimitiveNode as NodeKind>::NAME
            }
            ItemRef::Error(h) => return self.error_dump(doc, h),
        };
        PrintNode {
            id,
            kind,
            span,
            fields,
        }
    }

    fn module_fields(&mut self, doc: &Doc, d: &ModuleNode, fields: &mut Vec<PrintField>) {
        fields.push(field(
            "items",
            PrintVal::Nodes(d.items.iter().map(|&i| self.item_dump(doc, i)).collect()),
        ));
    }

    #[allow(clippy::too_many_arguments)]
    fn decl_fields(
        &mut self,
        doc: &Doc,
        fields: &mut Vec<PrintField>,
        body: (u32, u32),
        vis: Vis,
        name: Name,
        generics: &[Name],
        fs: &[FieldRef],
        methods: &[MethodRef],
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
            PrintVal::Nodes(fs.iter().map(|f| self.field_dump(doc, *f)).collect()),
        ));
        fields.push(field(
            "methods",
            PrintVal::Nodes(methods.iter().map(|m| self.method_dump(doc, *m)).collect()),
        ));
    }

    fn field_dump(&mut self, doc: &Doc, r: FieldRef) -> PrintNode {
        match r {
            FieldRef::Field(h) => self.field_decl_dump(doc, h),
            FieldRef::Error(h) => self.error_dump(doc, h),
        }
    }

    fn field_decl_dump(&mut self, doc: &Doc, h: Handle<FieldDeclNode>) -> PrintNode {
        let a = doc.ast();
        let d = h.get(a);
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
            PrintVal::Node(Box::new(self.ty_dump(doc, d.ty))),
        ));
        if let Some(i) = d.init {
            fields.push(field(
                "init",
                PrintVal::Node(Box::new(self.expr_dump(doc, i))),
            ));
        }
        PrintNode {
            id: self.take_id(),
            kind: <FieldDeclNode as NodeKind>::NAME,
            span: (d.span.lo, d.span.hi),
            fields,
        }
    }

    fn method_dump(&mut self, doc: &Doc, r: MethodRef) -> PrintNode {
        match r {
            MethodRef::Method(h) => self.method_decl_dump(doc, h),
            MethodRef::Error(h) => self.error_dump(doc, h),
        }
    }

    fn method_decl_dump(&mut self, doc: &Doc, h: Handle<MethodDeclNode>) -> PrintNode {
        let a = doc.ast();
        let d = h.get(a);
        let mut fields = Vec::new();
        if let Some(v) = d.vis() {
            fields.push(field("vis", PrintVal::OptVis(Some(v))));
        }
        if d.is_async() {
            fields.push(field("async", PrintVal::Flag(true)));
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
            PrintVal::Nodes(d.params.iter().map(|p| self.param_dump(doc, *p)).collect()),
        ));
        if let Some(r) = d.ret {
            fields.push(field("ret", PrintVal::Node(Box::new(self.ty_dump(doc, r)))));
        }
        if !d.bounds.is_empty() {
            fields.push(field("bounds", self.bounds_dump(doc, &d.bounds)));
        }
        if let Some(b) = d.body {
            fields.push(field(
                "body",
                PrintVal::Node(Box::new(self.block_dump(doc, b))),
            ));
        }
        PrintNode {
            id: self.take_id(),
            kind: <MethodDeclNode as NodeKind>::NAME,
            span: (d.span.lo, d.span.hi),
            fields,
        }
    }

    fn param_dump(&mut self, doc: &Doc, r: ParamRef) -> PrintNode {
        let a = doc.ast();
        match r {
            ParamRef::Param(h) => {
                let d: &ParamNode = h.get(a);
                let mut fields = Vec::new();
                fields.push(field(
                    "name",
                    PrintVal::Str(doc.text(d.name.span).to_string()),
                ));
                if let Some(t) = d.ty {
                    fields.push(field("ty", PrintVal::Node(Box::new(self.ty_dump(doc, t)))));
                }
                PrintNode {
                    id: self.take_id(),
                    kind: <ParamNode as NodeKind>::NAME,
                    span: (d.span.lo, d.span.hi),
                    fields,
                }
            }
            ParamRef::SelfParam(h) => {
                let d: &SelfParamNode = h.get(a);
                let fields = Vec::new();
                PrintNode {
                    id: self.take_id(),
                    kind: <SelfParamNode as NodeKind>::NAME,
                    span: (d.span.lo, d.span.hi),
                    fields,
                }
            }
            ParamRef::Error(h) => self.error_dump(doc, h),
        }
    }

    fn block_dump(&mut self, doc: &Doc, h: Handle<BlockNode>) -> PrintNode {
        let a = doc.ast();
        let d = h.get(a);
        let mut fields = Vec::new();
        fields.push(field(
            "stmts",
            PrintVal::Nodes(d.stmts.iter().map(|s| self.stmt_dump(doc, *s)).collect()),
        ));
        if let Some(t) = d.tail {
            fields.push(field(
                "tail",
                PrintVal::Node(Box::new(self.expr_dump(doc, t))),
            ));
        }
        PrintNode {
            id: self.take_id(),
            kind: <BlockNode as NodeKind>::NAME,
            span: (d.span.lo, d.span.hi),
            fields,
        }
    }

    fn stmt_dump(&mut self, doc: &Doc, r: StmtRef) -> PrintNode {
        let a = doc.ast();
        let span = (r.span(a).lo, r.span(a).hi);
        let id = self.take_id();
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
                    fields.push(field("ty", PrintVal::Node(Box::new(self.ty_dump(doc, t)))));
                }
                fields.push(field(
                    "init",
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.init))),
                ));
                <LetStmtNode as NodeKind>::NAME
            }
            StmtRef::If(h) => {
                let d: &IfNode = h.get(a);
                fields.push(field(
                    "cond",
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.cond))),
                ));
                fields.push(field(
                    "then",
                    PrintVal::Node(Box::new(self.block_dump(doc, d.then))),
                ));
                if let Some(e) = d.els {
                    fields.push(field(
                        "els",
                        PrintVal::Node(Box::new(self.else_dump(doc, e))),
                    ));
                }
                <IfNode as NodeKind>::NAME
            }
            StmtRef::While(h) => {
                let d: &WhileNode = h.get(a);
                fields.push(field(
                    "cond",
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.cond))),
                ));
                fields.push(field(
                    "body",
                    PrintVal::Node(Box::new(self.block_dump(doc, d.body))),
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
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.iter))),
                ));
                fields.push(field(
                    "body",
                    PrintVal::Node(Box::new(self.block_dump(doc, d.body))),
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
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.init))),
                ));
                fields.push(field(
                    "cond",
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.cond))),
                ));
                fields.push(field(
                    "update",
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.update))),
                ));
                fields.push(field(
                    "body",
                    PrintVal::Node(Box::new(self.block_dump(doc, d.body))),
                ));
                <ForCNode as NodeKind>::NAME
            }
            StmtRef::Return(h) => {
                let d: &ReturnNode = h.get(a);
                if let Some(v) = d.value {
                    fields.push(field(
                        "value",
                        PrintVal::Node(Box::new(self.expr_dump(doc, v))),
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
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.scrut))),
                ));
                fields.push(field(
                    "arms",
                    PrintVal::Nodes(d.arms.iter().map(|&x| self.arm_dump(doc, x)).collect()),
                ));
                <WhenStmtNode as NodeKind>::NAME
            }
            StmtRef::Expr(e) => {
                fields.push(field(
                    "expr",
                    PrintVal::Node(Box::new(self.expr_dump(doc, e))),
                ));
                "ExprStmt"
            }
            StmtRef::Error(h) => return self.error_dump(doc, h),
        };
        PrintNode {
            id,
            kind,
            span,
            fields,
        }
    }

    fn else_dump(&mut self, doc: &Doc, e: ElseBranch) -> PrintNode {
        match e {
            ElseBranch::If(h) => self.stmt_dump(doc, StmtRef::If(h)),
            ElseBranch::Block(h) => self.block_dump(doc, h),
        }
    }

    fn arm_dump(&mut self, doc: &Doc, h: Handle<WhenArmNode>) -> PrintNode {
        let a = doc.ast();
        let d = h.get(a);
        let fields = vec![
            field(
                "pats",
                PrintVal::Nodes(d.pats.iter().map(|p| self.pat_dump(doc, *p)).collect()),
            ),
            field(
                "body",
                PrintVal::Node(Box::new(self.expr_dump(doc, d.body))),
            ),
        ];
        PrintNode {
            id: self.take_id(),
            kind: <WhenArmNode as NodeKind>::NAME,
            span: (d.span.lo, d.span.hi),
            fields,
        }
    }

    fn pat_dump(&mut self, doc: &Doc, r: PatRef) -> PrintNode {
        let a = doc.ast();
        let span = (r.span(a).lo, r.span(a).hi);
        let id = self.take_id();
        let mut fields: Vec<PrintField> = Vec::new();
        let kind: &'static str = match r {
            PatRef::Lit(h) => {
                let d: &PatLitNode = h.get(a);
                fields.push(field(
                    "expr",
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.expr))),
                ));
                <PatLitNode as NodeKind>::NAME
            }
            PatRef::Path(h) => {
                let d: &PatPathNode = h.get(a);
                fields.push(field("segs", PrintVal::Segs(self.segs_dump(doc, &d.segs))));
                <PatPathNode as NodeKind>::NAME
            }
            PatRef::Wild(_) => <PatWildNode as NodeKind>::NAME,
            PatRef::Else(_) => <PatElseNode as NodeKind>::NAME,
            PatRef::Error(h) => return self.error_dump(doc, h),
        };
        PrintNode {
            id,
            kind,
            span,
            fields,
        }
    }

    fn ty_dump(&mut self, doc: &Doc, r: TyRef) -> PrintNode {
        let a = doc.ast();
        let span = (r.span(a).lo, r.span(a).hi);
        let id = self.take_id();
        let mut fields: Vec<PrintField> = Vec::new();
        let kind: &'static str = match r {
            TyRef::Path(h) => {
                let d: &TyPathNode = h.get(a);
                fields.push(field("segs", PrintVal::Segs(self.segs_dump(doc, &d.segs))));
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
                    PrintVal::Nodes(d.params.iter().map(|p| self.ty_dump(doc, *p)).collect()),
                ));
                // an omitted return is STRUCTURE (`ret: None`); the wire is
                // FROZEN, so the row is the one the parse synthesized
                // before — a `TyPath` at the fn-type's own span (the
                // degenerate nil seg shared it by construction) with one
                // segment spelled `nil`
                let ret = match d.ret {
                    Some(t) => self.ty_dump(doc, t),
                    None => {
                        let id = self.take_id();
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
                    PrintVal::Node(Box::new(self.ty_dump(doc, d.inner))),
                ));
                <TyOptNode as NodeKind>::NAME
            }
            TyRef::Array(h) => {
                let d: &TyArrayNode = h.get(a);
                fields.push(field(
                    "elem",
                    PrintVal::Node(Box::new(self.ty_dump(doc, d.elem))),
                ));
                <TyArrayNode as NodeKind>::NAME
            }
            TyRef::Tuple(h) => {
                let d: &TyTupleNode = h.get(a);
                fields.push(field(
                    "elems",
                    PrintVal::Nodes(d.elems.iter().map(|e| self.ty_dump(doc, *e)).collect()),
                ));
                <TyTupleNode as NodeKind>::NAME
            }
            TyRef::Union(h) => {
                let d: &TyUnionNode = h.get(a);
                fields.push(field(
                    "elems",
                    PrintVal::Nodes(d.elems.iter().map(|e| self.ty_dump(doc, *e)).collect()),
                ));
                <TyUnionNode as NodeKind>::NAME
            }
            TyRef::Error(h) => return self.error_dump(doc, h),
        };
        PrintNode {
            id,
            kind,
            span,
            fields,
        }
    }

    fn interpolation_dump(&mut self, doc: &Doc, h: Handle<InterpolationExpr>) -> PrintNode {
        let a = doc.ast();
        let d = h.get(a);
        let span = (d.span.lo, d.span.hi);
        let id = self.take_id();
        let target = match d.target {
            crate::InterpolationRef::Path(p) => self.expr_dump(doc, ExprRef::Path(p)),
            crate::InterpolationRef::Self_(s) => self.expr_dump(doc, ExprRef::Self_(s)),
            crate::InterpolationRef::Error(e) => self.error_dump(doc, e),
        };
        PrintNode {
            id,
            kind: <InterpolationExpr as NodeKind>::NAME,
            span,
            fields: vec![field("target", PrintVal::Node(Box::new(target)))],
        }
    }

    fn expr_dump(&mut self, doc: &Doc, r: ExprRef) -> PrintNode {
        let a = doc.ast();
        let span = (r.span(a).lo, r.span(a).hi);
        let id = self.take_id();
        let mut fields: Vec<PrintField> = Vec::new();
        let kind: &'static str = match r {
            ExprRef::Block(h) => return self.block_dump(doc, h),
            ExprRef::AsyncBlock(h) => {
                let d: &AsyncBlockNode = h.get(a);
                fields.push(field(
                    "body",
                    PrintVal::Node(Box::new(self.block_dump(doc, d.body))),
                ));
                <AsyncBlockNode as NodeKind>::NAME
            }
            ExprRef::Lit(h) => {
                let _d: &LitNode = h.get(a);
                "Lit" // value derived: src[lo..hi]
            }
            ExprRef::Path(h) => {
                let d: &crate::ast::expr::PathNode = h.get(a);
                fields.push(field("segs", PrintVal::Segs(self.segs_dump(doc, &d.segs))));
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
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.callee))),
                ));
                fields.push(field(
                    "args",
                    PrintVal::Nodes(d.args.iter().map(|x| self.expr_dump(doc, *x)).collect()),
                ));
                <CallNode as NodeKind>::NAME
            }
            ExprRef::Method(h) => {
                let d: &MethodNode = h.get(a);
                fields.push(field(
                    "recv",
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.recv))),
                ));
                if let Some(m) = d.member {
                    fields.push(field("name", PrintVal::Str(doc.text(m.span).to_string())));
                }
                if !d.generics.is_empty() {
                    fields.push(field(
                        "generics",
                        PrintVal::Nodes(d.generics.iter().map(|g| self.ty_dump(doc, *g)).collect()),
                    ));
                }
                fields.push(field(
                    "args",
                    PrintVal::Nodes(d.args.iter().map(|x| self.expr_dump(doc, *x)).collect()),
                ));
                <MethodNode as NodeKind>::NAME
            }
            ExprRef::Field(h) => {
                let d: &FieldNode = h.get(a);
                fields.push(field(
                    "recv",
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.recv))),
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
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.recv))),
                ));
                fields.push(field(
                    "idx",
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.idx))),
                ));
                <IndexNode as NodeKind>::NAME
            }
            ExprRef::Unary(h) => {
                let d: &UnaryNode = h.get(a);
                fields.push(field("op", PrintVal::UnOp(d.op)));
                fields.push(field(
                    "expr",
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.expr))),
                ));
                <UnaryNode as NodeKind>::NAME
            }
            ExprRef::Binary(h) => {
                let d: &BinaryNode = h.get(a);
                fields.push(field("op", PrintVal::Op(d.op)));
                fields.push(field(
                    "lhs",
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.lhs))),
                ));
                fields.push(field(
                    "rhs",
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.rhs))),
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
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.target))),
                ));
                fields.push(field(
                    "value",
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.value))),
                ));
                <AssignNode as NodeKind>::NAME
            }
            ExprRef::Lambda(h) => {
                let d: &LambdaNode = h.get(a);
                fields.push(field(
                    "params",
                    PrintVal::Nodes(d.params.iter().map(|p| self.param_dump(doc, *p)).collect()),
                ));
                if let Some(r) = d.ret {
                    fields.push(field("ret", PrintVal::Node(Box::new(self.ty_dump(doc, r)))));
                }
                fields.push(field(
                    "body",
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.body))),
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
                                FPartAst::Interpolation(interp) => {
                                    PrintFPart::Interpolation(self.interpolation_dump(doc, *interp))
                                }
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
                    PrintVal::Node(Box::new(self.ty_dump(doc, d.ty))),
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
                                key: self.expr_dump(doc, fi.key),
                                field: fi.field.map(|f| doc.text(f.span).to_string()),
                                colon: fi.colon,
                                node: self.expr_dump(doc, fi.value),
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
                    PrintVal::Nodes(d.elems.iter().map(|e| self.expr_dump(doc, *e)).collect()),
                ));
                <TupleNode as NodeKind>::NAME
            }
            ExprRef::ArrayLit(h) => {
                let d: &ArrayLitNode = h.get(a);
                fields.push(field(
                    "elems",
                    PrintVal::Nodes(d.elems.iter().map(|e| self.expr_dump(doc, *e)).collect()),
                ));
                <ArrayLitNode as NodeKind>::NAME
            }
            ExprRef::ArrayRepeat(h) => {
                let d: &ArrayRepeatNode = h.get(a);
                fields.push(field(
                    "value",
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.value))),
                ));
                fields.push(field(
                    "count",
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.count))),
                ));
                <ArrayRepeatNode as NodeKind>::NAME
            }
            ExprRef::WhenExpr(h) => {
                let d: &WhenExprNode = h.get(a);
                fields.push(field(
                    "scrut",
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.scrut))),
                ));
                fields.push(field(
                    "arms",
                    PrintVal::Nodes(d.arms.iter().map(|&x| self.arm_dump(doc, x)).collect()),
                ));
                <WhenExprNode as NodeKind>::NAME
            }
            ExprRef::If(h) => {
                let d: &IfExprNode = h.get(a);
                fields.push(field(
                    "cond",
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.cond))),
                ));
                fields.push(field(
                    "then",
                    PrintVal::Node(Box::new(self.block_dump(doc, d.then))),
                ));
                if let Some(e) = d.els {
                    fields.push(field(
                        "els",
                        PrintVal::Node(Box::new(self.else_dump(doc, e))),
                    ));
                }
                <IfExprNode as NodeKind>::NAME
            }
            ExprRef::Await(h) => {
                let d: &AwaitNode = h.get(a);
                fields.push(field(
                    "expr",
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.expr))),
                ));
                <AwaitNode as NodeKind>::NAME
            }
            ExprRef::Assert(h) => {
                let d: &AssertNode = h.get(a);
                fields.push(field(
                    "expr",
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.expr))),
                ));
                <AssertNode as NodeKind>::NAME
            }
            ExprRef::Typeid(h) => {
                let d: &TypeidNode = h.get(a);
                fields.push(field(
                    "ty",
                    PrintVal::Node(Box::new(self.ty_dump(doc, d.ty))),
                ));
                <TypeidNode as NodeKind>::NAME
            }
            ExprRef::Cast(h) => {
                let d: &CastNode = h.get(a);
                fields.push(field(
                    "expr",
                    PrintVal::Node(Box::new(self.expr_dump(doc, d.expr))),
                ));
                fields.push(field(
                    "ty",
                    PrintVal::Node(Box::new(self.ty_dump(doc, d.ty))),
                ));
                <CastNode as NodeKind>::NAME
            }
            ExprRef::Error(h) => return self.error_dump(doc, h),
        };
        PrintNode {
            id,
            kind,
            span,
            fields,
        }
    }

    /// the whole tree from the root — the one mapping.
    pub(super) fn tree_of(&mut self, doc: &Doc) -> PrintNode {
        self.item_dump(doc, ItemRef::Module(doc.ast().root()))
    }
}
