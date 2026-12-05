//! Display-side type inference — the resolver family's inference half:
//! surface only what the AST + these heuristics derive, never wire
//! rut-lir in. `init_ty`'s three shapes (`Type.new(..)`, struct
//! literals, string literals) extend to what the survey §4.1 names:
//! field reads, unique fn-call results, chained method calls via ret
//! types, indexing, casts, and the literal defaults (unsuffixed ints
//! are `i32`, unsuffixed floats take the `f32` default). Names resolve
//! through `Doc::bindings()` (read internally — callers never run the
//! pass); an un-annotated binding's type consults its recorded init.
//! A miss is `None` — never wrong text.
//!
//! Every answer is a [`Ty`](super::ty::Ty) — the verbatim spelling
//! beside the shape read off the tree (L4); substitution and the
//! structural match walk the shape, never the text.
//!
//! The Future family types here too, text-level rules mirroring the
//! engine's own laws (real typing stays rut-lir's lane): a call to an
//! `async` fn answers `Future<R>` (`R` = written ret, `nil` when
//! unwritten — the sugar law), an `async { }` block mints
//! `Future<T>` (T from the body's valued returns, the weave's founds
//! law), and `await e` unwraps a head that is EXACTLY `Future` (the
//! `compile_await` law — no `?` peel, an optional future is not
//! awaitable). Call sites price the ret through a first-order
//! substitution (spelled generics + declared-vs-inferred argument
//! matching over the shape); residual type variables are silence,
//! never `: T` text.

use crate::doc::is_cap;
use crate::doc::IntSuffix;
use rut_ast::{
    Ast, BinOp, BindKind, Binding, BlockNode, ElseBranch, ExprRef, Handle, Lit, PathSeg, SelfNode,
    StmtRef, TyRef,
};

