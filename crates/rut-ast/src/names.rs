//! The tree's name inventory — every recorded name position, one flat
//! walk. Every name-bearing node records its name token's own span, so
//! the walk emits `(span, ident)` directly: the consumers above the
//! grammar (a references scan, a rename lane) enumerate positions from
//! the tree, never from the token stream.

use crate::lexer::span::Span;
use crate::lexer::MAX_DEPTH;
use rut_ir::IdentId;

use crate::{ElseBranch, ExprRef, ItemRef, MethodRef, ParamRef, PatRef, StmtRef, TyRef};

/// every name position in the tree, in walk order (items in source
/// order, each decl's own name first). The spans are the recorded
/// name spans — byte-exact declaring/using idents.
pub fn name_positions(ast: &crate::Ast) -> Vec<(Span, IdentId)> {
    let mut out = Vec::new();
    for item in ast.root().items(ast) {
        item_names(ast, *item, &mut out, 0);
    }
    out
}

fn put(span: Span, id: IdentId, out: &mut Vec<(Span, IdentId)>) {
    out.push((span, id));
}

fn item_names(ast: &crate::Ast, item: ItemRef, out: &mut Vec<(Span, IdentId)>, depth: u32) {
    if depth >= MAX_DEPTH {
        return;
    }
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
            for (_, b) in &d.bounds {
                ty_names(ast, *b, out, depth + 1);
            }
            param_names(ast, &d.params, out, depth + 1);
            if let Some(r) = d.ret {
                ty_names(ast, r, out, depth + 1);
            }
            if let Some(b) = d.body {
                block_names(ast, b, out, depth + 1);
            }
        }
        ItemRef::Alias(h) => {
            decl!(crate::AliasNode, h);
            ty_names(ast, h.get(ast).target, out, depth + 1);
        }
        ItemRef::ModuleConst(h) => {
            decl!(crate::ModuleConstNode, h);
            let d = h.get(ast);
            if let Some(t) = d.ty {
                ty_names(ast, t, out, depth + 1);
            }
            expr_names(ast, d.init, out, depth + 1);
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
            for (_, b) in &d.requires {
                ty_names(ast, *b, out, depth + 1);
            }
            for t in &d.impls {
                ty_names(ast, *t, out, depth + 1);
            }
            member_names(ast, &d.fields, &d.methods, out, depth + 1);
        }
        ItemRef::Interface(h) => {
            decl!(crate::InterfaceNode, h);
            method_names(ast, &h.get(ast).methods, out, depth + 1);
        }
        ItemRef::Primitive(h) => {
            decl!(crate::PrimitiveNode, h);
            method_names(ast, &h.get(ast).members, out, depth + 1);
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
    depth: u32,
) {
    if depth >= MAX_DEPTH {
        return;
    }
    field_names(ast, fields, out, depth + 1);
    method_names(ast, methods, out, depth + 1);
}

fn field_names(
    ast: &crate::Ast,
    fields: &[crate::FieldRef],
    out: &mut Vec<(Span, IdentId)>,
    depth: u32,
) {
    if depth >= MAX_DEPTH {
        return;
    }
    for f in fields {
        let crate::FieldRef::Field(h) = f else {
            continue; // the recovery slot carries no name
        };
        let d = h.get(ast);
        put(d.name.span, d.name.ident, out);
        ty_names(ast, d.ty, out, depth + 1);
        if let Some(init) = d.init {
            expr_names(ast, init, out, depth + 1);
        }
    }
}

fn method_names(
    ast: &crate::Ast,
    methods: &[MethodRef],
    out: &mut Vec<(Span, IdentId)>,
    depth: u32,
) {
    if depth >= MAX_DEPTH {
        return;
    }
    for m in methods {
        let MethodRef::Method(h) = m else {
            continue;
        };
        let d = h.get(ast);
        put(d.name.span, d.name.ident, out);
        for (_, b) in &d.bounds {
            ty_names(ast, *b, out, depth + 1);
        }
        param_names(ast, &d.params, out, depth + 1);
        if let Some(r) = d.ret {
            ty_names(ast, r, out, depth + 1);
        }
        if let Some(body) = d.body {
            block_names(ast, body, out, depth + 1);
        }
    }
}

fn param_names(ast: &crate::Ast, params: &[ParamRef], out: &mut Vec<(Span, IdentId)>, depth: u32) {
    if depth >= MAX_DEPTH {
        return;
    }
    for p in params {
        let ParamRef::Param(h) = p else {
            continue; // `self` — a keyword, never a name position
        };
        let d = h.get(ast);
        put(d.name.span, d.name.ident, out);
        if let Some(t) = d.ty {
            ty_names(ast, t, out, depth + 1);
        }
    }
}

fn block_names(
    ast: &crate::Ast,
    b: crate::Handle<crate::BlockNode>,
    out: &mut Vec<(Span, IdentId)>,
    depth: u32,
) {
    if depth >= MAX_DEPTH {
        return;
    }
    let d = b.get(ast);
    for s in &d.stmts {
        stmt_names(ast, *s, out, depth + 1);
    }
    if let Some(t) = d.tail {
        expr_names(ast, t, out, depth + 1);
    }
}

