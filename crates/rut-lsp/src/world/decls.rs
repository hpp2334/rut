//! The per-file decl doors — [`DeclMap`] (name → node address, one
//! pass per file version) and the inventory views built on it. The
//! doors are questions on a [`File`]: the views carry the owning file
//! and the node address, deriving every other fact on read.
//!
//! The map also carries the file's NAME inventory
//! ([`DeclMap::name_positions`]): every recorded name position, built
//! by the same root-items walk (each decl's own name first, then its
//! bounds, params, annotation types and body, in source order). The
//! consumers above the grammar (a references scan, a rename lane)
//! enumerate positions from this record — the tree owes no name
//! inventory (the ownership law: the pass lives with the consumer
//! that asks).

use rut_ast::{
    AnyHandle, Ast, BlockNode, ElseBranch, ExprRef, Handle, IdentId, ImportClause, ImportNode,
    ItemRef, MemberRef, MethodRef, Name, ParamRef, PatRef, Span, StmtRef, TyRef,
};

use crate::doc::Document;
use crate::world::views::{ConstView, FnView, ImportView, TyView};
use crate::world::File;

/// one file's decl inventory: the node ADDRESSES in source order, the
/// name lookups resolving through the interner at query time, and the
/// name positions the scan lanes walk. Built once per file version
/// (at mount / at sync); views derive every other fact on read.
#[derive(Debug, Default)]
pub(crate) struct DeclMap {
    /// type decls — struct/interface/enum/primitive/alias, in
    /// source order
    types: Vec<AnyHandle>,
    /// fns — free fns (the crossing `host function` rows included) and body
    /// methods (a method's owner derives from its parent type decl),
    /// in source order
    fns: Vec<AnyHandle>,
    /// module-scope consts
    consts: Vec<AnyHandle>,
    /// import edges (one row per locally-bound name rides the view,
    /// not here)
    imports: Vec<AnyHandle>,
    /// every recorded name position — `(span, ident)` in walk order
    /// (items in source order, each decl's own name first)
    names: Vec<(Span, IdentId)>,
}

/// The decl map builder — the small pass that replaced the row
/// extractor: walk the root items once, record the node addresses AND
/// the file's name positions. Error slots render no rows (errors are
/// the panel's business).
pub(crate) fn decls_of(doc: &Document) -> DeclMap {
    let ast = doc.ast();
    let mut m = DeclMap::default();
    for item in ast.root().items(ast) {
        match item {
            ItemRef::Struct(h) => {
                m.types.push(h.any());
                for meth in &h.get(ast).methods {
                    let MethodRef::Method(mh) = meth else {
                        continue; // the recovery slot renders no row
                    };
                    m.fns.push(mh.any());
                }
                item_names(ast, *item, &mut m.names);
            }
            ItemRef::Interface(h) => {
                m.types.push(h.any());
                item_names(ast, *item, &mut m.names);
            }
            ItemRef::Enum(h) => {
                m.types.push(h.any());
                item_names(ast, *item, &mut m.names);
            }
            ItemRef::Primitive(h) => {
                m.types.push(h.any());
                item_names(ast, *item, &mut m.names);
            }
            ItemRef::Alias(h) => {
                m.types.push(h.any());
                item_names(ast, *item, &mut m.names);
            }
            ItemRef::Fn(h) => {
                m.fns.push(h.any());
                item_names(ast, *item, &mut m.names);
            }
            ItemRef::ModuleConst(h) => {
                m.consts.push(h.any());
                item_names(ast, *item, &mut m.names);
            }
            ItemRef::Import(h) => {
                m.imports.push(h.any());
                item_names(ast, *item, &mut m.names);
            }
            ItemRef::Module(_) | ItemRef::Error(_) => {}
        }
    }
    m
}

impl DeclMap {
    /// every recorded name position, in walk order (items in source
    /// order, each decl's own name first) — the references scan's
    /// enumeration and the rename lane's edit positions
    pub(crate) fn name_positions(&self) -> &[(Span, IdentId)] {
        &self.names
    }
}

