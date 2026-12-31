//! Display-side type inference — the resolver family's inference half:
//! surface only what the AST + these heuristics derive, never wire
//! rut-compiler in. `init_ty`'s three shapes (`Type.new(..)`, struct
//! literals, string literals) extend to what the survey §4.1 names:
//! field reads, unique fn-call results, chained method calls via ret
//! types, indexing, casts, and the literal defaults (unsuffixed ints
//! are `int32`, unsuffixed floats take the `float32` default). Names resolve
//! through `Doc::bindings()` (read internally — callers never run the
//! pass); an un-annotated binding's type consults its recorded init.
//! A miss is `None` — never wrong text.
//!
//! Every answer is a [`Ty`](super::ty::Ty) — the verbatim spelling
//! beside the shape read off the tree (L4); substitution and the
//! structural match walk the shape, never the text.
//!
//! The Future family types here too, text-level rules mirroring the
//! engine's own laws (real typing stays rut-compiler's lane): a call to an
//! `async` fn answers `Future<R>` (`R` = written ret, `nil` when
//! unwritten — the sugar law), an `async { }` block mints
//! `Future<T>` (T from the body's valued returns, the engine's founds
//! law), and `await e` unwraps a head that is EXACTLY `Future` (the
//! `compile_await` law — no `?` peel, an optional future is not
//! awaitable). Call sites price the ret through a first-order
//! substitution (spelled generics + declared-vs-inferred argument
//! matching over the shape); residual type variables are silence,
//! never `: T` text.

use crate::doc::is_cap;
use crate::doc::IntSuffix;
use rut_ast::lexer::MAX_DEPTH;
use rut_ast::{
    Ast, BinOp, BindKind, Binding, BlockNode, ElseBranch, ExprRef, Handle, Lit, PathSeg, SelfNode,
    StmtRef, TyRef,
};

use rut_ast::sym;

use crate::resolve::MemberTarget;
use crate::world::ty::{bind_var, well_known, Shape, Ty, TyForm};
use crate::world::views::FnView;
use crate::world::File;

/// the type an expression suggests, as display text. `home` is the
/// document whose bindings resolve the walk's names (the doc the expr
/// lives in); `idxs` the file window the member/module-const lanes read.
/// one qualified-lane hit — the module-namespace lane's answer keyed
/// by ladder: a VALUE ladder query answers the callee fn view (`m::mk`
/// prices the call through its written ret); a TYPE ladder query
/// answers the declaring view's bare name (`m::Counter` names the
/// type the member chain resolves)
pub(crate) enum QualHit<'a> {
    Fn(crate::world::views::FnView<'a>),
    Ty(Ty),
}

pub(crate) fn expr_ty<'a>(
    home: &File,
    idxs: &[&'a File],
    e: ExprRef,
    qual: &impl Fn(&[rut_ast::IdentId], bool) -> Option<QualHit<'a>>,
) -> Option<Ty> {
    expr_ty_at(home, idxs, e, qual, 0)
}

