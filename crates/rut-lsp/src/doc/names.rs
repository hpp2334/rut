//! The AST pass — identifier structs from a walk of the slot tree;
//! every name-bearing node records its name token's span, so the walk
//! emits `(recorded span, struct)` directly (the only guard left: texts
//! the token layer owns by word shape — keywords, `Self` — do not
//! emit; the token pass's struct stands).

use rut_ast::lexer::span::Span;
use rut_ast::{
    Doc, ElseBranch, EnumNode, ExprRef, FieldDeclNode, FieldRef, FnNode, Handle, ItemRef,
    MethodDeclNode, MethodRef, ModDeclNode, ParamRef, PatRef, StmtRef, TyRef, UseNode,
};

use super::legend::{is_cap, is_primitive_ty, owned_by_tokens, TokenType};

/// One recorded name position — emit unless the text is one the token
/// layer already owns by word shape (keywords, `Self`): the token
/// pass's struct stands there. A name position is the name TOKEN's own
/// span.
fn emit(name: &str, span: Span, ty: TokenType, out: &mut Vec<(Span, TokenType)>) {
    if owned_by_tokens(name) {
        return; // the token layer's struct stands
    }
    out.push((span, ty));
}

/// The AST walk — a recursion over the slot tree from the root (the
/// parser's nesting budgets keep the depth shallow). Only
/// name-bearing nodes act; Error slots are skipped everywhere. The
/// name texts are span reads on the pipeline's own src — the interner
/// is never read backwards (the one-way interner law).
pub(crate) fn classify_ast(doc: &Doc, out: &mut Vec<(Span, TokenType)>) {
    let ast = doc.ast();
    for item in ast.root().items(ast) {
        classify_item(doc, *item, out);
    }
}

fn classify_item(doc: &Doc, item: ItemRef, out: &mut Vec<(Span, TokenType)>) {
    let ast = doc.ast();
    match item {
        ItemRef::Fn(h) => {
            let d = h.get(ast);
            classify_fn(doc, d, out);
        }
        ItemRef::Alias(h) => {
            let d = h.get(ast);
            emit(doc.text(d.name.span), d.name.span, TokenType::Type, out);
            classify_ty(doc, d.target, out);
        }
        ItemRef::ModuleConst(h) => {
            let d = h.get(ast);
            emit(doc.text(d.name.span), d.name.span, TokenType::Variable, out);
            if let Some(t) = d.ty {
                classify_ty(doc, t, out);
            }
            classify_expr(doc, d.init, out);
        }
        ItemRef::Enum(h) => {
            let d = h.get(ast);
            classify_enum(doc, d, out);
        }
        ItemRef::Struct(h) => {
            let d = h.get(ast);
            emit(doc.text(d.name.span), d.name.span, TokenType::Struct, out);
            for t in &d.impls {
                classify_ty(doc, *t, out);
            }
            classify_members(doc, &d.fields, &d.methods, out);
        }
        ItemRef::Interface(h) => {
            let d = h.get(ast);
            emit(
                doc.text(d.name.span),
                d.name.span,
                TokenType::Interface,
                out,
            );
            classify_methods(doc, &d.methods, out);
        }
        ItemRef::Primitive(h) => {
            let d = h.get(ast);
            emit(doc.text(d.name.span), d.name.span, TokenType::Struct, out);
            classify_methods(doc, &d.members, out);
        }
        // mod decls ARE namespaces — their names classify here (the
        // declared head reads like the `layout` in `layout::mk`, which
        // the path law colors too)
        ItemRef::ModDecl(h) => {
            let d: &ModDeclNode = h.get(ast);
            emit(
                doc.text(d.name.span),
                d.name.span,
                TokenType::Namespace,
                out,
            );
        }
        ItemRef::Use(h) => {
            let d: &UseNode = h.get(ast);
            classify_use(doc, d, out);
        }
        // the root module is walked from `classify_ast`; an Error slot
        // carries no names
        ItemRef::Module(_) | ItemRef::Error(_) => {}
    }
}

fn classify_fn(doc: &Doc, d: &FnNode, out: &mut Vec<(Span, TokenType)>) {
    emit(doc.text(d.name.span), d.name.span, TokenType::Function, out);
    for (_, b) in &d.bounds {
        classify_ty(doc, *b, out);
    }
    classify_params(doc, &d.params, out);
    if let Some(r) = d.ret {
        classify_ty(doc, r, out);
    }
    if let Some(b) = d.body {
        classify_block(doc, b, out);
    }
}