fn stmt_names(ast: &crate::Ast, s: StmtRef, out: &mut Vec<(Span, IdentId)>, depth: u32) {
    if depth >= MAX_DEPTH {
        return;
    }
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
                ty_names(ast, t, out, depth + 1);
            }
            expr_names(ast, d.init, out, depth + 1);
        }
        StmtRef::ForOf(h) => {
            let d = h.get(ast);
            put(d.var.span, d.var.ident, out);
            expr_names(ast, d.iter, out, depth + 1);
            block_names(ast, d.body, out, depth + 1);
        }
        StmtRef::ForC(h) => {
            let d = h.get(ast);
            put(d.var.span, d.var.ident, out);
            expr_names(ast, d.init, out, depth + 1);
            expr_names(ast, d.cond, out, depth + 1);
            expr_names(ast, d.update, out, depth + 1);
            block_names(ast, d.body, out, depth + 1);
        }
        StmtRef::If(h) => {
            let d = h.get(ast);
            expr_names(ast, d.cond, out, depth + 1);
            block_names(ast, d.then, out, depth + 1);
            match d.els {
                Some(ElseBranch::If(ih)) => stmt_names(ast, StmtRef::If(ih), out, depth + 1),
                Some(ElseBranch::Block(b)) => block_names(ast, b, out, depth + 1),
                None => {}
            }
        }
        StmtRef::While(h) => {
            let d = h.get(ast);
            expr_names(ast, d.cond, out, depth + 1);
            block_names(ast, d.body, out, depth + 1);
        }
        StmtRef::When(h) => {
            let d = h.get(ast);
            expr_names(ast, d.scrut, out, depth + 1);
            for a in &d.arms {
                let arm = a.get(ast);
                for p in &arm.pats {
                    pat_names(ast, *p, out, depth + 1);
                }
                expr_names(ast, arm.body, out, depth + 1);
            }
        }
        StmtRef::Return(h) => {
            if let Some(v) = h.get(ast).value {
                expr_names(ast, v, out, depth + 1);
            }
        }
        StmtRef::Expr(e) => expr_names(ast, e, out, depth + 1),
        StmtRef::Break(_) | StmtRef::Continue(_) | StmtRef::Error(_) => {}
    }
}

fn pat_names(ast: &crate::Ast, p: PatRef, out: &mut Vec<(Span, IdentId)>, depth: u32) {
    if depth >= MAX_DEPTH {
        return;
    }
    match p {
        // path segments in order — the last names the member, the rest
        // the type it rides on
        PatRef::Path(h) => {
            for seg in &h.get(ast).segs {
                put(seg.name.span, seg.name.ident, out);
                for g in &seg.generics {
                    ty_names(ast, *g, out, depth + 1);
                }
            }
        }
        PatRef::Lit(h) => expr_names(ast, h.get(ast).expr, out, depth + 1),
        PatRef::Wild(_) | PatRef::Else(_) | PatRef::Error(_) => {}
    }
}

fn ty_names(ast: &crate::Ast, t: TyRef, out: &mut Vec<(Span, IdentId)>, depth: u32) {
    if depth >= MAX_DEPTH {
        return;
    }
    match t {
        TyRef::Path(h) => {
            for seg in &h.get(ast).segs {
                put(seg.name.span, seg.name.ident, out);
                for g in &seg.generics {
                    ty_names(ast, *g, out, depth + 1);
                }
            }
        }
        TyRef::Self_(_) => {}
        TyRef::Fn(h) => {
            let d = h.get(ast);
            for p in &d.params {
                ty_names(ast, *p, out, depth + 1);
            }
            if let Some(r) = d.ret {
                ty_names(ast, r, out, depth + 1);
            }
        }
        TyRef::Opt(h) => ty_names(ast, h.get(ast).inner, out, depth + 1),
        TyRef::Array(h) => ty_names(ast, h.get(ast).elem, out, depth + 1),
        TyRef::Tuple(h) => {
            for e in &h.get(ast).elems {
                ty_names(ast, *e, out, depth + 1);
            }
        }
        TyRef::Union(h) => {
            for e in &h.get(ast).elems {
                ty_names(ast, *e, out, depth + 1);
            }
        }
        // the operand expression's own names
        TyRef::Error(_) => {}
    }
}