fn expr_ty_at<'a>(
    home: &File,
    idxs: &[&'a File],
    e: ExprRef,
    qual: &impl Fn(&[rut_ast::IdentId], bool) -> Option<QualHit<'a>>,
    depth: u32,
) -> Option<Ty> {
    if depth >= MAX_DEPTH {
        return None;
    }
    let ast = home.doc.ast();
    match e {
        // the literal defaults are the engine's own law
        ExprRef::Lit(h) => match &h.get(ast).lit {
            Lit::Str(_) | Lit::RawStr(_) => Some(Ty::named_wk("string")),
            Lit::Bool(_) => Some(Ty::named_wk("boolean")),
            Lit::Int(_, sfx) => Some(Ty::named_wk(sfx.map(int_suffix).unwrap_or("int32"))),
            Lit::Float(_, sfx) => Some(Ty::named_wk(sfx.map(float_suffix).unwrap_or("float32"))),
            Lit::Nil => None,
        },
        ExprRef::FStr(_) => Some(Ty::named_wk("string")),
        // `self` — the receiver: the enclosing type (the walk's own
        // law), HOME-scoped — the only file whose spans index the
        // token's offsets
        ExprRef::Self_(h) => {
            let d: &SelfNode = h.get(ast);
            super::enclosing_type(std::iter::once(home), d.span.lo)
                .map(|t| Ty::named(t.ident(), t.name().to_string()))
        }
        ExprRef::Path(h) => {
            let segs = &h.get(ast).segs;
            path_ty(home, idxs, h.span(ast).lo, segs, qual, depth + 1)
        }
        ExprRef::Call(h) => {
            let d = h.get(ast);
            call_ty(home, idxs, ast, d.callee, &d.args, qual, depth + 1)
        }
        ExprRef::Method(h) => {
            let d = h.get(ast);
            let member = d.member?;
            if home.doc.text(member.span) == "new" {
                // `Type.new(..)` — the original init_ty shape
                if let ExprRef::Path(ph) = d.recv {
                    return ph
                        .get(ast)
                        .segs
                        .first()
                        .map(|s| Ty::named(s.name.ident, home.doc.text(s.name.span)));
                }
                return None;
            }
            let ty = expr_ty_at(home, idxs, d.recv, qual, depth + 1)?;
            member_ret(
                home,
                idxs,
                ast,
                &ty,
                member.ident,
                &d.generics,
                &d.args,
                qual,
                depth + 1,
            )
        }
        ExprRef::Field(h) => {
            let d = h.get(ast);
            let ty = expr_ty_at(home, idxs, d.recv, qual, depth + 1)?;
            let out = field_ty(idxs, ty.head_ident()?, d.name.ident)?;
            // a QUALIFIED field type (`c: m::Counter`): the type
            // ladder's qualified lane names the declaring view — the
            // bare name the member chain then resolves
            if let Shape::Named { segs, .. } = &out.shape {
                if segs.len() >= 2 {
                    if let Some(QualHit::Ty(name)) = qual(segs, true) {
                        return Some(name);
                    }
                }
            }
            Some(out)
        }
        ExprRef::Index(h) => {
            let d = h.get(ast);
            let recv = expr_ty_at(home, idxs, d.recv, qual, depth + 1)?;
            let recv = canonical_in(idxs, recv);
            // the builtin table's read is `?V` — NOT the sequence
            // element rule (`map<K, V>`'s first argument is the KEY,
            // never the read's answer)
            if let Some((_, v)) = recv.map_pair() {
                return Some(Ty {
                    text: format!("?{}", v.text),
                    shape: Shape::Opt(Box::new(v.clone())),
                });
            }
            recv.first_arg().cloned()
        }
        ExprRef::Record(h) => Some(Ty::of(home, h.get(ast).ty)),
        ExprRef::Tuple(h) => {
            let elems = &h.get(ast).elems;
            let parts: Option<Vec<Ty>> = elems
                .iter()
                .map(|&e| expr_ty_at(home, idxs, e, qual, depth + 1))
                .collect();
            parts.map(|p| Ty {
                text: format!(
                    "({})",
                    p.iter()
                        .map(|t| t.text.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                shape: Shape::Tuple(p),
            })
        }
        ExprRef::ArrayLit(h) => h
            .get(ast)
            .elems
            .first()
            .and_then(|&e| expr_ty_at(home, idxs, e, qual, depth + 1))
            .map(|t| Ty {
                text: format!("[{}]", t.text),
                shape: Shape::Array(Box::new(t)),
            }),
        ExprRef::ArrayRepeat(h) => {
            let d = h.get(ast);
            expr_ty_at(home, idxs, d.value, qual, depth + 1).map(|t| Ty {
                text: format!("[{}]", t.text),
                shape: Shape::Array(Box::new(t)),
            })
        }
        ExprRef::Cast(h) => Some(Ty::of(home, h.get(ast).ty)),
        ExprRef::Binary(h) => {
            let d = h.get(ast);
            match d.op {
                BinOp::Eq
                | BinOp::Ne
                | BinOp::Lt
                | BinOp::Gt
                | BinOp::Le
                | BinOp::Ge
                | BinOp::And
                | BinOp::Or => Some(Ty::named_wk("boolean")),
                // same-type arithmetic; the left operand decides
                _ => expr_ty_at(home, idxs, d.lhs, qual, depth + 1)
                    .or_else(|| expr_ty_at(home, idxs, d.rhs, qual, depth + 1)),
            }
        }
        // `await e` = unwrap: e's type head EXACTLY `Future` → the
        // first generic argument (the engine's `compile_await` law).
        // STRICT: the head is read WITHOUT the `?` peel — the engine
        // rejects awaiting an optional future, so `?Future<..>` stays
        // a miss; a non-Future is a miss too (never wrong text)
        ExprRef::Await(h) => {
            let t = expr_ty_at(home, idxs, h.get(ast).expr, qual, depth + 1)?;
            // an `Opt` spells `?..` — never exactly `Future`
            if t.opt_inner().is_some() {
                return None;
            }
            if t.head_ident() != Some(sym::FUTURE) {
                return None;
            }
            t.first_arg().cloned()
        }
        // the assert `e!` peels ONE `?` layer: `?T` → `T`, `??T` → `?T`
        // (the engine's `deref_one` law). A non-Opt operand is a miss —
        // never wrong text
        ExprRef::Assert(h) => {
            let t = expr_ty_at(home, idxs, h.get(ast).expr, qual, depth + 1)?;
            t.opt_inner().cloned()
        }
        // `async { .. }` mints `Future<T>` — the engine's
        // `compile_async_block` law. T is the body's answer: the first
        // valued `return` (the compiler records each return's found
        // type and unifies them), else `nil`. A TAIL expression has NO
        // engine counterpart — the compiler compiles and DISCARDS it
        // (no answer-field write), so a tail-only block answers
        // `Future<nil>` exactly like the engine
        ExprRef::AsyncBlock(h) => {
            let t = first_return(ast, h.get(ast).body, depth + 1)
                .and_then(|e| expr_ty_at(home, idxs, e, qual, depth + 1));
            Some(future_ty(t.unwrap_or_else(|| Ty::named_wk("nil"))))
        }
        _ => None,
    }
}

/// a binding row's type, declared-or-inferred: the WRITTEN annotation
/// (the verbatim span join beside the tree's shape), else the recorded
/// init through the resolver over `idxs` (the window the caller rides
/// — the old pass inferred against the whole chain). THE row pricer —
/// every read of a declared name rides it (expression path reads, the
/// world-shaped adapter in `member.rs`, the typeDefinition lane), so
/// the row laws live here, once:
/// - a DESTRUCTURED row prices as its positional tuple element — a
///   literal tuple init answers per element (each expr priced on its
///   own: the tuple's whole-type inference is all-or-nothing, one
///   miss would sink its siblings), any other init through its
///   inferred tuple TYPE — never the whole tuple;
/// - a loop var prices as its iterated ELEMENT (`[Point]` iterates
///   `Point`, the survey's for-of rule), the whole type only when the
///   iterated spelling has no element to take.
///
/// `None` when nothing derives — never wrong text.
pub(crate) fn binding_ty<'a>(
    home: &File,
    idxs: &[&'a File],
    b: &Binding,
    qual: &impl Fn(&[rut_ast::IdentId], bool) -> Option<QualHit<'a>>,
) -> Option<Ty> {
    binding_ty_at(home, idxs, b, qual, 0)
}

fn binding_ty_at<'a>(
    home: &File,
    idxs: &[&'a File],
    b: &Binding,
    qual: &impl Fn(&[rut_ast::IdentId], bool) -> Option<QualHit<'a>>,
    depth: u32,
) -> Option<Ty> {
    if depth >= MAX_DEPTH {
        return None;
    }
    if let Some(sp) = b.ty_span {
        return Some(Ty::of_annotation(home, sp));
    }
    let init = b.init?;
    if let Some(i) = b.destructure_index {
        // sub-lane 1 — a LITERAL tuple answers per element: each expr
        // priced on its own (the whole-tuple inference is
        // all-or-nothing — `let (a, b) = (1, mystery());` would sink
        // `a`'s hint with `b`'s miss if priced as one tuple)
        if let ExprRef::Tuple(th) = init {
            let ast = home.doc.ast();
            if let Some(&elem) = th.get(ast).elems.get(i) {
                return expr_ty_at(home, idxs, elem, qual, depth + 1);
            }
        }
        // sub-lane 2 — any OTHER init answers through its inferred
        // tuple TYPE: the call's written ret, the awaited future's
        // payload, a cast, a field read — whatever prices the init
        let ty = canonical_in(idxs, expr_ty_at(home, idxs, init, qual, depth + 1)?);
        // a for-of over the builtin table destructures the entry pair
        // (`for (const (k, v) of t)`), never a tuple the table spells
        if matches!(b.kind, BindKind::IterVar) {
            if let Some((k, v)) = ty.map_pair() {
                return match i {
                    0 => Some(k.clone()),
                    1 => Some(v.clone()),
                    _ => None,
                };
            }
        }
        if let Shape::Tuple(elems) = ty.shape {
            return elems.into_iter().nth(i);
        }
        // a destructured row prices its element or nothing — never
        // the whole tuple (arity overflow, non-tuple init)
        return None;
    }
    let ty = canonical_in(idxs, expr_ty_at(home, idxs, init, qual, depth + 1)?);
    if matches!(b.kind, BindKind::IterVar) {
        // a for-of over the builtin table binds the entry PAIR
        // (`for (const p of t)` → `(K, V)`), a sequence its element
        if let Some((k, v)) = ty.map_pair() {
            return Some(Ty {
                text: format!("({}, {})", k.text, v.text),
                shape: Shape::Tuple(vec![k.clone(), v.clone()]),
            });
        }
        if let Some(elem) = ty.first_arg() {
            return Some(elem.clone());
        }
    }
    Some(ty)
}

/// a `::` path names a module-qualified member: an enum-member value
/// (`Color::Red` — the head IS the value's type), a namespace/type
/// head's fn or const (a call site resolves through `call_ty`), or a
/// plain local read (the lone-seg tail). Value access after `.` rides
/// `ExprRef::Field` — those resolve as field-of-field reads through
/// the bindings, never here
fn path_ty<'a>(
    home: &File,
    idxs: &[&'a File],
    pos: u32,
    segs: &[PathSeg],
    qual: &impl Fn(&[rut_ast::IdentId], bool) -> Option<QualHit<'a>>,
    depth: u32,
) -> Option<Ty> {
    if depth >= MAX_DEPTH {
        return None;
    }
    let head = segs.first()?.name;
    let text = home.doc.text(head.span);
    if segs.len() >= 2 {
        // a RESOLVED head leads the walk — a binding head before `::`
        // is not a name-resolution shape (locals are not namespaces),
        // so this answers only when the head really binds a type text
        let head_ty = rut_ast::resolve_binding(home.doc.bindings(), pos, head.ident)
            .and_then(|b| binding_ty_at(home, idxs, b, qual, depth + 1))
            .or_else(|| {
                // a capitalized head is the type itself (`Color::Red`)
                is_cap(text).then(|| Ty::named(head.ident, text.to_string()))
            });
        if let Some(start) = head_ty {
            let mut cur = start;
            for (i, seg) in segs[1..].iter().enumerate() {
                match field_ty(idxs, cur.head_ident()?, seg.name.ident) {
                    Some(t) => cur = t,
                    // the member-value law: `T::m` is the member's
                    // function pointer, not a field
                    None if i + 1 == segs.len() - 1 => {
                        return member_value_ty(idxs, cur.head_ident()?, seg.name.ident);
                    }
                    None => return None,
                }
            }
            return Some(cur);
        }
        return None;
    }
    let own = rut_ast::resolve_binding(home.doc.bindings(), pos, head.ident)
        .and_then(|b| binding_ty_at(home, idxs, b, qual, depth + 1));
    own.or_else(|| {
        module_const_ty_at(idxs.iter().copied(), head.ident, depth + 1).and_then(|t| {
            // the module-const receiver keys the HEAD only (a computed
            // head keys a name, never the qualified walk)
            t.head_ident().map(|_| t)
        })
    })
}

/// `f(..)` — a free fn's declared ret: a bare callee resolves through
/// the hook first (the file scope — what the queried file binds), the
/// window's unique match only otherwise (ambiguity is a miss, never a
/// wrong type). No struct call form exists (the mint died with the
/// positional grammar; v31 retired the designation), so a capitalized
/// callee types nothing.
fn call_ty<'a>(
    home: &File,
    idxs: &[&'a File],
    ast: &Ast,
    callee: ExprRef,
    args: &[ExprRef],
    qual: &impl Fn(&[rut_ast::IdentId], bool) -> Option<QualHit<'a>>,
    depth: u32,
) -> Option<Ty> {
    if depth >= MAX_DEPTH {
        return None;
    }
    if let ExprRef::Path(h) = callee {
        let pos = h.span(ast).lo;
        let segs = &h.get(ast).segs;
        if segs.len() == 1 {
            // a local of fn type shadows the file scope (the layer law)
            if let Some(b) = rut_ast::resolve_binding(home.doc.bindings(), pos, segs[0].name.ident)
            {
                if let Some(t) = binding_ty_at(home, idxs, b, qual, depth + 1) {
                    if let Shape::Fn { ret, .. } = t.shape {
                        return Some(*ret);
                    }
                }
            }
            // the ONE home first: what the QUERIED FILE binds by this
            // name (its own decl, a use leaf, the ambient rows)
            // — the flat unique-match below is the hook-less callers'
            // window only
            if let Some(QualHit::Fn(fv)) = qual(&[segs[0].name.ident], false) {
                return call_ret(
                    home,
                    idxs,
                    ast,
                    &fv,
                    fv.ret(),
                    &[],
                    &segs[0].generics,
                    args,
                    qual,
                    depth + 1,
                );
            }
            // the unique free fn by name over the inference window (the
            // one law beside the member law, the window-shaped adapter):
            // ambiguity is a miss, never a wrong type
            if let Some(fv) = super::unique_free_fn_in(idxs.iter().copied(), segs[0].name.ident) {
                return call_ret(
                    home,
                    idxs,
                    ast,
                    &fv,
                    fv.ret(),
                    &[],
                    &segs[0].generics,
                    args,
                    qual,
                    depth + 1,
                );
            }
            return None;
        }
        if segs.len() == 2 {
            // `Type::new(..)` — the two-seg shape IS the head's type;
            // the args ride whichever seg the tree recorded them on
            // (the head, in the `HashMap::<int32, string>::new(..)` spelling
            // the parser's PathGen staging builds)
            if home.doc.text(segs[1].name.span) == "new" {
                return Some(
                    segs.iter()
                        .find(|s| !s.generics.is_empty())
                        .map(|s| written_arg_ty(home, ast, s.name, &s.generics))
                        .unwrap_or_else(|| {
                            Ty::named(
                                segs[0].name.ident,
                                home.doc.text(segs[0].name.span).to_string(),
                            )
                        }),
                );
            }
            // `Bar::g(..)` — the unbound member applied to the receiver
            let ty_head = segs[0].name.ident;
            let member = segs[1].name.ident;
            if let Some(f) = super::member_callee_in(idxs.iter().copied(), ty_head, member)
                .and_then(super::callee_fn_view)
            {
                // an unresolved struct binder or a bare generic member
                // would be wrong text — misses, never guesses
                if head_is_generic(idxs, ty_head)
                    || (!f.generics().is_empty() && segs[1].generics.len() != f.generics().len())
                {
                    return None;
                }
                // the receiver is argument 1 of the unbound form; the
                // declared parameters align after it
                let call_args = if f.takes_self() {
                    args.get(1..).unwrap_or(&[])
                } else {
                    args
                };
                if let Some(t) = member_ret(
                    home,
                    idxs,
                    ast,
                    &Ty::named(
                        segs[0].name.ident,
                        home.doc.text(segs[0].name.span).to_string(),
                    ),
                    member,
                    &segs[1].generics,
                    call_args,
                    qual,
                    depth + 1,
                ) {
                    return Some(t);
                }
            }
        }
        // `m::mk(..)` — a module-qualified callee: the namespace lane
        // resolves it (the ONE home — the collection's
        // `qualified_scope`), the
        // written ret prices the call (the async/Self handling rides
        // [`call_ret`])
        let seg_names: Vec<rut_ast::IdentId> = segs.iter().map(|s| s.name.ident).collect();
        if let Some(QualHit::Fn(fv)) = qual(&seg_names, false) {
            return call_ret(
                home,
                idxs,
                ast,
                &fv,
                fv.ret(),
                &[],
                &segs.last().expect("path has segments").generics,
                args,
                qual,
                depth + 1,
            );
        }
        return None;
    }
    None
}

/// the constructor-call type for `name::<args>` — the head name beside
/// each argument as the OWNING doc's verbatim slice (`Doc::text` over
/// the arg's span, trimmed) joined `, `; the shape is the tree's, so
/// the substitution can still see through it. Nested args (`Box<string>`)
/// ride their own spans by construction
fn written_arg_ty(home: &File, ast: &Ast, name: rut_ast::Name, args: &[TyRef]) -> Ty {
    let rendered: Vec<String> = args
        .iter()
        .map(|&a| home.doc.text(a.span(ast)).trim().to_string())
        .collect();
    let shape_args: Vec<Ty> = args.iter().map(|&a| Ty::of(home, a)).collect();
    let text = format!("{}<{}>", home.doc.text(name.span), rendered.join(", "));
    Ty {
        text,
        shape: Shape::Named {
            segs: vec![name.ident],
            texts: vec![home.doc.text(name.span).to_string()],
            args: shape_args,
        },
    }
}

/// a member call's ret on a receiver type — the callee door's
/// window-shaped adapter ([`super::member_callee_in`]) priced per arm:
/// a member declared in the type's own body answers with its DECLARED
/// signature (the ret from the owning view — `-> Self` already
/// resolved — and the substitution machinery over the `FnView` wrap),
/// an owner-matched method by [`call_ret`] (the substitution, then
/// the async wrap). The receiver canonicalizes aliases first (a
/// `type Ages = map<string, int32>` receiver is the table), and its
/// generic arguments feed the signature env (`map::<string, int32>::put`
/// binds the primitive's `K`/`V`). The door's answer is FINAL over the
/// member sweep — never a same-named method from another file leaks
/// through.
#[allow(clippy::too_many_arguments)] // the arity IS the resolver's shape — plumbing, not an API to nest
fn member_ret<'a>(
    home: &File,
    idxs: &[&'a File],
    ast: &Ast,
    recv: &Ty,
    member: rut_ast::IdentId,
    written: &[TyRef],
    args: &[ExprRef],
    qual: &impl Fn(&[rut_ast::IdentId], bool) -> Option<QualHit<'a>>,
    depth: u32,
) -> Option<Ty> {
    if depth >= MAX_DEPTH {
        return None;
    }
    let recv = canonical_in(idxs, recv.clone());
    let ty_id = recv.head_ident();
    let env = receiver_env(idxs, &recv, ty_id);
    match ty_id.and_then(|id| super::member_callee_in(idxs.iter().copied(), id, member))? {
        MemberTarget::StructMember(m)
        | MemberTarget::PrimitiveMember(m)
        | MemberTarget::IfaceMember(m) => {
            let f = FnView {
                file: m.file,
                h: m.h,
            };
            call_ret(
                home,
                idxs,
                ast,
                &f,
                m.ty(),
                &env,
                written,
                args,
                qual,
                depth + 1,
            )
        }
        MemberTarget::Method(f) => call_ret(
            home,
            idxs,
            ast,
            &f,
            f.ret(),
            &env,
            written,
            args,
            qual,
            depth + 1,
        ),
        // an enum variant is no callee — nothing to price
        MemberTarget::EnumMember(_) => None,
    }
}

/// the receiver's generic binding — the declaring type's declared
/// parameters zipped with the receiver's spelled arguments
/// (`map<string, int32>` + `K, V` → `K := string`, `V := int32`). A receiver
/// with no arguments or a kind declaring no parameters binds nothing.
/// The variables are the declared generics' ids (the ids compare).
fn receiver_env(
    idxs: &[&File],
    recv: &Ty,
    ty_id: Option<rut_ast::IdentId>,
) -> Vec<(rut_ast::IdentId, Ty)> {
    let args = recv.args();
    if args.is_empty() {
        return Vec::new();
    }
    let Some(view) = ty_id.and_then(|id| idxs.iter().copied().find_map(|f| f.ty(id))) else {
        return Vec::new();
    };
    view.generics()
        .into_iter()
        .zip(args.iter().cloned())
        .collect()
}

/// `T::m` — the member's unbound value: the receiver first, then the
/// declared parameters. An undeclared parameter type is a miss (never
/// wrong text); a `self` slot types as the head's own name. A generic
/// member (or a generic owner) is no monomorphic value — a miss too.
fn member_value_ty(
    idxs: &[&File],
    ty_id: rut_ast::IdentId,
    member: rut_ast::IdentId,
) -> Option<Ty> {
    let fv = match super::member_callee_in(idxs.iter().copied(), ty_id, member)? {
        // a body method (the member home) rides its own node
        MemberTarget::StructMember(m) => FnView {
            file: m.file,
            h: m.h,
        },
        MemberTarget::Method(f) => f,
        _ => return None, // a field / interface signature / enum variant is not a value
    };
    if !fv.generics().is_empty() || head_is_generic(idxs, ty_id) {
        return None;
    }
    let owner_id = fv.owner_ident()?;
    let owner = Ty::named(owner_id, fv.owner()?);
    let ret = fv.ret()?.subst_self(&owner);
    let ret = if fv.is_async() { future_ty(ret) } else { ret };
    let takes_self = fv.takes_self();
    let mut params = Vec::new();
    if takes_self {
        params.push(owner.clone());
    }
    for (i, p) in fv.param_tys().into_iter().enumerate() {
        if takes_self && i == 0 {
            continue; // the receiver slot, pushed above
        }
        params.push(p?.subst_self(&owner));
    }
    Some(Ty::fn_ty(params, ret))
}

/// does the head type spell generic parameters? Its concrete arguments
/// would be the head's (`Box::<int32>::get`); without a substitution here
/// the unresolved binder would be wrong text. The generic `map`
/// primitive counts too.
fn head_is_generic(idxs: &[&File], ty_id: rut_ast::IdentId) -> bool {
    idxs.iter()
        .copied()
        .find_map(|i| i.ty(ty_id))
        .is_some_and(|ty| !ty.generics().is_empty())
}

/// a callee fn view's ret at a call site — the written ret priced for
/// display. First-order substitution over the call site:
///
/// (a) the spelled call-site generics zip the decl's parameters
///     (`make::<int32>()` names `T := int32`);
/// (b) each declared param whose type mentions a variable
///     structurally matches the arg's inferred type — heads equal,
///     generic arity equal, non-var text equal (`Future<T>` vs
///     `Future<string>` → `T := string`; `[Future<T>]` vs `[Future<string>]` →
///     `T := string`; `?X` peels like `[X]`).
///
/// The ret substitutes under the map, then the RESIDUAL rule: a
/// variable still standing is silence — never `: T` text. Last the
/// async wrap: a call to an `async` fn answers `Future<R>` with `R`
/// the written ret, `nil` unwritten (the engine's sugar law); a plain
/// callee answers `R` (unwritten = a miss, nothing derives)
///
/// The ret is HANDED IN: a method hands its written ret, a member
/// declared in the type's own body the OWNING VIEW's answer
/// ([`MemberView::ty`](crate::world::views::MemberView::ty) — `-> Self`
/// already resolved to the declaring type, where the `FnView` wrap
/// alone would read a parent type body that is not there).
#[allow(clippy::too_many_arguments)] // the arity IS the resolver's shape — plumbing, not an API to nest
fn call_ret<'a>(
    home: &File,
    idxs: &[&'a File],
    ast: &Ast,
    f: &FnView,
    ret: Option<Ty>,
    env: &[(rut_ast::IdentId, Ty)],
    written: &[TyRef],
    args: &[ExprRef],
    qual: &impl Fn(&[rut_ast::IdentId], bool) -> Option<QualHit<'a>>,
    depth: u32,
) -> Option<Ty> {
    if depth >= MAX_DEPTH {
        return None;
    }
    let vars = f.generics();
    let mut map: Vec<(rut_ast::IdentId, Ty)> = env.to_vec();
    for (v, w) in vars.iter().zip(written.iter()) {
        // the call site's own spelling — the HOME doc's verbatim slice
        let text = home.doc.text(w.span(ast)).trim().to_string();
        if !text.is_empty() {
            let shape = Ty::of(home, *w).shape;
            bind_var(&mut map, *v, Ty { text, shape });
        }
    }
    // argument-driven matching: the receiver slot rides out (the args
    // never include `self`)
    let params = f.param_tys();
    let aligned = params.iter().skip(usize::from(f.takes_self()));
    for (p, a) in aligned.zip(args.iter()) {
        let Some(declared) = p else {
            continue;
        };
        if !declared.mentions_any(&vars) {
            continue;
        }
        let Some(inferred) = expr_ty_at(home, idxs, *a, qual, depth + 1) else {
            continue;
        };
        declared.unify(&inferred, &vars, &mut map);
    }
    let Some(ret) = ret else {
        // unwritten = `nil` (the engine's law) — only an async callee
        // answers it
        return f.is_async().then(|| future_ty(Ty::named_wk("nil")));
    };
    // an impl member's `Self` — nested under a wrapper too — names its
    // owner (the compiler's law)
    let ret = match f.owner_ident() {
        Some(owner_id) => ret.subst_self(&Ty::named(owner_id, f.owner().unwrap_or_default())),
        None => ret,
    };
    let priced = ret.subst(&map);
    if priced.mentions_any(&vars) {
        return None;
    }
    Some(if f.is_async() {
        future_ty(priced)
    } else {
        priced
    })
}

/// the async wrap — a call to an `async` fn (or an async block)
/// answers `Future<R>`, the head's spelling (the engine's sugar law)
fn future_ty(inner: Ty) -> Ty {
    let text = format!("Future<{}>", inner.text);
    Ty {
        text,
        shape: Shape::Named {
            segs: vec![well_known("Future")],
            texts: vec!["Future".to_string()],
            args: vec![inner],
        },
    }
}

// ---- the substitution's bookkeeping ----

// `bind_var` lives beside the shape walks it feeds (`world::ty`).

/// an async body's first valued `return`, source order — the compiler
/// records EVERY return's found type and unifies them into the
/// answer (display answers with the first; disagreeing returns are
/// already the check lane's diagnosis). A lambda's returns are the
/// lambda's own — the scan stops at its body
fn first_return(ast: &Ast, body: Handle<BlockNode>, depth: u32) -> Option<ExprRef> {
    if depth >= MAX_DEPTH {
        return None;
    }
    body.get(ast)
        .stmts
        .iter()
        .find_map(|&s| stmt_return(ast, s, depth + 1))
}

fn stmt_return(ast: &Ast, s: StmtRef, depth: u32) -> Option<ExprRef> {
    if depth >= MAX_DEPTH {
        return None;
    }
    match s {
        StmtRef::Return(h) => h.get(ast).value,
        StmtRef::If(h) => {
            let d = h.get(ast);
            first_return(ast, d.then, depth + 1).or_else(|| match d.els {
                Some(ElseBranch::Block(b)) => first_return(ast, b, depth + 1),
                Some(ElseBranch::If(i)) => stmt_return(ast, StmtRef::If(i), depth + 1),
                None => None,
            })
        }
        StmtRef::While(h) => first_return(ast, h.get(ast).body, depth + 1),
        StmtRef::ForOf(h) => first_return(ast, h.get(ast).body, depth + 1),
        StmtRef::ForC(h) => first_return(ast, h.get(ast).body, depth + 1),
        StmtRef::When(h) => h
            .get(ast)
            .arms
            .iter()
            .find_map(|a| expr_return(ast, a.get(ast).body, depth + 1)),
        StmtRef::Expr(e) => expr_return(ast, e, depth + 1),
        _ => None,
    }
}

fn expr_return(ast: &Ast, e: ExprRef, depth: u32) -> Option<ExprRef> {
    if depth >= MAX_DEPTH {
        return None;
    }
    match e {
        ExprRef::Block(b) => first_return(ast, b, depth + 1),
        ExprRef::Lambda(_) => None,
        _ => {
            let mut found = None;
            rut_ast::expr_children(ast, e, &mut |c| {
                if found.is_none() {
                    found = expr_return(ast, c, depth + 1);
                }
            });
            found
        }
    }
}

/// a field's written type — the first file that declares it (the
/// receiver type's id keys the decl, the member's id keys the row)
fn field_ty(idxs: &[&File], ty_id: rut_ast::IdentId, field: rut_ast::IdentId) -> Option<Ty> {
    idxs.iter().copied().find_map(|i| {
        i.ty(ty_id)?
            .fields()
            .into_iter()
            .find(|f| f.ident() == field)
            .and_then(|f| f.ty())
    })
}

fn float_literal_suffix(
    ast: &Ast,
    e: ExprRef,
    depth: u32,
) -> Option<Option<crate::doc::FloatSuffix>> {
    if depth >= MAX_DEPTH {
        return None;
    }
    match e {
        ExprRef::Lit(h) => match &h.get(ast).lit {
            Lit::Float(_, sfx) => Some(*sfx),
            _ => None,
        },
        ExprRef::Unary(h) => {
            let n = h.get(ast);
            (n.op == rut_ast::UnOp::Neg)
                .then(|| float_literal_suffix(ast, n.expr, depth + 1))
                .flatten()
        }
        _ => None,
    }
}

/// a module const's type — the decl layer's contribution to receiver
/// inference (`let TOTAL = ..;` at module scope, read below). The FULL
/// declared-or-inferred type; the lanes that key a receiver head it
/// with the head's id
pub(crate) fn module_const_ty<'a, I>(idxs: I, id: rut_ast::IdentId) -> Option<Ty>
where
    I: IntoIterator<Item = &'a File>,
{
    module_const_ty_at(idxs, id, 0)
}

fn module_const_ty_at<'a, I>(idxs: I, id: rut_ast::IdentId, depth: u32) -> Option<Ty>
where
    I: IntoIterator<Item = &'a File>,
{
    if depth >= MAX_DEPTH {
        return None;
    }
    let hits: Vec<Option<Ty>> = idxs
        .into_iter()
        .flat_map(|f| {
            f.consts()
                .into_iter()
                .filter(|l| l.ident() == id)
                .map(|l| match l.annotated() {
                    Some(t) => Some(t),
                    None => {
                        // a const's unannotated float initializer is float64
                        let init = l.init();
                        let ast = f.doc.ast();
                        match float_literal_suffix(ast, init, depth + 1) {
                            Some(sfx) => {
                                Some(Ty::named_wk(sfx.map(float_suffix).unwrap_or("float64")))
                            }
                            None => expr_ty_at(f, &[f], init, &|_, _| None, depth + 1),
                        }
                    }
                })
                .collect::<Vec<_>>()
        })
        .collect();
    match hits.as_slice() {
        [one] => one.clone(),
        _ => None,
    }
}

/// expand a transparent alias within the inference window — the
/// display-side twin of the member lanes' scope canonicalization. Only
/// a table target is substituted: a map alias prices as its table
/// (`let t = Ages{..}` infers the map), every other alias keeps its
/// spelled name.
fn canonical_in(idxs: &[&File], ty: Ty) -> Ty {
    let out = ty.canonical(|id| alias_target_in(idxs, id));
    if out.map_pair().is_some() {
        out
    } else {
        ty
    }
}

/// a bare name's alias target in the window (the first declaring
/// view; a non-alias head answers `None`, so canonicalization stops)
fn alias_target_in(idxs: &[&File], id: rut_ast::IdentId) -> Option<Ty> {
    idxs.iter().copied().find_map(|f| {
        let t = f.ty(id)?;
        if t.form() != TyForm::Alias {
            return None;
        }
        let ast = t.file.doc.ast();
        let d = t.h.downcast::<rut_ast::AliasNode>()?;
        Some(Ty::of(t.file, d.get(ast).target))
    })
}

fn int_suffix(sfx: IntSuffix) -> &'static str {
    match sfx {
        IntSuffix::U8 => "uint8",
        IntSuffix::U16 => "uint16",
        IntSuffix::U32 => "uint32",
        IntSuffix::U64 => "uint64",
        IntSuffix::I8 => "int8",
        IntSuffix::I16 => "int16",
        IntSuffix::I32 => "int32",
        IntSuffix::I64 => "int64",
    }
}

fn float_suffix(sfx: crate::doc::FloatSuffix) -> &'static str {
    match sfx {
        crate::doc::FloatSuffix::F32 => "float32",
        crate::doc::FloatSuffix::F64 => "float64",
    }
}