use crate::resolve::prefer_mounted;
use crate::resolve::MemberTarget;
use crate::world::ty::{bind_var, Shape, Ty, TyForm};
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
    qual: &impl Fn(&[String], bool) -> Option<QualHit<'a>>,
) -> Option<Ty> {
    let ast = home.doc.ast();
    match e {
        // the literal defaults are the engine's own law
        ExprRef::Lit(h) => match &h.get(ast).lit {
            Lit::Str(_) | Lit::RawStr(_) => Some(Ty::named("str")),
            Lit::Bool(_) => Some(Ty::named("bool")),
            Lit::Int(_, sfx) => Some(Ty::named(sfx.map(int_suffix).unwrap_or("i32"))),
            Lit::Float(_, sfx) => Some(Ty::named(sfx.map(float_suffix).unwrap_or("f32"))),
            Lit::Nil => None,
        },
        ExprRef::FStr(_) => Some(Ty::named("str")),
        // `self` — the receiver: the enclosing type (the walk's own
        // law), HOME-scoped — the only file whose spans index the
        // token's offsets; the `Self` type spelling has no value type
        ExprRef::Self_(h) => {
            let d: &SelfNode = h.get(ast);
            if d.is_ty {
                return None;
            }
            super::enclosing_type(std::iter::once(home), d.span.lo).map(|t| Ty::named(t.name()))
        }
        ExprRef::Path(h) => {
            let segs = &h.get(ast).segs;
            path_ty(home, idxs, h.span(ast).lo, segs, qual)
        }
        ExprRef::Call(h) => {
            let d = h.get(ast);
            call_ty(home, idxs, ast, d.callee, &d.args, qual)
        }
        ExprRef::Method(h) => {
            let d = h.get(ast);
            let name = d.member?.ident;
            if ast.name(name) == "new" {
                // `Type.new(..)` — the original init_ty shape
                if let ExprRef::Path(ph) = d.recv {
                    return ph
                        .get(ast)
                        .segs
                        .first()
                        .map(|s| Ty::named(ast.name(s.name.ident)));
                }
                return None;
            }
            let ty = expr_ty(home, idxs, d.recv, qual)?;
            member_ret(
                home,
                idxs,
                ast,
                &ty,
                ast.name(name),
                &d.generics,
                &d.args,
                qual,
            )
        }
        ExprRef::Field(h) => {
            let d = h.get(ast);
            let ty = expr_ty(home, idxs, d.recv, qual)?;
            let out = field_ty(idxs, &ty.head(), ast.name(d.name.ident))?;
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
            let recv = expr_ty(home, idxs, d.recv, qual)?;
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
        ExprRef::Record(h) => Some(Ty::of(ast, h.get(ast).ty)),
        ExprRef::Tuple(h) => {
            let elems = &h.get(ast).elems;
            let parts: Option<Vec<Ty>> = elems
                .iter()
                .map(|&e| expr_ty(home, idxs, e, qual))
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
            .and_then(|&e| expr_ty(home, idxs, e, qual))
            .map(|t| Ty {
                text: format!("[{}]", t.text),
                shape: Shape::Array(Box::new(t)),
            }),
        ExprRef::ArrayRepeat(h) => {
            let d = h.get(ast);
            expr_ty(home, idxs, d.value, qual).map(|t| Ty {
                text: format!("[{}]", t.text),
                shape: Shape::Array(Box::new(t)),
            })
        }
        ExprRef::Cast(h) => Some(Ty::of(ast, h.get(ast).ty)),
        ExprRef::Is(_) => Some(Ty::named("bool")),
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
                | BinOp::Or => Some(Ty::named("bool")),
                // same-type arithmetic; the left operand decides
                _ => expr_ty(home, idxs, d.lhs, qual).or_else(|| expr_ty(home, idxs, d.rhs, qual)),
            }
        }
        // `await e` = unwrap: e's type head EXACTLY `Future` → the
        // first generic argument (the engine's `compile_await` law).
        // STRICT: the head is read WITHOUT the `?` peel — the engine
        // rejects awaiting an optional future, so `?Future<..>` stays
        // a miss; a non-Future is a miss too (never wrong text)
        ExprRef::Await(h) => {
            let t = expr_ty(home, idxs, h.get(ast).expr, qual)?;
            // an `Opt` spells `?..` — never exactly `Future`
            if t.opt_inner().is_some() {
                return None;
            }
            if t.head() != "Future" {
                return None;
            }
            t.first_arg().cloned()
        }
        // the assert `e!` peels ONE `?` layer: `?T` → `T`, `??T` → `?T`
        // (the engine's `deref_one` law). A non-Opt operand is a miss —
        // never wrong text
        ExprRef::Assert(h) => {
            let t = expr_ty(home, idxs, h.get(ast).expr, qual)?;
            t.opt_inner().cloned()
        }
        // `async { .. }` mints `Future<T>` — the engine's
        // `compile_async_block` law. T is the body's answer: the first
        // valued `return` (the weave records each return's found type
        // and unifies them), else `nil`. A TAIL expression has NO
        // engine counterpart — the weave compiles and DISCARDS it (no
        // answer-field write), so a tail-only block answers
        // `Future<nil>` exactly like the engine
        ExprRef::AsyncBlock(h) => {
            let t = first_return(ast, h.get(ast).body).and_then(|e| expr_ty(home, idxs, e, qual));
            Some(future_ty(t.unwrap_or_else(|| Ty::named("nil"))))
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
    qual: &impl Fn(&[String], bool) -> Option<QualHit<'a>>,
) -> Option<Ty> {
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
                return expr_ty(home, idxs, elem, qual);
            }
        }
        // sub-lane 2 — any OTHER init answers through its inferred
        // tuple TYPE: the call's written ret, the awaited future's
        // payload, a cast, a field read — whatever prices the init
        let ty = canonical_in(idxs, expr_ty(home, idxs, init, qual)?);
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
    let ty = canonical_in(idxs, expr_ty(home, idxs, init, qual)?);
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
    qual: &impl Fn(&[String], bool) -> Option<QualHit<'a>>,
) -> Option<Ty> {
    let ast = home.doc.ast();
    let head = segs.first()?.name.ident;
    let text = ast.name(head);
    if segs.len() >= 2 {
        // a RESOLVED head leads the walk — a binding head before `::`
        // is not a name-resolution shape (locals are not namespaces),
        // so this answers only when the head really binds a type text
        let head_ty = rut_ast::resolve_binding(home.doc.bindings(), pos, head)
            .and_then(|b| binding_ty(home, idxs, b, qual))
            .or_else(|| {
                // a capitalized head is the type itself (`Color::Red`)
                is_cap(text).then(|| Ty::named(text))
            });
        if let Some(start) = head_ty {
            let mut cur = start;
            for (i, seg) in segs[1..].iter().enumerate() {
                match field_ty(idxs, &cur.head(), ast.name(seg.name.ident)) {
                    Some(t) => cur = t,
                    // the member-value law: `T::m` is the member's
                    // function pointer, not a field
                    None if i + 1 == segs.len() - 1 => {
                        return member_value_ty(idxs, &cur.head(), ast.name(seg.name.ident));
                    }
                    None => return None,
                }
            }
            return Some(cur);
        }
        return None;
    }
    let own = rut_ast::resolve_binding(home.doc.bindings(), pos, head)
        .and_then(|b| binding_ty(home, idxs, b, qual));
    own.or_else(|| module_const_ty(idxs.iter().copied(), text).map(|t| t.headed()))
}

