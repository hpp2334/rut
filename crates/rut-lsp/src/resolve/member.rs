//! The member law's resolver family — where a member of a receiver
//! actually declares. One rule for every host: hover, definition, and
//! completion share [`member`] and the doors beneath it (the receiver
//! resolver, the bindings read internally, the type's own body →
//! enum → inherent-impl → interface gates with the use-both rule).
//! [`MemberHit`] is the verdict shape every consumer matches on.

use std::collections::HashSet;

use rut_ast::{AnyHandle, Binding, ExprRef, IdentId, ImportNode, Lit, RecordLitNode, Vis};

use crate::doc::Span;
use crate::resolve::cursor::Recv;
use crate::resolve::ty_infer::QualHit;
use crate::resolve::Def;
use crate::world::ty::{Shape, Ty, TyForm};
use crate::world::views::{FnView, MemberView, TyView};
use crate::world::{File, FileId, World};

/// THE MEMBER DOOR — where a member of the receiver actually
/// declares, gated by the member-vis law. Doors consume NODES, not
/// derived facts: the caller hands the node the cursor's walk found
/// (a method call, a field access, or a `::` path's tail segment);
/// the member + receiver derive INSIDE — [`crate::resolve::cursor::
/// member_pos`]'s one body — the receiver's type resolves INSIDE
/// (self → the enclosing type, literals → primitives, paths → the
/// bindings — read internally, never a caller-run pass — then module
/// lets), and the member law (the type's own body → enum members →
/// body methods → interface signatures) with every gate (the
/// use-both rule, then the member-vis dial against the queried file —
/// the site context) lives here. One rule for every host — hover,
/// definition, and completion share it. The display family (type
/// inlay, param hints, signature help) rides [`member_callee`]
/// UNGATED: a call site spelling a refused member is already a panel
/// error; the panel owns refusals.
pub(crate) fn member<'a>(w: &'a World, file: FileId, pos: u32, node: AnyHandle) -> MemberHit<'a> {
    member_gated(
        w,
        file,
        pos,
        crate::resolve::cursor::member_pos(w.file(file).doc.ast(), node, pos),
    )
}

/// the gated resolve over an ALREADY-derived (member, receiver) — the
/// classification's record feeds it (the cursor carries both; one
/// derivation, no re-walk), the member-vis gate on top. `None`'s
/// member is the typing edge.
pub(crate) fn member_gated<'a>(
    w: &'a World,
    file: FileId,
    pos: u32,
    derived: Option<(Option<rut_ast::Name>, Recv)>,
) -> MemberHit<'a> {
    match member_derived(w, file, pos, derived) {
        // the member-vis gate: a resolved target the site cannot
        // see is a MISS — hover/definition agree with the compile
        MemberHit::Found(target) if !target_visible(w, file, &target) => MemberHit::None,
        hit => hit,
    }
}

/// the ungated resolve — the member law's walk (the gated
/// [`member_gated`] wraps this)
fn member_derived<'a>(
    w: &'a World,
    file: FileId,
    pos: u32,
    derived: Option<(Option<rut_ast::Name>, Recv)>,
) -> MemberHit<'a> {
    let Some((member, recv)) = derived else {
        return MemberHit::UnknownReceiver;
    };
    let Some(member) = member else {
        // the incomplete shape (`recv.` at the typing edge): the
        // member is being typed — nothing to resolve yet
        return MemberHit::UnknownReceiver;
    };
    // the receiver's type: the bindings' resolve, else the
    // expression door (a chained receiver — `m::mk(41).bump()` —
    // types through its call's written ret, the same door the
    // completion tier rides). The lookup keys on the QUALIFIED
    // lane's answer first, else the type's head — a receiver whose
    // head is no bare name (a multi-segment path, a fn type) keys
    // nothing, exactly the fold `headed` made
    let ty = recv_ty(w, file, pos, recv).or_else(|| match recv {
        Recv::Expr(e) => expr_ty(w, file, e).filter(|t| t.head_ident().is_some()),
        _ => None,
    });
    let Some(ty) = ty else {
        return MemberHit::UnknownReceiver;
    };
    resolve_on_ty(w, file, pos, ty, member.ident)
}