/// `pub? enum Name { A, B }` — the enum's own name plus its members,
/// each at its recorded span
fn classify_enum(doc: &Doc, d: &EnumNode, out: &mut Vec<(Span, TokenType)>) {
    let ast = doc.ast();
    emit(doc.text(d.name.span), d.name.span, TokenType::Enum, out);
    for m in &d.members {
        let rut_ast::MemberRef::Member(h) = m else {
            continue; // the recovery slot carries no name
        };
        let md = h.get(ast);
        emit(
            doc.text(md.name.span),
            md.name.span,
            TokenType::EnumMember,
            out,
        );
    }
}

/// use names classify best-effort by the capitalization law until real
/// resolution (M2): the path segments read as their heads (lowercase =
/// a module → namespace, capitalized = a type), the imported names as
/// the leaf members (capitalized = a type, lowercase = a function)
fn classify_use(doc: &Doc, d: &UseNode, out: &mut Vec<(Span, TokenType)>) {
    for n in &d.path {
        let s = doc.text(n.span);
        let ty = if is_cap(s) {
            TokenType::Type
        } else {
            TokenType::Namespace
        };
        emit(s, n.span, ty, out);
    }
    for n in &d.names {
        let s = doc.text(n.span);
        let ty = if is_cap(s) {
            TokenType::Type
        } else {
            TokenType::Function
        };
        emit(s, n.span, ty, out);
    }
}

fn classify_members(
    doc: &Doc,
    fields: &[FieldRef],
    methods: &[MethodRef],
    out: &mut Vec<(Span, TokenType)>,
) {
    classify_fields(doc, fields, out);
    classify_methods(doc, methods, out);
}

fn classify_fields(doc: &Doc, fields: &[FieldRef], out: &mut Vec<(Span, TokenType)>) {
    let ast = doc.ast();
    for f in fields {
        let FieldRef::Field(h) = f else {
            continue; // the recovery slot carries no name
        };
        let d: &FieldDeclNode = h.get(ast);
        emit(doc.text(d.name.span), d.name.span, TokenType::Property, out);
        classify_ty(doc, d.ty, out);
        if let Some(init) = d.init {
            classify_expr(doc, init, out);
        }
    }
}

fn classify_methods(doc: &Doc, methods: &[MethodRef], out: &mut Vec<(Span, TokenType)>) {
    let ast = doc.ast();
    for m in methods {
        let MethodRef::Method(h) = m else {
            continue;
        };
        let d: &MethodDeclNode = h.get(ast);
        emit(doc.text(d.name.span), d.name.span, TokenType::Method, out);
        for (_, b) in &d.bounds {
            classify_ty(doc, *b, out);
        }
        classify_params(doc, &d.params, out);
        if let Some(r) = d.ret {
            classify_ty(doc, r, out);
        }
        if let Some(body) = d.body {
            classify_block(doc, body, out);
        }
    }
}

/// params of a fn/method/lambda — `self` is token-classified as a
/// keyword everywhere it appears
fn classify_params(doc: &Doc, params: &[ParamRef], out: &mut Vec<(Span, TokenType)>) {
    let ast = doc.ast();
    for p in params {
        let ParamRef::Param(h) = p else {
            continue;
        };
        let d = h.get(ast);
        emit(
            doc.text(d.name.span),
            d.name.span,
            TokenType::Parameter,
            out,
        );
        if let Some(t) = d.ty {
            classify_ty(doc, t, out);
        }
    }
}