impl File {
    // ---- per-file decl views, in source order ----

    /// the import-edge node handles, in source order — the one lane
    /// that reads the raw handles (the use-both gate's document
    /// side); every other reader rides [`File::imports`]' fan-out
    pub(crate) fn import_handles(&self) -> &[AnyHandle] {
        &self.decls.imports
    }

    pub(crate) fn types(&self) -> Vec<TyView<'_>> {
        self.decls
            .types
            .iter()
            .map(|&h| TyView { file: self, h })
            .collect()
    }

    pub(crate) fn fns(&self) -> Vec<FnView<'_>> {
        self.decls
            .fns
            .iter()
            .map(|&h| FnView { file: self, h })
            .collect()
    }

    pub(crate) fn consts(&self) -> Vec<ConstView<'_>> {
        self.decls
            .consts
            .iter()
            .map(|&h| ConstView { file: self, h })
            .collect()
    }

    /// import views — one per locally-bound name (a named clause fans
    /// out, the names in order; a namespace clause one row)
    pub(crate) fn imports(&self) -> Vec<ImportView<'_>> {
        let mut out = Vec::new();
        for &h in &self.decls.imports {
            let Some(u) = h.downcast::<ImportNode>() else {
                continue;
            };
            match &u.get(self.doc.ast()).clause {
                rut_ast::ImportClause::Named(names) => {
                    for i in 0..names.len() {
                        out.push(ImportView { file: self, h, i });
                    }
                }
                rut_ast::ImportClause::Namespace(_) => {
                    out.push(ImportView {
                        file: self,
                        h,
                        i: 0,
                    });
                }
            }
        }
        out
    }

    /// the type decl named `id` — first match in source order (the
    /// id compares: the world's one table gives every file's spelling
    /// of the name the same id)
    pub(crate) fn ty(&self, id: rut_ast::IdentId) -> Option<TyView<'_>> {
        self.types().into_iter().find(|t| t.ident() == id)
    }

    /// the builtin package's import-gated `public` surface ids — its
    /// `public` types (primitives excepted: they are ambient by kind), free fns,
    /// and module consts. Completion offers them only when the
    /// document's `import` names them, the same gate the compiler binds by.
    /// A non-builtin file contributes nothing. DERIVED at read — never
    /// stored; the ids join the auto-import tier's gate set.
    pub(crate) fn pub_gated(&self) -> Vec<rut_ast::IdentId> {
        if self.stamp.package.as_deref() != Some(rut_driver::BUILTIN_PKG) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for t in self.types() {
            if t.vis() == rut_ast::Vis::Pub && !t.ambient() {
                out.push(t.ident());
            }
        }
        for f in self.fns() {
            if f.owner().is_none() && f.vis() == rut_ast::Vis::Pub {
                out.push(f.ident());
            }
        }
        for l in self.consts() {
            if l.vis() == rut_ast::Vis::Pub {
                out.push(l.ident());
            }
        }
        out
    }
}

// ---- the name inventory walk ----
//
// The pass that fills `DeclMap::names`: every name-bearing node
// records its name token's own span, so the walk emits `(span, ident)`
// directly — the consumers above the grammar (a references scan, a
// rename lane) enumerate positions from the record, never from the
// token stream. The walk is total: the parser bounds the tree, so
// every parser-accepted node is visited completely (no depth
// truncation).

fn put(span: Span, id: IdentId, out: &mut Vec<(Span, IdentId)>) {
    out.push((span, id));
}