/// `f(..)` — a free fn's declared ret: a bare callee resolves through
/// the hook first (the file scope — what the queried file binds), the
/// window's unique match only otherwise (ambiguity is a miss, never a
/// wrong type); the newtype mint call — a single
/// CAPITALIZED path segment the index knows as a NEWTYPE — is the
/// type itself (`let v = JsonI64(64);` types `v` as `JsonI64`)
fn call_ty<'a>(
    home: &File,
    idxs: &[&'a File],
    ast: &Ast,
    callee: ExprRef,
    args: &[ExprRef],
    qual: &impl Fn(&[String], bool) -> Option<QualHit<'a>>,
) -> Option<Ty> {
    if let ExprRef::Path(h) = callee {
        let pos = h.span(ast).lo;
        let segs = &h.get(ast).segs;
        if segs.len() == 1 {
            let name = ast.name(segs[0].name.ident);
            // a local of fn type shadows the file scope (the layer law)
            if let Some(b) = rut_ast::resolve_binding(home.doc.bindings(), pos, segs[0].name.ident)
            {
                if let Some(t) = binding_ty(home, idxs, b, qual) {
                    if let Shape::Fn { ret, .. } = t.shape {
                        return Some(*ret);
                    }
                }
            }
            // the ONE home first: what the QUERIED FILE binds by this
            // name (its own decl, a use leaf, the ambient rows)
            // — the flat unique-match below is the hook-less callers'
            // window only
            if let Some(QualHit::Fn(fv)) = qual(&[name.to_string()], false) {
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
                );
            }
            // the unique free fn by name over the inference window (the
            // one law beside the member law, the window-shaped adapter):
            // ambiguity is a miss, never a wrong type
            if let Some(fv) = super::unique_free_fn_in(idxs.iter().copied(), name) {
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
                );
            }
            // `JsonI64(..)` — the newtype mint call. Only an INDEXED
            // NEWTYPE answers (the call form is the newtype's mint
            // only — v31 retired the `[constructor]` designation, so
            // a braced struct's `Logger(..)` is a compile error and
            // stays a miss, never wrong text). A capitalized name
            // with no type head behind it (an enum, a plain unknown,
            // a braced struct) stays a miss too. The free-fn match
            // keeps precedence. Generic args render as the OWNING
            // doc's own source text (the verbatim law):
            // `HashMap<i32, i32>()` types the binding
            // `HashMap<i32, i32>`
            if is_cap(name) {
                let ty_hits: Vec<(&File, crate::world::views::TyView<'_>)> = idxs
                    .iter()
                    .filter_map(|f| f.ty(name).map(|t| (*f, t)))
                    .collect();
                if let Some((_, ty)) = prefer_mounted(&ty_hits).into_iter().next() {
                    if ty.form() == TyForm::Struct && ty.is_newtype() {
                        return Some(if segs[0].generics.is_empty() {
                            Ty::named(name)
                        } else {
                            written_arg_ty(home, ast, name, &segs[0].generics)
                        });
                    }
                }
            }
            return None;
        }
        if segs.len() == 2 {
            // `Type::new(..)` — the two-seg shape IS the head's type;
            // the args ride whichever seg the tree recorded them on
            // (the head, in the `HashMap<i32, str>::new(..)` spelling
            // the parser's PathGen staging builds)
            if ast.name(segs[1].name.ident) == "new" {
                let name = ast.name(segs[0].name.ident);
                return Some(
                    segs.iter()
                        .find(|s| !s.generics.is_empty())
                        .map(|s| written_arg_ty(home, ast, name, &s.generics))
                        .unwrap_or_else(|| Ty::named(name)),
                );
            }
            // `Bar::g(..)` — the unbound member applied to the receiver
            let ty_head = ast.name(segs[0].name.ident);
            let member = ast.name(segs[1].name.ident);
            if let Some(f) = super::member_callee_in(idxs.iter().copied(), ty_head, member)
                .and_then(super::callee_fn_view)
            {
                // an async member has no unbound call (the compiler
                // refuses it); an unresolved struct binder or a bare
                // generic member would be wrong text — misses, never
                // guesses
                if f.is_async()
                    || head_is_generic(idxs, ty_head)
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
                    &Ty::named(ty_head),
                    member,
                    &segs[1].generics,
                    call_args,
                    qual,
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
        let seg_names: Vec<String> = segs
            .iter()
            .map(|s| ast.name(s.name.ident).to_string())
            .collect();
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
            );
        }
        return None;
    }
    None
}