/// the member law's post-receiver half — given the receiver's type,
/// where its member declares. The spelling/resolve half lives in
/// [`member_derived`]; the record-literal label lane reaches this
/// same body through [`field_init`] (one member law, two entries).
fn resolve_on_ty<'a>(
    w: &'a World,
    file: FileId,
    _pos: u32,
    ty: Ty,
    member: IdentId,
) -> MemberHit<'a> {
    let ty = canonical_ty(w, file, &ty);
    let ty_id = qualified_ty_ident(w, file, &ty).or_else(|| ty.head_ident());
    // an interface receiver: the declared signatures ARE the members —
    // satisfaction is structural (a type qualifies by having the
    // members), so no impl lookup rides this path. The use-both gate:
    // a foreign interface's members resolve only when this document
    // names the interface in an `import`; an interface declared here is
    // in scope natively
    if let Some(iface) = ty_id.and_then(|id| iface_decl(w, file, id)) {
        if !std::ptr::eq(iface.file, w.file(file))
            && !used_ifaces(w.file(file)).contains(&iface.ident())
        {
            return MemberHit::None;
        }
        if let Some(m) = iface.methods().into_iter().find(|m| m.ident() == member) {
            return MemberHit::Found(MemberTarget::IfaceMember(m));
        }
        return MemberHit::None;
    }
    // the receiver's type head is a COMPUTED name (the inferred
    // `RequestBuilder` behind `let b = builder()`), not a spelling
    // the file binds — the file scope answers first, the doc's
    // import pkgs the fallback ([`type_via_imports`])
    let ty = match ty_id
        .and_then(|id| super::type_decl(w, file, id))
        .or_else(|| ty_id.and_then(|id| super::type_via_imports(w, file, id)))
    {
        Some(t) => t,
        None => return MemberHit::UnknownReceiver,
    };
    // a member declared in the type's own body first — the form-keyed
    // answer is FINAL over the member sweep
    if let Some(hit) = body_member(ty, member) {
        return MemberHit::Found(hit);
    }
    if ty.form() == TyForm::Enum {
        // `Color::Red` — the member IS an enum member; hover shows the enum
        if let Some(m) = ty.fields().into_iter().find(|f| f.ident() == member) {
            return MemberHit::Found(MemberTarget::EnumMember(m));
        }
        return MemberHit::None;
    }
    // fields — only struct bodies carry them
    if let Some(m) = ty.fields().into_iter().find(|f| f.ident() == member) {
        return MemberHit::Found(MemberTarget::StructMember(m));
    }
    // owner-matched body methods in the same package — the
    // duplicate-type sweep: the owner id IS the target type's
    // name, never a spelling the file binds. The mounted-over-embed
    // law rides ([`type_decl`]'s): the world may carry the same owner
    // twice — the dep walk's real origins and the ambient surface
    // answering for a name nothing mounted — and the mount wins. The
    // sweep stays inside the resolved type's OWN package (a
    // same-named type in another package owns its own methods, never
    // these)
    let ty_pkg = ty.file.stamp.module.as_deref();
    let mut hits: Vec<(&File, FnView<'a>)> = Vec::new();
    for id0 in w.chain(file) {
        let f = w.file(id0);
        if f.stamp.module.as_deref() != ty_pkg {
            continue;
        }
        for fv in f.fns() {
            if fv.ident() == member && ty_id.is_some_and(|id| fv.owner_ident() == Some(id)) {
                hits.push((f, fv));
            }
        }
    }
    // the mounted-over-embed staging over the same hits (one home),
    // then ONE DECLARATION answers: every staged hit must be the same
    // node — the phase-27 same-node law the type lane's computed-head
    // cell already spells. Two mounted methods of the owner name are
    // two declarations, and the editor answers NEITHER (the first-take
    // is exactly the pick the compiler would refuse to make). The file
    // is compared by object identity (the world holds one `File` per
    // origin, so `ptr::eq` IS file identity) and the node by
    // `AnyHandle`'s own slot+generation equality.
    let staged = super::prefer_mounted(&hits);
    let mut staged = staged.iter().map(|&(_, f)| f);
    let Some(first) = staged.next() else {
        return MemberHit::None;
    };
    if staged.all(|f| std::ptr::eq(f.file, first.file) && f.h == first.h) {
        MemberHit::Found(MemberTarget::Method(first))
    } else {
        MemberHit::None
    }
}