fn classify_stmt(doc: &Doc, s: StmtRef, out: &mut Vec<(Span, TokenType)>) {
    let ast = doc.ast();
    match s {
        StmtRef::Let(h) => {
            let d = h.get(ast);
            emit(doc.text(d.name.span), d.name.span, TokenType::Variable, out);
            if let Some(t) = d.ty {
                classify_ty(doc, t, out);
            }
            classify_expr(doc, d.init, out);
        }
        StmtRef::ForOf(h) => {
            let d = h.get(ast);
            emit(doc.text(d.var.span), d.var.span, TokenType::Variable, out);
            classify_expr(doc, d.iter, out);
            classify_block(doc, d.body, out);
        }
        StmtRef::ForC(h) => {
            let d = h.get(ast);
            emit(doc.text(d.var.span), d.var.span, TokenType::Variable, out);
            classify_expr(doc, d.init, out);
            classify_expr(doc, d.cond, out);
            classify_expr(doc, d.update, out);
            classify_block(doc, d.body, out);
        }
        StmtRef::If(h) => {
            let d = h.get(ast);
            classify_expr(doc, d.cond, out);
            classify_block(doc, d.then, out);
            match d.els {
                Some(ElseBranch::If(h)) => classify_stmt(doc, StmtRef::If(h), out),
                Some(ElseBranch::Block(b)) => classify_block(doc, b, out),
                None => {}
            }
        }
        StmtRef::While(h) => {
            let d = h.get(ast);
            classify_expr(doc, d.cond, out);
            classify_block(doc, d.body, out);
        }
        StmtRef::When(h) => {
            let d = h.get(ast);
            classify_expr(doc, d.scrut, out);
            for a in &d.arms {
                let arm = a.get(ast);
                for p in &arm.pats {
                    classify_pat(doc, *p, out);
                }
                classify_expr(doc, arm.body, out);
            }
        }
        StmtRef::Return(h) => {
            if let Some(v) = h.get(ast).value {
                classify_expr(doc, v, out);
            }
        }
        StmtRef::Expr(e) => classify_expr(doc, e, out),
        StmtRef::Break(_) | StmtRef::Continue(_) | StmtRef::Error(_) => {}
    }
}

fn classify_block(doc: &Doc, b: Handle<rut_ast::BlockNode>, out: &mut Vec<(Span, TokenType)>) {
    let ast = doc.ast();
    let d = b.get(ast);
    for s in &d.stmts {
        classify_stmt(doc, *s, out);
    }
    if let Some(t) = d.tail {
        classify_expr(doc, t, out);
    }
}

fn classify_ty(doc: &Doc, t: TyRef, out: &mut Vec<(Span, TokenType)>) {
    let ast = doc.ast();
    match t {
        // path segments appear in source order; generic args are their
        // own type slots and classify themselves
        TyRef::Path(h) => {
            let d = h.get(ast);
            classify_path_segs(doc, &d.segs, out, TypeRule::Type);
        }
        // `Self` — the tree's own kind: the position classifies from
        // the node (the type spelling reads as a type everywhere)
        TyRef::Self_(h) => out.push((h.get(ast).span, TokenType::Type)),
        TyRef::Fn(h) => {
            let d = h.get(ast);
            for p in &d.params {
                classify_ty(doc, *p, out);
            }
            // an omitted return is STRUCTURE (`None`) — no synthesized
            // nil segment exists to classify
            if let Some(r) = d.ret {
                classify_ty(doc, r, out);
            }
        }
        TyRef::Opt(h) => classify_ty(doc, h.get(ast).inner, out),
        TyRef::Array(h) => classify_ty(doc, h.get(ast).elem, out),
        TyRef::Tuple(h) => {
            for e in &h.get(ast).elems {
                classify_ty(doc, *e, out);
            }
        }
        TyRef::Union(h) => {
            for e in &h.get(ast).elems {
                classify_ty(doc, *e, out);
            }
        }
        // the `typeof` word rides the token layer; the operand
        // expression classifies as its own nodes
        TyRef::Error(_) => {}
    }
}

fn classify_pat(doc: &Doc, p: PatRef, out: &mut Vec<(Span, TokenType)>) {
    let ast = doc.ast();
    match p {
        // path segments in order — the last names the member, the rest the
        // type it rides on (`Color.Red`, `Option<T>.Some`)
        PatRef::Path(h) => {
            let d = h.get(ast);
            classify_path_segs(doc, &d.segs, out, TypeRule::EnumLast);
        }
        PatRef::Lit(h) => classify_expr(doc, h.get(ast).expr, out),
        PatRef::Wild(_) | PatRef::Else(_) | PatRef::Error(_) => {}
    }
}