/// The generic parameter declarations with their inline `requires`
/// bounds, in source order: each generic parameter (the bound's left
/// name when it carries one) followed by its bound's type names.
fn generic_names(
    ast: &Ast,
    generics: &[Name],
    bounds: &[(Name, TyRef)],
    out: &mut Vec<(Span, IdentId)>,
) {
    let mut next_bound = 0usize;
    for g in generics {
        if let Some((left, ty)) = bounds.get(next_bound).copied() {
            if left.span == g.span {
                debug_assert_eq!(
                    left.ident, g.ident,
                    "a requires bound's left name is its generic parameter"
                );
                put(left.span, left.ident, out);
                ty_names(ast, ty, out);
                next_bound += 1;
                continue;
            }
        }
        put(g.span, g.ident, out);
    }
    debug_assert_eq!(
        next_bound,
        bounds.len(),
        "every requires bound names a declared generic parameter"
    );
}

fn item_names(ast: &Ast, item: ItemRef, out: &mut Vec<(Span, IdentId)>) {
    macro_rules! decl {
        ($t:ty, $h:expr) => {{
            let d = $h.get(ast);
            put(d.name.span, d.name.ident, out);
        }};
    }
    match item {
        ItemRef::Fn(h) => {
            decl!(rut_ast::FnNode, h);
            let d = h.get(ast);
            generic_names(ast, &d.generics, &d.bounds, out);
            param_names(ast, &d.params, out);
            if let Some(r) = d.ret {
                ty_names(ast, r, out);
            }
            if let Some(b) = d.body {
                block_names(ast, b, out);
            }
        }
        ItemRef::Alias(h) => {
            decl!(rut_ast::AliasNode, h);
            ty_names(ast, h.get(ast).target, out);
        }
        ItemRef::ModuleConst(h) => {
            decl!(rut_ast::ModuleConstNode, h);
            let d = h.get(ast);
            if let Some(t) = d.ty {
                ty_names(ast, t, out);
            }
            expr_names(ast, d.init, out);
        }
        ItemRef::Enum(h) => {
            decl!(rut_ast::EnumNode, h);
            for m in &h.get(ast).members {
                if let MemberRef::Member(mh) = m {
                    decl!(rut_ast::EnumMemberNode, *mh);
                }
            }
        }
        ItemRef::Struct(h) => {
            decl!(rut_ast::StructNode, h);
            let d = h.get(ast);
            generic_names(ast, &d.generics, &d.requires, out);
            for t in &d.impls {
                ty_names(ast, *t, out);
            }
            member_names(ast, &d.fields, &d.methods, out);
        }
        ItemRef::Interface(h) => {
            decl!(rut_ast::InterfaceNode, h);
            let d = h.get(ast);
            generic_names(ast, &d.generics, &[], out);
            method_names(ast, &d.methods, out);
        }
        ItemRef::Primitive(h) => {
            decl!(rut_ast::PrimitiveNode, h);
            let d = h.get(ast);
            generic_names(ast, &d.generics, &[], out);
            method_names(ast, &d.members, out);
        }
        ItemRef::Import(h) => {
            let d = h.get(ast);
            match &d.clause {
                ImportClause::Named(names) => {
                    for n in names {
                        put(n.name.span, n.name.ident, out);
                        if let Some(a) = &n.alias {
                            put(a.span, a.ident, out);
                        }
                    }
                }
                ImportClause::Namespace(n) => put(n.span, n.ident, out),
            }
        }
        // the root module is walked from [`decls_of`]; an Error
        // slot carries no names
        ItemRef::Module(_) | ItemRef::Error(_) => {}
    }
}

fn member_names(
    ast: &Ast,
    fields: &[rut_ast::FieldRef],
    methods: &[MethodRef],
    out: &mut Vec<(Span, IdentId)>,
) {
    field_names(ast, fields, out);
    method_names(ast, methods, out);
}

fn field_names(ast: &Ast, fields: &[rut_ast::FieldRef], out: &mut Vec<(Span, IdentId)>) {
    for f in fields {
        let rut_ast::FieldRef::Field(h) = f else {
            continue; // the recovery slot carries no name
        };
        let d = h.get(ast);
        put(d.name.span, d.name.ident, out);
        ty_names(ast, d.ty, out);
        if let Some(init) = d.init {
            expr_names(ast, init, out);
        }
    }
}