/// the record-literal label lane — a `Point { x: 1 }` label `x` is
/// the type's field, resolved through the SAME member law: the
/// literal types itself (its written type), then [`resolve_on_ty`]
/// answers. One member law, two entry shapes (the receiver path is
/// the other).
pub(crate) fn field_init<'a>(
    w: &'a World,
    file: FileId,
    pos: u32,
    lit: AnyHandle,
    name: rut_ast::Name,
) -> MemberHit<'a> {
    let Some(h) = lit.downcast::<RecordLitNode>() else {
        return MemberHit::UnknownReceiver;
    };
    let Some(ty) = expr_ty(w, file, ExprRef::Record(h)) else {
        return MemberHit::UnknownReceiver;
    };
    resolve_on_ty(w, file, pos, ty, name.ident)
}

/// the resolved target's half of the member-vis gate — the same
/// law the completion tier applies per row: the verdict names the
/// declaring form and the gate reads the arm. A struct's members and
/// body methods dial; enum variants are the enum lane's rows,
/// interface signatures already answered behind the use-both gate,
/// and the primitive rows are compiler-lowered (no dial — the
/// engine's own contract).
fn target_visible(w: &World, file: FileId, target: &MemberTarget<'_>) -> bool {
    match target {
        MemberTarget::StructMember(m) => member_dial_allows(w, file, m.file, m.vis()),
        MemberTarget::PrimitiveMember(_)
        | MemberTarget::EnumMember(_)
        | MemberTarget::IfaceMember(_) => true,
        MemberTarget::Method(f) => member_dial_allows(w, file, f.file, f.vis()),
    }
}

/// the member dial — may the queried file see a member declared
/// in `decl` with visibility `vis`? The site context is the
/// queried file's own stamp: cross-package (a different package, or
/// a different unnamed file — an unnamed file is its own single-file
/// world) only `public` passes, the compiler's carried-row strictness;
/// the same file or the same named package rides the `vis_crosses`
/// predicate verbatim, already the position-path tier's gate.
pub(crate) fn member_dial_allows(w: &World, site: FileId, decl_file: &File, vis: Vis) -> bool {
    let site_pkg = w.file(site).stamp.module.as_deref();
    let decl_pkg = decl_file.stamp.module.as_deref();
    // cross-package (including two different unnamed files — each
    // unnamed file is its own single-file world): only `public`
    // passes, the compiler's carried-row strictness
    if site != w.id_of(decl_file) && (decl_pkg.is_none() || site_pkg != decl_pkg) {
        return vis == Vis::Pub;
    }
    let tree = crate::resolve::mods::PkgTree::of(w, decl_pkg, site);
    let from = tree.module_of(site);
    let def = tree.module_of(w.id_of(decl_file));
    match (from, def) {
        (Some(f), Some(d)) => tree.vis_crosses(f, d, vis),
        _ => false,
    }
}

/// the receiver's type — the node-derived answer: the receiver value
/// (`self` → the enclosing type), a path segment (capitalized and
/// primitive names spell themselves, locals ride the bindings — read
/// internally, never a caller-run pass — then module consts). The
/// member lookup keys on the QUALIFIED lane's answer first, else
/// [`Ty::head`] — as today
pub(crate) fn recv_ty(w: &World, file: FileId, pos: u32, recv: Recv) -> Option<Ty> {
    let ast = w.file(file).doc.ast();
    match recv {
        Recv::Expr(e) => match e {
            ExprRef::Self_(h) if !h.get(ast).is_ty => {
                // the enclosing type lives in the HOME file — the
                // only file whose spans index the cursor's
                // offsets (a foreign world file's byte spans are
                // its own text's coordinates and would steal the
                // answer whenever they overlap)
                enclosing_type(std::iter::once(w.file(file)), pos)
                    .map(|t| Ty::named(t.ident(), t.name().to_string()))
            }
            ExprRef::Path(ph) => {
                let segs = &ph.get(ast).segs;
                if segs.len() != 1 {
                    return None;
                }
                named_recv_ty(w, file, pos, segs[0].name)
            }
            ExprRef::Lit(h) => match h.get(ast).lit {
                // every string-literal form is a `str` receiver
                Lit::Str(_) | Lit::RawStr(_) => Some(Ty::named_wk("str")),
                _ => None,
            },
            ExprRef::FStr(_) => Some(Ty::named_wk("str")),
            _ => None,
        },
        Recv::Seg(n) => named_recv_ty(w, file, pos, n),
    }
}