/// the constructor-call type for `name<args>` — the head name beside
/// each argument as the OWNING doc's verbatim slice (`Doc::text` over
/// the arg's span, trimmed) joined `, `; the shape is the tree's, so
/// the substitution can still see through it. Nested args (`Box<str>`)
/// ride their own spans by construction
fn written_arg_ty(home: &File, ast: &Ast, name: &str, args: &[TyRef]) -> Ty {
    let rendered: Vec<String> = args
        .iter()
        .map(|&a| home.doc.text(a.span(ast)).trim().to_string())
        .collect();
    let shape_args: Vec<Ty> = args.iter().map(|&a| Ty::of(ast, a)).collect();
    let text = format!("{name}<{}>", rendered.join(", "));
    Ty {
        text,
        shape: Shape::Named {
            segs: vec![name.to_string()],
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
/// `type Ages = map<str, i32>` receiver is the table), and its
/// generic arguments feed the signature env (`map<str, i32>::put`
/// binds the primitive's `K`/`V`). The door's answer is FINAL over the
/// member sweep — never a same-named method from another file leaks
/// through.
#[allow(clippy::too_many_arguments)] // the arity IS the resolver's shape — plumbing, not an API to nest
fn member_ret<'a>(
    home: &File,
    idxs: &[&'a File],
    ast: &Ast,
    recv: &Ty,
    member: &str,
    written: &[TyRef],
    args: &[ExprRef],
    qual: &impl Fn(&[String], bool) -> Option<QualHit<'a>>,
) -> Option<Ty> {
    let recv = canonical_in(idxs, recv.clone());
    let ty_name = recv.head();
    let env = receiver_env(idxs, &recv, &ty_name);
    match super::member_callee_in(idxs.iter().copied(), &ty_name, member)? {
        MemberTarget::StructMember(m)
        | MemberTarget::PrimitiveMember(m)
        | MemberTarget::IfaceMember(m) => {
            let f = FnView {
                file: m.file,
                h: m.h,
            };
            call_ret(home, idxs, ast, &f, m.ty(), &env, written, args, qual)
        }
        MemberTarget::Method(f) => {
            call_ret(home, idxs, ast, &f, f.ret(), &env, written, args, qual)
        }
        // an enum variant is no callee — nothing to price
        MemberTarget::EnumMember(_) => None,
    }
}

/// the receiver's generic binding — the declaring type's declared
/// parameters zipped with the receiver's spelled arguments
/// (`map<str, i32>` + `K, V` → `K := str`, `V := i32`). A receiver
/// with no arguments or a kind declaring no parameters binds nothing.
fn receiver_env(idxs: &[&File], recv: &Ty, ty_name: &str) -> Vec<(String, Ty)> {
    let args = recv.args();
    if args.is_empty() {
        return Vec::new();
    }
    let bare = ty_name.rsplit("::").next().unwrap_or(ty_name);
    let Some(view) = idxs.iter().copied().find_map(|f| f.ty(bare)) else {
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
fn member_value_ty(idxs: &[&File], ty_head: &str, member: &str) -> Option<Ty> {
    let fv = match super::member_callee_in(idxs.iter().copied(), ty_head, member)? {
        // a body method (the member home) rides its own node
        MemberTarget::StructMember(m) => FnView {
            file: m.file,
            h: m.h,
        },
        MemberTarget::Method(f) => f,
        _ => return None, // a field / interface signature / enum variant is not a value
    };
    // an async member has no value (the free-fn rule)
    if fv.is_async() || !fv.generics().is_empty() || head_is_generic(idxs, ty_head) {
        return None;
    }
    let owner = fv.owner()?;
    let ret = fv.ret()?.subst_self(&owner);
    let takes_self = fv.takes_self();
    let mut params = Vec::new();
    if takes_self {
        params.push(Ty::named(&owner));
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
/// would be the head's (`Box<i32>::get`); without a substitution here
/// the unresolved binder would be wrong text. The generic `map`
/// primitive counts too.
fn head_is_generic(idxs: &[&File], ty_name: &str) -> bool {
    idxs.iter()
        .copied()
        .find_map(|i| i.ty(ty_name))
        .is_some_and(|ty| !ty.generics().is_empty())
}

/// a callee fn view's ret at a call site — the written ret priced for
/// display. First-order substitution over the call site:
///
/// (a) the spelled call-site generics zip the decl's parameters
///     (`make<i32>()` names `T := i32`);
/// (b) each declared param whose type mentions a variable
///     structurally matches the arg's inferred type — heads equal,
///     generic arity equal, non-var text equal (`Future<T>` vs
///     `Future<str>` → `T := str`; `[Future<T>]` vs `[Future<str>]` →
///     `T := str`; `?X` peels like `[X]`).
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
    env: &[(String, Ty)],
    written: &[TyRef],
    args: &[ExprRef],
    qual: &impl Fn(&[String], bool) -> Option<QualHit<'a>>,
) -> Option<Ty> {
    let vars = f.generics();
    let mut map: Vec<(String, Ty)> = env.to_vec();
    for (v, w) in vars.iter().zip(written.iter()) {
        // the call site's own spelling — the HOME doc's verbatim slice
        let text = home.doc.text(w.span(ast)).trim().to_string();
        if !text.is_empty() {
            let shape = Ty::of(ast, *w).shape;
            bind_var(&mut map, v.clone(), Ty { text, shape });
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
        let Some(inferred) = expr_ty(home, idxs, *a, qual) else {
            continue;
        };
        declared.unify(&inferred, &vars, &mut map);
    }
    let Some(ret) = ret else {
        // unwritten = `nil` (the engine's law) — only an async callee
        // answers it
        return f.is_async().then(|| future_ty(Ty::named("nil")));
    };
    // an impl member's `Self` — nested under a wrapper too — names its
    // owner (the compiler's law)
    let ret = match f.owner() {
        Some(owner) => ret.subst_self(&owner),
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
            segs: vec!["Future".to_string()],
            args: vec![inner],
        },
    }
}

// ---- the substitution's bookkeeping ----

// `bind_var` lives beside the shape walks it feeds (`world::ty`).

/// an async body's first valued `return`, source order — the engine's
/// weave records EVERY return's found type and unifies them into the
/// answer (display answers with the first; disagreeing returns are
/// already the check lane's diagnosis). A lambda's returns are the
/// lambda's own — the scan stops at its body
fn first_return(ast: &Ast, body: Handle<BlockNode>) -> Option<ExprRef> {
    body.get(ast)
        .stmts
        .iter()
        .find_map(|&s| stmt_return(ast, s))
}

fn stmt_return(ast: &Ast, s: StmtRef) -> Option<ExprRef> {
    match s {
        StmtRef::Return(h) => h.get(ast).value,
        StmtRef::If(h) => {
            let d = h.get(ast);
            first_return(ast, d.then).or_else(|| match d.els {
                Some(ElseBranch::Block(b)) => first_return(ast, b),
                Some(ElseBranch::If(i)) => stmt_return(ast, StmtRef::If(i)),
                None => None,
            })
        }
        StmtRef::While(h) => first_return(ast, h.get(ast).body),
        StmtRef::ForOf(h) => first_return(ast, h.get(ast).body),
        StmtRef::ForC(h) => first_return(ast, h.get(ast).body),
        StmtRef::When(h) => h
            .get(ast)
            .arms
            .iter()
            .find_map(|a| expr_return(ast, a.get(ast).body)),
        StmtRef::Expr(e) => expr_return(ast, e),
        _ => None,
    }
}

fn expr_return(ast: &Ast, e: ExprRef) -> Option<ExprRef> {
    match e {
        ExprRef::Block(b) => first_return(ast, b),
        ExprRef::Lambda(_) => None,
        _ => rut_ast::expr_children(ast, e)
            .into_iter()
            .find_map(|c| expr_return(ast, c)),
    }
}

/// a field's written type — the first file that declares it
fn field_ty(idxs: &[&File], ty_name: &str, field: &str) -> Option<Ty> {
    idxs.iter().copied().find_map(|i| {
        i.ty(ty_name)?
            .fields()
            .into_iter()
            .find(|f| f.name() == field)
            .and_then(|f| f.ty())
    })
}

/// a module const's type — the decl layer's contribution to receiver
/// inference (`let TOTAL = ..;` at module scope, read below). The FULL
/// declared-or-inferred type; the lanes that key a receiver head it
/// with [`Ty::headed`] (today's head-only answer)
pub(crate) fn module_const_ty<'a, I>(idxs: I, name: &str) -> Option<Ty>
where
    I: IntoIterator<Item = &'a File>,
{
    let hits: Vec<Option<Ty>> = idxs
        .into_iter()
        .flat_map(|f| {
            f.consts()
                .into_iter()
                .filter(|l| l.name() == name)
                .map(|l| match l.annotated() {
                    Some(t) => Some(t),
                    None => expr_ty(f, &[f], l.init(), &|_, _| None),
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
    let out = ty.canonical(|name| alias_target_in(idxs, name));
    if out.map_pair().is_some() {
        out
    } else {
        ty
    }
}

/// a bare name's alias target in the window (the first declaring
/// view; a non-alias head answers `None`, so canonicalization stops)
fn alias_target_in(idxs: &[&File], name: &str) -> Option<Ty> {
    idxs.iter().copied().find_map(|f| {
        let t = f.ty(name)?;
        if t.form() != TyForm::Alias {
            return None;
        }
        let ast = t.file.doc.ast();
        let d = t.h.downcast::<rut_ast::AliasNode>()?;
        Some(Ty::of(ast, d.get(ast).target))
    })
}

fn int_suffix(sfx: IntSuffix) -> &'static str {
    match sfx {
        IntSuffix::U8 => "u8",
        IntSuffix::U16 => "u16",
        IntSuffix::U32 => "u32",
        IntSuffix::U64 => "u64",
        IntSuffix::I8 => "i8",
        IntSuffix::I16 => "i16",
        IntSuffix::I32 => "i32",
        IntSuffix::I64 => "i64",
    }
}

fn float_suffix(sfx: crate::doc::FloatSuffix) -> &'static str {
    match sfx {
        crate::doc::FloatSuffix::F32 => "f32",
        crate::doc::FloatSuffix::F64 => "f64",
    }
}
