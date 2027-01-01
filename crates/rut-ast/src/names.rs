//! The tree's name inventory — every recorded name position, one flat
//! walk. Every name-bearing node records its name token's own span, so
//! the walk emits `(span, ident)` directly: the consumers above the
//! grammar (a references scan, a rename lane) enumerate positions from
//! the tree, never from the token stream.
//!
//! The walk is total: the parser bounds the tree, so every parser-accepted
//! node is visited completely (no depth truncation).

use crate::lexer::span::Span;
use crate::IdentId;

use crate::{ElseBranch, ExprRef, ItemRef, MethodRef, ParamRef, PatRef, StmtRef, TyRef};

/// every name position in the tree, in walk order (items in source
/// order, each decl's own name first). The spans are the recorded
/// name spans — byte-exact declaring/using idents.
pub fn name_positions(ast: &crate::Ast) -> Vec<(Span, IdentId)> {
    let mut out = Vec::new();
    for item in ast.root().items(ast) {
        item_names(ast, *item, &mut out);
    }
    out
}

fn put(span: Span, id: IdentId, out: &mut Vec<(Span, IdentId)>) {
    out.push((span, id));
}

/// The generic parameter declarations with their inline `requires`
/// bounds, in source order: each generic parameter (the bound's left
/// name when it carries one) followed by its bound's type names.
fn generic_names(
    ast: &crate::Ast,
    generics: &[crate::Name],
    bounds: &[(crate::Name, TyRef)],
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

fn item_names(ast: &crate::Ast, item: ItemRef, out: &mut Vec<(Span, IdentId)>) {
    macro_rules! decl {
        ($t:ty, $h:expr) => {{
            let d = $h.get(ast);
            put(d.name.span, d.name.ident, out);
        }};
    }
    match item {
        ItemRef::Fn(h) => {
            decl!(crate::FnNode, h);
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
            decl!(crate::AliasNode, h);
            ty_names(ast, h.get(ast).target, out);
        }
        ItemRef::ModuleConst(h) => {
            decl!(crate::ModuleConstNode, h);
            let d = h.get(ast);
            if let Some(t) = d.ty {
                ty_names(ast, t, out);
            }
            expr_names(ast, d.init, out);
        }
        ItemRef::Enum(h) => {
            decl!(crate::EnumNode, h);
            for m in &h.get(ast).members {
                if let crate::MemberRef::Member(mh) = m {
                    decl!(crate::EnumMemberNode, *mh);
                }
            }
        }
        ItemRef::Struct(h) => {
            decl!(crate::StructNode, h);
            let d = h.get(ast);
            generic_names(ast, &d.generics, &d.requires, out);
            for t in &d.impls {
                ty_names(ast, *t, out);
            }
            member_names(ast, &d.fields, &d.methods, out);
        }
        ItemRef::Interface(h) => {
            decl!(crate::InterfaceNode, h);
            let d = h.get(ast);
            generic_names(ast, &d.generics, &[], out);
            method_names(ast, &d.methods, out);
        }
        ItemRef::Primitive(h) => {
            decl!(crate::PrimitiveNode, h);
            let d = h.get(ast);
            generic_names(ast, &d.generics, &[], out);
            method_names(ast, &d.members, out);
        }
        ItemRef::Import(h) => {
            let d = h.get(ast);
            match &d.clause {
                crate::ImportClause::Named(names) => {
                    for n in names {
                        put(n.name.span, n.name.ident, out);
                        if let Some(a) = &n.alias {
                            put(a.span, a.ident, out);
                        }
                    }
                }
                crate::ImportClause::Namespace(n) => put(n.span, n.ident, out),
            }
        }
        // the root module is walked from [`name_positions`]; an Error
        // slot carries no names
        ItemRef::Module(_) | ItemRef::Error(_) => {}
    }
}

fn member_names(
    ast: &crate::Ast,
    fields: &[crate::FieldRef],
    methods: &[MethodRef],
    out: &mut Vec<(Span, IdentId)>,
) {
    field_names(ast, fields, out);
    method_names(ast, methods, out);
}

fn field_names(ast: &crate::Ast, fields: &[crate::FieldRef], out: &mut Vec<(Span, IdentId)>) {
    for f in fields {
        let crate::FieldRef::Field(h) = f else {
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

fn method_names(ast: &crate::Ast, methods: &[MethodRef], out: &mut Vec<(Span, IdentId)>) {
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

fn param_names(ast: &crate::Ast, params: &[ParamRef], out: &mut Vec<(Span, IdentId)>) {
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

fn block_names(
    ast: &crate::Ast,
    b: crate::Handle<crate::BlockNode>,
    out: &mut Vec<(Span, IdentId)>,
) {
    let d = b.get(ast);
    for s in &d.stmts {
        stmt_names(ast, *s, out);
    }
    if let Some(t) = d.tail {
        expr_names(ast, t, out);
    }
}

fn stmt_names(ast: &crate::Ast, s: StmtRef, out: &mut Vec<(Span, IdentId)>) {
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

fn pat_names(ast: &crate::Ast, p: PatRef, out: &mut Vec<(Span, IdentId)>) {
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

fn ty_names(ast: &crate::Ast, t: TyRef, out: &mut Vec<(Span, IdentId)>) {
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

fn expr_names(ast: &crate::Ast, e: ExprRef, out: &mut Vec<(Span, IdentId)>) {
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
    crate::bindings::expr_children(ast, e, &mut |c| {
        expr_names(ast, c, out);
    });
}