/// a plain name receiver's TYPE — capitalized and primitive spellings
/// name themselves; anything else is the bindings' resolve (the
/// declared-or-inferred type — the FULL type, so the qualified lane
/// can walk it), then the module consts (the HEAD only — a computed
/// head keys a name, never the qualified walk). The name text is the
/// tree `Name`'s own span read (the interner is never read backwards)
fn named_recv_ty(w: &World, file: FileId, pos: u32, n: rut_ast::Name) -> Option<Ty> {
    let doc = w.file(file);
    let text = doc.doc.text(n.span);
    if crate::doc::is_cap(text) || crate::doc::is_primitive_ty(text) {
        return Some(Ty::named(n.ident, text.to_string()));
    }
    let b = rut_ast::resolve_binding(doc.doc.bindings(), pos, n.ident)?;
    binding_ty(w, file, b).or_else(|| {
        let files: Vec<&File> = w.chain(file).map(|id| w.file(id)).collect();
        // the module-const receiver keys the HEAD only — the type kept
        // when its head is a bare name (a computed head keys a name,
        // never the qualified walk)
        crate::resolve::ty_infer::module_const_ty(files, n.ident)
            .and_then(|t| t.head_ident().map(|_| t))
    })
}

/// a plain name receiver — capitalized and primitive spellings
/// name themselves; anything else is the bindings' resolve (the
/// declared-or-inferred head) then the module consts. A QUALIFIED
/// annotation (`c: m::Counter`) resolves through the TYPE
/// ladder's qualified lane to its declaring view; the view's bare
/// name then reaches the type through the computed-head lane
/// ([`type_via_imports`](super::type_via_imports)). The answer is
/// the head's interner id (the ids compare — the callee door keys
/// on it).
pub(crate) fn named_recv(w: &World, file: FileId, pos: u32, n: rut_ast::Name) -> Option<IdentId> {
    let doc = w.file(file);
    let text = doc.doc.text(n.span);
    if crate::doc::is_cap(text) || crate::doc::is_primitive_ty(text) {
        return Some(n.ident);
    }
    let b = rut_ast::resolve_binding(doc.doc.bindings(), pos, n.ident)?;
    binding_ty(w, file, b)
        .and_then(|t| {
            let t = canonical_ty(w, file, &t);
            qualified_ty_ident(w, file, &t).or_else(|| t.head_ident())
        })
        .or_else(|| {
            let files: Vec<&File> = w.chain(file).map(|id| w.file(id)).collect();
            crate::resolve::ty_infer::module_const_ty(files, n.ident).and_then(|t| t.head_ident())
        })
}

/// a qualified TYPE annotation's resolution — `m::Counter` as
/// written resolves through the TYPE ladder's qualified lane (the
/// own family — `resolve_qualified_ty`'s law) to its declaring
/// view; the view's interner id is the type head the member lane
/// then keys. `None` when the spelling is unqualified or the
/// lane misses — [`Ty::head_ident`] keeps the old shape then.
pub(crate) fn qualified_ty_ident(w: &World, file: FileId, t: &Ty) -> Option<IdentId> {
    let Shape::Named { segs, .. } = &t.shape else {
        return None;
    };
    if segs.len() < 2 {
        return None;
    }
    super::qualified_scope(w, file, segs, true)?
        .types
        .first()
        .map(|t| t.ident())
}