fn expr_names(ast: &crate::Ast, e: ExprRef, out: &mut Vec<(Span, IdentId)>, depth: u32) {
    if depth >= MAX_DEPTH {
        return;
    }
    match e {
        // the member trails its receiver
        ExprRef::Method(h) => {
            let d = h.get(ast);
            if let Some(m) = d.member {
                put(m.span, m.ident, out);
            }
            for g in &d.generics {
                ty_names(ast, *g, out, depth + 1);
            }
            expr_names(ast, d.recv, out, depth + 1);
            for a in &d.args {
                expr_names(ast, *a, out, depth + 1);
            }
        }
        ExprRef::Field(h) => {
            let d = h.get(ast);
            put(d.name.span, d.name.ident, out);
            expr_names(ast, d.recv, out, depth + 1);
        }
        // record entries: a data field label, or the key expression
        ExprRef::Record(h) => {
            let d = h.get(ast);
            for fi in &d.fields {
                match &fi.field {
                    Some(f) => put(f.span, f.ident, out),
                    None => expr_names(ast, fi.key, out, depth + 1),
                }
                expr_names(ast, fi.value, out, depth + 1);
            }
            ty_names(ast, d.ty, out, depth + 1);
        }
        // `::` value paths and plain reads — every segment is a name
        ExprRef::Path(h) => {
            for seg in &h.get(ast).segs {
                put(seg.name.span, seg.name.ident, out);
                for g in &seg.generics {
                    ty_names(ast, *g, out, depth + 1);
                }
            }
        }
        ExprRef::Call(h) => {
            let d = h.get(ast);
            expr_names(ast, d.callee, out, depth + 1);
            for a in &d.args {
                expr_names(ast, *a, out, depth + 1);
            }
        }
        ExprRef::Block(h) => block_names(ast, h, out, depth + 1),
        ExprRef::Lambda(h) => {
            let d = h.get(ast);
            param_names(ast, &d.params, out, depth + 1);
            if let Some(r) = d.ret {
                ty_names(ast, r, out, depth + 1);
            }
            expr_names(ast, d.body, out, depth + 1);
        }
        // f-string holes are real expression slots — they enumerate in
        // place (the hole's own recorded spans tile inside the literal)
        ExprRef::FStr(h) => {
            for part in &h.get(ast).parts {
                if let crate::FPartAst::Hole(e) = part {
                    expr_names(ast, *e, out, depth + 1);
                }
            }
        }
        ExprRef::Index(h) => {
            let d = h.get(ast);
            expr_names(ast, d.recv, out, depth + 1);
            expr_names(ast, d.idx, out, depth + 1);
        }
        ExprRef::Unary(h) => expr_names(ast, h.get(ast).expr, out, depth + 1),
        ExprRef::Binary(h) => {
            let d = h.get(ast);
            expr_names(ast, d.lhs, out, depth + 1);
            expr_names(ast, d.rhs, out, depth + 1);
        }
        ExprRef::Assign(h) => {
            let d = h.get(ast);
            expr_names(ast, d.target, out, depth + 1);
            expr_names(ast, d.value, out, depth + 1);
        }
        ExprRef::Tuple(h) => {
            for e in &h.get(ast).elems {
                expr_names(ast, *e, out, depth + 1);
            }
        }
        ExprRef::ArrayLit(h) => {
            for e in &h.get(ast).elems {
                expr_names(ast, *e, out, depth + 1);
            }
        }
        ExprRef::ArrayRepeat(h) => {
            let d = h.get(ast);
            expr_names(ast, d.value, out, depth + 1);
            expr_names(ast, d.count, out, depth + 1);
        }
        ExprRef::WhenExpr(h) => {
            let d = h.get(ast);
            expr_names(ast, d.scrut, out, depth + 1);
            for a in &d.arms {
                let arm = a.get(ast);
                for p in &arm.pats {
                    pat_names(ast, *p, out, depth + 1);
                }
                expr_names(ast, arm.body, out, depth + 1);
            }
        }
        ExprRef::If(h) => {
            let d = h.get(ast);
            expr_names(ast, d.cond, out, depth + 1);
            block_names(ast, d.then, out, depth + 1);
            match d.els {
                Some(ElseBranch::If(ih)) => {
                    // `else if` links hold if STATEMENTS: flattened
                    let mut link = Some(ih);
                    while let Some(i) = link {
                        let nd = i.get(ast);
                        expr_names(ast, nd.cond, out, depth + 1);
                        block_names(ast, nd.then, out, depth + 1);
                        match nd.els {
                            Some(ElseBranch::If(next)) => link = Some(next),
                            Some(ElseBranch::Block(b)) => {
                                block_names(ast, b, out, depth + 1);
                                break;
                            }
                            None => break,
                        }
                    }
                }
                Some(ElseBranch::Block(b)) => block_names(ast, b, out, depth + 1),
                None => {}
            }
        }
        ExprRef::Await(h) => expr_names(ast, h.get(ast).expr, out, depth + 1),
        ExprRef::Assert(h) => expr_names(ast, h.get(ast).expr, out, depth + 1),
        ExprRef::AsyncBlock(h) => block_names(ast, h.get(ast).body, out, depth + 1),
        ExprRef::Cast(h) => {
            let d = h.get(ast);
            expr_names(ast, d.expr, out, depth + 1);
            ty_names(ast, d.ty, out, depth + 1);
        }
        // the type operand's own names (`__builtin_typeof map<str, i32>`
        // spells none, `__builtin_typeof Vec<T>` spells T)
        ExprRef::Typeid(h) => ty_names(ast, h.get(ast).ty, out, depth + 1),
        // the receiver spellings and the literals carry no name slots
        ExprRef::Self_(_) | ExprRef::Lit(_) | ExprRef::Error(_) => {}
    }
}