fn classify_expr(doc: &Doc, e: ExprRef, out: &mut Vec<(Span, TokenType)>) {
    let ast = doc.ast();
    match e {
        // `self` — the receiver — and the `Self` type spelling: the
        // tree's own kinds, classified from the node (the AST pass
        // runs after the token pass, so its struct stands here)
        ExprRef::Self_(h) => {
            let d = h.get(ast);
            let ty = if d.is_ty {
                TokenType::Type
            } else {
                TokenType::Keyword
            };
            out.push((d.span, ty));
        }
        // `d.draw(g)`, `Box.from(..)` — the name trails its receiver
        ExprRef::Method(h) => {
            let d = h.get(ast);
            if let Some(n) = d.member {
                emit(doc.text(n.span), n.span, TokenType::Method, out);
            }
            classify_expr(doc, d.recv, out);
            for a in &d.args {
                classify_expr(doc, *a, out);
            }
            for g in &d.generics {
                classify_ty(doc, *g, out);
            }
        }
        ExprRef::Field(h) => {
            let d = h.get(ast);
            emit(doc.text(d.name.span), d.name.span, TokenType::Property, out);
            classify_expr(doc, d.recv, out);
        }
        // record entries: a data field label (`Point { x: 1 }`), or the
        // written key expression when the key is not a bare name
        ExprRef::Record(h) => {
            let d = h.get(ast);
            for fi in &d.fields {
                match fi.field {
                    Some(f) => emit(doc.text(f.span), f.span, TokenType::Property, out),
                    None => classify_expr(doc, fi.key, out),
                }
                classify_expr(doc, fi.value, out);
            }
            classify_ty(doc, d.ty, out);
        }
        // `::` value paths (`Color::Red`, `layout::mk`, `i32::abs`) —
        // the name-resolution law: interior segments are module/type
        // heads, the leaf is the member. Value access after `.` rides
        // Field/Method instead, so a `::` path never colors a property
        ExprRef::Path(h) => {
            let d = h.get(ast);
            classify_path_segs(doc, &d.segs, out, TypeRule::Value);
            for seg in &d.segs {
                for g in &seg.generics {
                    classify_ty(doc, *g, out);
                }
            }
        }
        // a bare call `name(args)` colors its callee as a function (free
        // fns and fn-typed locals read alike); casts `x as i32` keep
        // their type color via the primitive guard below. The callee
        // walks FIRST — its lone-seg path pushes `variable` at the same
        // start, and the call's `function` push must land last to win
        // the equal-start tie (the flat-arena order this replaces)
        ExprRef::Call(h) => {
            let d = h.get(ast);
            classify_expr(doc, d.callee, out);
            for a in &d.args {
                classify_expr(doc, *a, out);
            }
            if let ExprRef::Path(ph) = d.callee {
                let pd = ph.get(ast);
                if pd.segs.len() == 1 {
                    let name = doc.text(pd.segs[0].name.span);
                    if !is_primitive_ty(name) {
                        emit(name, pd.segs[0].name.span, TokenType::Function, out);
                    }
                }
            }
        }
        ExprRef::Block(h) => classify_block(doc, h, out),
        ExprRef::Lambda(h) => {
            let d = h.get(ast);
            classify_params(doc, &d.params, out);
            if let Some(r) = d.ret {
                classify_ty(doc, r, out);
            }
            classify_expr(doc, d.body, out);
        }
        // f-string holes are real expression slots — they classify in
        // place (the hole's own recorded spans tile inside the literal)
        ExprRef::FStr(h) => {
            let d = h.get(ast);
            for part in &d.parts {
                if let rut_ast::FPartAst::Hole(e) = part {
                    classify_expr(doc, *e, out);
                }
            }
        }
        ExprRef::Index(h) => {
            let d = h.get(ast);
            classify_expr(doc, d.recv, out);
            classify_expr(doc, d.idx, out);
        }
        ExprRef::Unary(h) => classify_expr(doc, h.get(ast).expr, out),
        ExprRef::Binary(h) => {
            let d = h.get(ast);
            classify_expr(doc, d.lhs, out);
            classify_expr(doc, d.rhs, out);
        }
        ExprRef::Assign(h) => {
            let d = h.get(ast);
            classify_expr(doc, d.target, out);
            classify_expr(doc, d.value, out);
        }
        ExprRef::Tuple(h) => {
            for e in &h.get(ast).elems {
                classify_expr(doc, *e, out);
            }
        }
        ExprRef::ArrayLit(h) => {
            for e in &h.get(ast).elems {
                classify_expr(doc, *e, out);
            }
        }
        ExprRef::ArrayRepeat(h) => {
            let d = h.get(ast);
            classify_expr(doc, d.value, out);
            classify_expr(doc, d.count, out);
        }
        ExprRef::WhenExpr(h) => {
            let d = h.get(ast);
            classify_expr(doc, d.scrut, out);
            for a in &d.arms {
                let arm = a.get(ast);
                for p in &arm.pats {
                    classify_pat(doc, *p, out);
                }
                classify_expr(doc, arm.body, out);
            }
        }
        ExprRef::If(h) => {
            let d = h.get(ast);
            classify_expr(doc, d.cond, out);
            classify_block(doc, d.then, out);
            match d.els {
                Some(ElseBranch::If(ih)) => {
                    // `else if` links hold if STATEMENTS: flattened —
                    // each link's condition and block join the walk
                    let mut link = Some(ih);
                    while let Some(i) = link {
                        let nd = i.get(ast);
                        classify_expr(doc, nd.cond, out);
                        classify_block(doc, nd.then, out);
                        match nd.els {
                            Some(ElseBranch::If(next)) => link = Some(next),
                            Some(ElseBranch::Block(b)) => {
                                classify_block(doc, b, out);
                                break;
                            }
                            None => break,
                        }
                    }
                }
                Some(ElseBranch::Block(b)) => classify_block(doc, b, out),
                None => {}
            }
        }
        ExprRef::Await(h) => classify_expr(doc, h.get(ast).expr, out),
        ExprRef::Assert(h) => classify_expr(doc, h.get(ast).expr, out),
        ExprRef::AsyncBlock(h) => classify_block(doc, h.get(ast).body, out),
        ExprRef::Cast(h) => {
            let d = h.get(ast);
            classify_expr(doc, d.expr, out);
            classify_ty(doc, d.ty, out);
        }
        // the `typeid` word rides the token layer (a reserved keyword
        // is token-owned); the type operand classifies
        ExprRef::Typeid(h) => classify_ty(doc, h.get(ast).ty, out),
        // literals and paths' leaves carry no child slots to walk
        ExprRef::Lit(_) | ExprRef::Error(_) => {}
    }
}