/// a binding row's type — the world-shaped door over the ONE row
/// pricer ([`crate::resolve::ty_infer::binding_ty`]): the same window
/// `expr_ty` rides (the chain as the inference window, the qualified
/// lane as the hook). The row laws — a destructured row's positional
/// tuple element, a loop var's iterated element — live in the pricer,
/// never here
pub(crate) fn binding_ty(w: &World, file: FileId, b: &Binding) -> Option<Ty> {
    let (files, qual) = window(w, file);
    crate::resolve::ty_infer::binding_ty(w.file(file), &files, b, &qual)
}

/// expand a transparent alias through the queried file's scope — the
/// member lanes' canonical form (`type Ages = map<str, i32>` resolves
/// members/index reads/loops as the table). Only a table target is
/// substituted; a non-map alias keeps its spelled name.
pub(crate) fn canonical_ty(w: &World, file: FileId, t: &Ty) -> Ty {
    let out = t.canonical(|id| {
        let view =
            super::type_decl(w, file, id).or_else(|| super::type_via_imports(w, file, id))?;
        if view.form() != TyForm::Alias {
            return None;
        }
        let ast = view.file.doc.ast();
        let d = view.h.downcast::<rut_ast::AliasNode>()?;
        Some(Ty::of(view.file, d.get(ast).target))
    });
    if out.map_pair().is_some() {
        out
    } else {
        t.clone()
    }
}

/// is a record literal's head the builtin table (the alias included)?
/// The literal's head type decides map vs data: a map's entry key is a
/// value use, a data literal's key is a field label.
pub(crate) fn record_lit_is_map(w: &World, file: FileId, lit: AnyHandle) -> bool {
    let Some(h) = lit.downcast::<RecordLitNode>() else {
        return false;
    };
    let f = w.file(file);
    let ast = f.doc.ast();
    let ty = Ty::of(f, h.get(ast).ty);
    canonical_ty(w, file, &ty).map_pair().is_some()
}

/// the resolver family's expression door — the display-side type
/// of `e`, the world as the file window (the receiver resolver
/// generalized: literals → primitives, paths → the bindings (read
/// internally) and module const, calls → the callee's written ret,
/// member chains → the member lanes). The hook rides the value
/// ladder with the queried file's OWN stamp — the
/// ancestor's edge and the own-pkg head resolve exactly as the
/// spelling lanes resolve them: a module-QUALIFIED callee
/// (`m::mk(..)`) resolves through the module-namespace lane (the
/// one home —
/// [`qualified_scope`](super::qualified_scope)) to its fn, and a BARE
/// callee through the file scope (the one home —
/// [`functions`](super::functions): what the doc binds, never the flat
/// unique-match a same-named fn elsewhere would break); the
/// written ret prices the call either way
pub(crate) fn expr_ty(w: &World, file: FileId, e: ExprRef) -> Option<Ty> {
    let (files, qual) = window(w, file);
    crate::resolve::ty_infer::expr_ty(w.file(file), &files, e, &qual)
}

/// the world as the inference window — the chain's files beside the
/// qualified-lane hook: the ONE spelling the world-shaped doors
/// (`expr_ty`, `binding_ty`) ride into the ty_infer family
fn window<'a>(
    w: &'a World,
    file: FileId,
) -> (
    Vec<&'a File>,
    impl Fn(&[IdentId], bool) -> Option<QualHit<'a>> + 'a,
) {
    let files: Vec<&'a File> = w.chain(file).map(|id| w.file(id)).collect();
    let qual = move |segs: &[IdentId], is_ty: bool| -> Option<QualHit<'a>> {
        if !is_ty && segs.len() == 1 {
            return super::functions(w, file, segs[0])
                .into_iter()
                .find(|f| f.owner().is_none())
                .map(QualHit::Fn);
        }
        let scope = super::qualified_scope(w, file, segs, is_ty)?;
        Some(if is_ty {
            let t = scope.types.first()?;
            QualHit::Ty(Ty::named(t.ident(), t.name().to_string()))
        } else {
            QualHit::Fn(scope.fns.into_iter().next()?)
        })
    };
    (files, qual)
}