fn method_names(ast: &Ast, methods: &[MethodRef], out: &mut Vec<(Span, IdentId)>) {
    for m in methods {
        let MethodRef::Method(h) = m else {
            continue;
        };
        let d = h.get(ast);
        put(d.name.span, d.name.ident, out);
        generic_names(ast, &d.generics, &d.bounds, out);
        param_names(ast, &d.params, out);
        if let Some(r) = d.ret {
            ty_names(ast, r, out);
        }
        if let Some(body) = d.body {
            block_names(ast, body, out);
        }
    }
}

fn param_names(ast: &Ast, params: &[ParamRef], out: &mut Vec<(Span, IdentId)>) {
    for p in params {
        let ParamRef::Param(h) = p else {
            continue; // `self` — a keyword, never a name position
        };
        let d = h.get(ast);
        put(d.name.span, d.name.ident, out);
        if let Some(t) = d.ty {
            ty_names(ast, t, out);
        }
    }
}

fn block_names(ast: &Ast, b: Handle<BlockNode>, out: &mut Vec<(Span, IdentId)>) {
    let d = b.get(ast);
    for s in &d.stmts {
        stmt_names(ast, *s, out);
    }
    if let Some(t) = d.tail {
        expr_names(ast, t, out);
    }
}

fn stmt_names(ast: &Ast, s: StmtRef, out: &mut Vec<(Span, IdentId)>) {
    match s {
        StmtRef::Let(h) => {
            let d = h.get(ast);
            put(d.name.span, d.name.ident, out);
            if let Some(ns) = &d.destructure {
                for n in ns {
                    put(n.span, n.ident, out);
                }
            }
            if let Some(t) = d.ty {
                ty_names(ast, t, out);
            }
            expr_names(ast, d.init, out);
        }
        StmtRef::ForOf(h) => {
            let d = h.get(ast);
            put(d.var.span, d.var.ident, out);
            expr_names(ast, d.iter, out);
            block_names(ast, d.body, out);
        }
        StmtRef::ForC(h) => {
            let d = h.get(ast);
            put(d.var.span, d.var.ident, out);
            expr_names(ast, d.init, out);
            expr_names(ast, d.cond, out);
            expr_names(ast, d.update, out);
            block_names(ast, d.body, out);
        }
        StmtRef::If(h) => {
            let d = h.get(ast);
            expr_names(ast, d.cond, out);
            block_names(ast, d.then, out);
            match d.els {
                Some(ElseBranch::If(ih)) => stmt_names(ast, StmtRef::If(ih), out),
                Some(ElseBranch::Block(b)) => block_names(ast, b, out),
                None => {}
            }
        }
        StmtRef::While(h) => {
            let d = h.get(ast);
            expr_names(ast, d.cond, out);
            block_names(ast, d.body, out);
        }
        StmtRef::When(h) => {
            let d = h.get(ast);
            expr_names(ast, d.scrut, out);
            for a in &d.arms {
                let arm = a.get(ast);
                for p in &arm.pats {
                    pat_names(ast, *p, out);
                }
                expr_names(ast, arm.body, out);
            }
        }
        StmtRef::Return(h) => {
            if let Some(v) = h.get(ast).value {
                expr_names(ast, v, out);
            }
        }
        StmtRef::Expr(e) => expr_names(ast, e, out),
        StmtRef::Break(_) | StmtRef::Continue(_) | StmtRef::Error(_) => {}
    }
}

fn pat_names(ast: &Ast, p: PatRef, out: &mut Vec<(Span, IdentId)>) {
    match p {
        // path segments in order — the last names the member, the rest
        // the type it rides on
        PatRef::Path(h) => {
            for seg in &h.get(ast).segs {
                put(seg.name.span, seg.name.ident, out);
                for g in &seg.generics {
                    ty_names(ast, *g, out);
                }
            }
        }
        PatRef::Lit(h) => expr_names(ast, h.get(ast).expr, out),
        PatRef::Wild(_) | PatRef::Else(_) | PatRef::Error(_) => {}
    }
}