/// How the segments of a path classify.
#[derive(Clone, Copy, PartialEq)]
enum TypeRule {
    /// every segment is a type (type positions)
    Type,
    /// last segment names an enum member (patterns)
    EnumLast,
    /// value position over a `::` chain — the resolution law's
    /// capitalization reading: interior segments are name-resolution
    /// heads (a lowercase head is a module, never a local; a
    /// capitalized one a type), the leaf is the member (capitalized =
    /// enum member/static, lowercase = the head's fn/const; a lone
    /// lowercase seg is a local read). A property never appears here —
    /// `.` spells value access
    Value,
}

/// Emit each segment at its recorded `name_span`, in source order.
/// Segments the token layer already owns by text (the keywords) do not
/// emit — their token struct stands; the `Self` segments are the tree's
/// own kinds and classify through the capitalization law like any head.
fn classify_path_segs(
    doc: &Doc,
    segs: &[rut_ast::PathSeg],
    out: &mut Vec<(Span, TokenType)>,
    rule: TypeRule,
) {
    let n = segs.len();
    for (i, seg) in segs.iter().enumerate() {
        let s = doc.text(seg.name.span);
        if owned_by_tokens(s) {
            continue; // the token layer's struct stands
        }
        let ty = match rule {
            TypeRule::Type => TokenType::Type,
            TypeRule::EnumLast => {
                if i + 1 == n {
                    TokenType::EnumMember
                } else {
                    TokenType::Type
                }
            }
            TypeRule::Value => value_seg_class(s, i, n),
        };
        out.push((seg.name.span, ty));
    }
}

/// One `::` path segment in value position. Interior segments are the
/// resolution heads: capitalized = a type/enum head, lowercase = a
/// module head (the `namespace` struct — never a local variable). The
/// leaf is the member reached through the head: capitalized = an enum
/// member/static/const, lowercase = the head's fn (a lone lowercase seg
/// is a local read; call sites confirm with the function color). A
/// multi-seg `::` path never yields `property` or bare-`variable`
/// colors — that would read `.` value access into name resolution.
fn value_seg_class(s: &str, i: usize, n: usize) -> TokenType {
    // primitives stay types at every position — the cast family
    // `x as i32` reads as a type operation, the associated-fn head
    // `i32::abs` as a type's member lane
    if is_primitive_ty(s) {
        return TokenType::Type;
    }
    if i + 1 == n {
        if is_cap(s) {
            TokenType::EnumMember
        } else if n == 1 {
            TokenType::Variable
        } else {
            TokenType::Function
        }
    } else if is_cap(s) {
        TokenType::Type
    } else {
        TokenType::Namespace
    }
}