/// the type's own body, keyed by declaring form — the ONE
/// form-keying home: the type node's own member list
/// ([`TyView::methods`]) read once, the declaring form naming the
/// verdict arm. Methods only — a field is not a callee (the fields
/// pass keys the form inline).
fn body_member<'a>(ty: TyView<'a>, member: IdentId) -> Option<MemberTarget<'a>> {
    let m = ty.methods().into_iter().find(|m| m.ident() == member)?;
    Some(match ty.form() {
        TyForm::Struct => MemberTarget::StructMember(m),
        TyForm::Primitive => MemberTarget::PrimitiveMember(m),
        TyForm::Interface => MemberTarget::IfaceMember(m),
        // an enum's members are variants and an alias transparent —
        // neither carries a method list, so `find` never answers for
        // them
        TyForm::Enum | TyForm::Alias => return None,
    })
}

/// THE CALLEE DOOR — where the member named `member` on `ty_id`
/// declares, over ANY file window (the chain door below and the
/// inference pass's slice share the body — the [`enclosing_type`]
/// precedent: one law, two shapes). Per file in window order: a
/// member declared in the type's own body answers FINAL (never a
/// same-named method from another file leaks past it — the
/// known-receiver-is-final law), else the method whose owner is the
/// target type's id. UNGATED by design — the panel owns refusals;
/// the display family (type inlay, param hints, signature help)
/// prices what the door answers.
pub(crate) fn member_callee_in<'a, I>(
    files: I,
    ty_id: IdentId,
    member: IdentId,
) -> Option<MemberTarget<'a>>
where
    I: IntoIterator<Item = &'a File>,
{
    for i in files.into_iter() {
        if let Some(hit) = i.ty(ty_id).and_then(|t| body_member(t, member)) {
            return Some(hit);
        }
        for f in i.fns() {
            if f.ident() == member && f.owner_ident() == Some(ty_id) {
                return Some(MemberTarget::Method(f));
            }
        }
    }
    None
}

/// THE callee door over the world — [`member_callee_in`] over
/// `w.chain(file)`: the feature names the receiver's type head, the
/// verdict prices the call.
pub(crate) fn member_callee<'a>(
    w: &'a World,
    file: FileId,
    ty_id: IdentId,
    member: IdentId,
) -> Option<MemberTarget<'a>> {
    member_callee_in(w.chain(file).map(|id| w.file(id)), ty_id, member)
}

/// the callee verdict's fn view — a body member wraps into the
/// [`FnView`] over its own node (the `MethodDeclNode` downcast is
/// infallible by the door's contract: [`body_member`] answers method
/// rows only), an owner-matched method rides as recorded; an enum
/// variant is no callee — nothing prices
pub(crate) fn callee_fn_view(t: MemberTarget<'_>) -> Option<FnView<'_>> {
    match t {
        MemberTarget::Method(f) => Some(f),
        MemberTarget::StructMember(m)
        | MemberTarget::PrimitiveMember(m)
        | MemberTarget::IfaceMember(m) => Some(FnView {
            file: m.file,
            h: m.h,
        }),
        MemberTarget::EnumMember(_) => None,
    }
}

/// the unique free fn by id over ANY file window — the `call_ty`
/// law's body, shared with the chain door below and the inference
/// pass (one law, two shapes, the [`enclosing_type`] precedent): fns
/// named `id` with no owner; exactly one, else `None` (ambiguity is
/// a miss, never a wrong answer).
pub(crate) fn unique_free_fn_in<'a, I>(files: I, id: IdentId) -> Option<FnView<'a>>
where
    I: IntoIterator<Item = &'a File>,
{
    let hits: Vec<FnView<'a>> = files
        .into_iter()
        .flat_map(|f| f.fns())
        .filter(|f| f.ident() == id && f.owner().is_none())
        .collect();
    match hits.as_slice() {
        [one] => Some(*one),
        _ => None,
    }
}

/// THE unique-free-fn door — [`unique_free_fn_in`] over
/// `w.chain(file)`, the typed answer ([`Def`]): the free callee
/// resolves exactly once across the world, else it does not resolve.
pub(crate) fn unique_free_fn(w: &World, file: FileId, id: IdentId) -> Option<Def> {
    unique_free_fn_in(w.chain(file).map(|fid| w.file(fid)), id).map(|f| Def::Node {
        file: w.id_of(f.file),
        node: f.h,
    })
}

/// the interface named `id` — the file scope's answer
/// ([`type_decl`](super::type_decl)) with the computed-head fallback (a
/// value-reached receiver's interface), cut to the interface form
/// (the declaration and the observing receiver may live in
/// different files). The use-both gate reads this answer — a
/// foreign interface resolves only once the document names it.
pub(crate) fn iface_decl<'a>(w: &'a World, file: FileId, id: IdentId) -> Option<TyView<'a>> {
    super::type_decl(w, file, id)
        .or_else(|| super::type_via_imports(w, file, id))
        .filter(|t| t.form() == TyForm::Interface)
}