fn ty_names(ast: &Ast, t: TyRef, out: &mut Vec<(Span, IdentId)>) {
    match t {
        TyRef::Path(h) => {
            for seg in &h.get(ast).segs {
                put(seg.name.span, seg.name.ident, out);
                for g in &seg.generics {
                    ty_names(ast, *g, out);
                }
            }
        }
        TyRef::Self_(_) => {}
        TyRef::Fn(h) => {
            let d = h.get(ast);
            for p in &d.params {
                ty_names(ast, *p, out);
            }
            if let Some(r) = d.ret {
                ty_names(ast, r, out);
            }
        }
        TyRef::Opt(h) => ty_names(ast, h.get(ast).inner, out),
        TyRef::Array(h) => ty_names(ast, h.get(ast).elem, out),
        TyRef::Tuple(h) => {
            for e in &h.get(ast).elems {
                ty_names(ast, *e, out);
            }
        }
        TyRef::Union(h) => {
            for e in &h.get(ast).elems {
                ty_names(ast, *e, out);
            }
        }
        // the operand expression's own names
        TyRef::Error(_) => {}
    }
}

fn expr_names(ast: &Ast, e: ExprRef, out: &mut Vec<(Span, IdentId)>) {
    match e {
        // the member trails its receiver
        ExprRef::Method(h) => {
            let d = h.get(ast);
            if let Some(m) = d.member {
                put(m.span, m.ident, out);
            }
            for g in &d.generics {
                ty_names(ast, *g, out);
            }
        }
        ExprRef::Field(h) => {
            let d = h.get(ast);
            put(d.name.span, d.name.ident, out);
        }
        // record entries: the head type, then the entries (the one child
        // walk carries each distinct key expression before its value; a
        // data field label IS its key expression)
        ExprRef::Record(h) => ty_names(ast, h.get(ast).ty, out),
        // `::` value paths and plain reads — every segment is a name
        ExprRef::Path(h) => {
            for seg in &h.get(ast).segs {
                put(seg.name.span, seg.name.ident, out);
                for g in &seg.generics {
                    ty_names(ast, *g, out);
                }
            }
        }
        ExprRef::Block(h) => {
            block_names(ast, h, out);
            return;
        }
        ExprRef::Lambda(h) => {
            let d = h.get(ast);
            param_names(ast, &d.params, out);
            if let Some(r) = d.ret {
                ty_names(ast, r, out);
            }
        }
        ExprRef::WhenExpr(h) => {
            for a in &h.get(ast).arms {
                for p in &a.get(ast).pats {
                    pat_names(ast, *p, out);
                }
            }
        }
        ExprRef::Cast(h) => ty_names(ast, h.get(ast).ty, out),
        // the type operand's own names (`__builtin_typeof map<string, int32>`
        // spells none, `__builtin_typeof Vec<T>` spells T)
        ExprRef::Typeid(h) => ty_names(ast, h.get(ast).ty, out),
        // the receiver spellings and the literals carry no name slots
        ExprRef::Self_(_) | ExprRef::Lit(_) | ExprRef::Error(_) | ExprRef::Call(_) => {}
        ExprRef::Index(_)
        | ExprRef::Assert(_)
        | ExprRef::Unary(_)
        | ExprRef::Binary(_)
        | ExprRef::Assign(_)
        | ExprRef::FStr(_)
        | ExprRef::Tuple(_)
        | ExprRef::ArrayLit(_)
        | ExprRef::ArrayRepeat(_)
        | ExprRef::If(_)
        | ExprRef::Await(_)
        | ExprRef::AsyncBlock(_) => {}
    }
    rut_ast::expr_children(ast, e, &mut |c| {
        expr_names(ast, c, out);
    });
}