// ---- the enclosing-type walk (the self-receiver's resolver) ----

/// the type whose body contains `pos` — a struct/interface body,
/// or the owner of the enclosing body method. Over
/// any file window (the queried file alone or the inference pass's
/// slice — one law, two shapes).
pub(crate) fn enclosing_type<'a, I>(files: I, pos: u32) -> Option<TyView<'a>>
where
    I: IntoIterator<Item = &'a File>,
{
    let mut best: Option<(u32, TyView<'a>)> = None;
    for f in files {
        for t in f.types() {
            if t.form() == TyForm::Enum || !contains(t.span(), pos) {
                continue;
            }
            if best
                .map(|(l, _)| t.span().hi - t.span().lo < l)
                .unwrap_or(true)
            {
                best = Some((t.span().hi - t.span().lo, t));
            }
        }
        for fv in f.fns() {
            // the body method's owner — the owner id IS the type's
            // name
            let Some(owner_id) = fv.owner_ident() else {
                continue;
            };
            if let Some(t) = f.ty(owner_id) {
                if contains(fv.span(), pos)
                    && best
                        .map(|(l, _)| fv.span().hi - fv.span().lo < l)
                        .unwrap_or(true)
                {
                    best = Some((fv.span().hi - fv.span().lo, t));
                }
            }
        }
    }
    best.map(|(_, t)| t)
}

/// is `pos` inside `sp`? — the span-containment predicate the
/// enclosing-type walk reads
fn contains(sp: Span, pos: u32) -> bool {
    sp.lo <= pos && pos < sp.hi
}

// ---- the member law's verdict types (the shared resolver's shape) ----

/// The member-lookup verdict: found (a resolved declaration target), a
/// final miss (the receiver's type is known — the gate or a genuine
/// miss), or an unknown receiver (the caller may fall through to the
/// bare-name search).
pub(crate) enum MemberHit<'a> {
    Found(MemberTarget<'a>),
    None,
    UnknownReceiver,
}

/// where a member of `recv` actually declares — one arm per declaring
/// form: the verdict the member door answers (hover, definition,
/// completion) and the callee door prices (type inlay, param hints,
/// signature help). The views carry the owning type beside the node;
/// the vis gate reads the arm.
pub(crate) enum MemberTarget<'a> {
    /// a CLASS's own-body member; carries the vis dial
    StructMember(MemberView<'a>),
    /// a PRIMITIVE's member — compiler-lowered contract
    PrimitiveMember(MemberView<'a>),
    /// an enum member
    EnumMember(MemberView<'a>),
    /// a body method
    Method(FnView<'a>),
    /// an interface's declared member
    IfaceMember(MemberView<'a>),
}

/// interface names the open document imports — the import-both gate's
/// document side: a foreign interface's members resolve only when its
/// name appears here; an interface declared in this document is in
/// scope natively. Derived from the head doc's own import edges —
/// the locally-bound names' interner ids (the ids compare).
pub(crate) fn used_ifaces(doc_head: &File) -> HashSet<IdentId> {
    let ast = doc_head.doc.ast();
    let mut out = HashSet::new();
    for &h in doc_head.import_handles() {
        let Some(u) = h.downcast::<ImportNode>() else {
            continue;
        };
        let d = u.get(ast);
        let rut_ast::ImportClause::Named(names) = &d.clause else {
            continue;
        };
        out.extend(names.iter().map(|n| n.alias.unwrap_or(n.name).ident));
    }
    out
}
