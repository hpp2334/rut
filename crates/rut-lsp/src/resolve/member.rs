//! The member law's resolver family — where a member of a receiver
//! actually declares. One rule for every host: hover, definition, and
//! completion share [`member`] and the doors beneath it (the receiver
//! resolver, the bindings read internally, the type's own body →
//! enum → inherent-impl → interface gates with the use-both rule).
//! [`MemberHit`] is the verdict shape every consumer matches on.

use std::collections::HashSet;

use rut_ast::{
    AnyHandle, Binding, ExprRef, IdentId, Lit, MethodDeclNode, StructLitNode, UseNode, Vis,
};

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
    derived: Option<(Option<IdentId>, Recv)>,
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
    derived: Option<(Option<IdentId>, Recv)>,
) -> MemberHit<'a> {
    let ast = w.file(file).doc.ast();
    let Some((member, recv)) = derived else {
        return MemberHit::UnknownReceiver;
    };
    let Some(member) = member else {
        // the incomplete shape (`recv.` at the typing edge): the
        // member is being typed — nothing to resolve yet
        return MemberHit::UnknownReceiver;
    };
    let member_text = ast.name(member);
    // the receiver's type: the bindings' resolve, else the
    // expression door (a chained receiver — `m::mk(41).bump()` —
    // types through its call's written ret, the same door the
    // completion tier rides). The lookup keys on the QUALIFIED
    // lane's answer first, else the type's head
    let ty = recv_ty(w, file, pos, recv).or_else(|| match recv {
        Recv::Expr(e) => expr_ty(w, file, e).map(|t| t.headed()),
        _ => None,
    });
    let Some(ty) = ty else {
        return MemberHit::UnknownReceiver;
    };
    resolve_on_ty(w, file, pos, ty, member_text)
}

/// the member law's post-receiver half — given the receiver's type,
/// where its member declares. The spelling/resolve half lives in
/// [`member_derived`]; the struct-literal label lane reaches this
/// same body through [`field_init`] (one member law, two entries).
fn resolve_on_ty<'a>(
    w: &'a World,
    file: FileId,
    _pos: u32,
    ty: Ty,
    member_text: &str,
) -> MemberHit<'a> {
    let ty = canonical_ty(w, file, &ty);
    let ty_name = qualified_ty_name(w, file, &ty).unwrap_or_else(|| ty.head());
    // an interface receiver: the declared signatures ARE the members —
    // satisfaction is structural (a type qualifies by having the
    // members), so no impl lookup rides this path. The use-both gate:
    // a foreign interface's members resolve only when this document
    // names the interface in a `use`; an interface declared here is
    // in scope natively
    if let Some(iface) = iface_decl(w, file, &ty_name) {
        if !std::ptr::eq(iface.file, w.file(file))
            && !used_ifaces(w.file(file)).contains(iface.name())
        {
            return MemberHit::None;
        }
        if let Some(m) = iface
            .methods()
            .into_iter()
            .find(|m| m.name() == member_text)
        {
            return MemberHit::Found(MemberTarget::IfaceMember(m));
        }
        return MemberHit::None;
    }
    // the receiver's type head is a COMPUTED string (the inferred
    // `RequestBuilder` behind `let b = builder()`), not a spelling
    // the file binds — the file scope answers first, the doc's
    // import pkgs the fallback ([`type_via_imports`])
    let ty = match super::type_decl(w, file, &ty_name)
        .or_else(|| super::type_via_imports(w, file, &ty_name))
    {
        Some(t) => t,
        None => return MemberHit::UnknownReceiver,
    };
    // a member declared in the type's own body first — the form-keyed
    // answer is FINAL over the member sweep
    if let Some(hit) = body_member(ty, member_text) {
        return MemberHit::Found(hit);
    }
    if ty.form() == TyForm::Enum {
        // `Color::Red` — the member IS an enum member; hover shows the enum
        if let Some(m) = ty.fields().into_iter().find(|f| f.name() == member_text) {
            return MemberHit::Found(MemberTarget::EnumMember(m));
        }
        return MemberHit::None;
    }
    // fields — only class/struct bodies carry them (the `host struct`
    // row IS a struct); the declaring form keys the arm
    if let Some(m) = ty.fields().into_iter().find(|f| f.name() == member_text) {
        return MemberHit::Found(match ty.form() {
            TyForm::Class => MemberTarget::ClassMember(m),
            _ => MemberTarget::StructMember(m),
        });
    }
    // owner-matched body methods in the same package — the
    // duplicate-type sweep: the owner string IS the target type's
    // name, never a spelling the file binds. The mounted-over-embed
    // law rides ([`type_decl`]'s): the world may carry the same owner
    // twice — the dep walk's real origins and the ambient surface
    // answering for a name nothing mounted — and the mount wins. The
    // sweep stays inside the resolved type's OWN package (a
    // same-named type in another package owns its own methods, never
    // these)
    let ty_pkg = ty.file.stamp.module.as_deref();
    let mut hits: Vec<(&File, FnView<'a>)> = Vec::new();
    for id in w.chain(file) {
        let f = w.file(id);
        if f.stamp.module.as_deref() != ty_pkg {
            continue;
        }
        for fv in f.fns() {
            if fv.name() == member_text && fv.owner().as_deref() == Some(ty_name.as_str()) {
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

/// the struct-literal label lane — a `Point { x: 1 }` label `x` is
/// the type's field, resolved through the SAME member law: the
/// literal types itself (its written type), then [`resolve_on_ty`]
/// answers. One member law, two entry shapes (the receiver path is
/// the other).
pub(crate) fn field_init<'a>(
    w: &'a World,
    file: FileId,
    pos: u32,
    lit: AnyHandle,
    name: IdentId,
) -> MemberHit<'a> {
    let ast = w.file(file).doc.ast();
    let Some(h) = lit.downcast::<StructLitNode>() else {
        return MemberHit::UnknownReceiver;
    };
    let Some(ty) = expr_ty(w, file, ExprRef::Struct(h)) else {
        return MemberHit::UnknownReceiver;
    };
    resolve_on_ty(w, file, pos, ty, ast.name(name))
}

/// the resolved target's half of the member-vis gate — the same
/// law the completion tier applies per row: the verdict names the
/// declaring form and the gate reads the arm. A class's members and
/// body methods dial; a struct's body methods dial while its fields
/// stay public by law; enum variants are the enum lane's rows,
/// interface signatures already answered behind the use-both gate,
/// and the primitive rows are compiler-lowered (no dial — the
/// engine's own contract).
fn target_visible(w: &World, file: FileId, target: &MemberTarget<'_>) -> bool {
    match target {
        MemberTarget::ClassMember(m) => member_dial_allows(w, file, m.file, m.vis()),
        MemberTarget::StructMember(m) => {
            // a struct's field is always public; a body METHOD takes
            // the visibility dial exactly like a class's
            if m.h.downcast::<MethodDeclNode>().is_some() {
                member_dial_allows(w, file, m.file, m.vis())
            } else {
                true
            }
        }
        MemberTarget::PrimitiveMember(_)
        | MemberTarget::EnumMember(_)
        | MemberTarget::IfaceMember(_) => true,
        MemberTarget::Method(f) => member_dial_allows(w, file, f.file, f.vis()),
    }
}

/// the member dial — may the queried file see a member declared
/// in `decl` with visibility `vis`? The site context is the
/// queried file's own stamp: cross-package — the decl file names a
/// package the site is not in, and a `None` site pkg is foreign to
/// every named pkg — only `pub` passes, the compiler's carried-row
/// strictness; same package (the unnamed files included) the
/// `vis_crosses` predicate verbatim, already the position-path
/// tier's gate.
pub(crate) fn member_dial_allows(w: &World, site: FileId, decl_file: &File, vis: Vis) -> bool {
    if let Some(p) = decl_file.stamp.module.as_deref() {
        if w.file(site).stamp.module.as_deref() != Some(p) {
            return vis == Vis::Pub;
        }
    }
    rut_lir::check::vis_crosses(
        w.file(site).stamp.mod_path.as_deref().unwrap_or(""),
        crate::resolve::mods::mod_path_of(decl_file),
        vis,
    )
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
                enclosing_type(std::iter::once(w.file(file)), pos).map(|t| Ty::named(t.name()))
            }
            ExprRef::Path(ph) => {
                let segs = &ph.get(ast).segs;
                if segs.len() != 1 {
                    return None;
                }
                named_recv_ty(w, file, pos, segs[0].name.ident)
            }
            ExprRef::Lit(h) => match h.get(ast).lit {
                // every string-literal form is a `str` receiver
                Lit::Str(_) | Lit::RawStr(_) => Some(Ty::named("str")),
                _ => None,
            },
            ExprRef::FStr(_) => Some(Ty::named("str")),
            _ => None,
        },
        Recv::Seg(id) => named_recv_ty(w, file, pos, id),
    }
}

/// a plain name receiver's TYPE — capitalized and primitive spellings
/// name themselves; anything else is the bindings' resolve (the
/// declared-or-inferred type — the FULL type, so the qualified lane
/// can walk it), then the module consts (the HEAD only — a computed
/// head keys a name, never the qualified walk)
fn named_recv_ty(w: &World, file: FileId, pos: u32, id: IdentId) -> Option<Ty> {
    let doc = w.file(file);
    let text = doc.doc.ast().name(id);
    if crate::doc::is_cap(text) || crate::doc::is_primitive_ty(text) {
        return Some(Ty::named(text));
    }
    let b = rut_ast::resolve_binding(doc.doc.bindings(), pos, id)?;
    binding_ty(w, file, b).or_else(|| {
        let files: Vec<&File> = w.chain(file).map(|id| w.file(id)).collect();
        crate::resolve::ty_infer::module_const_ty(files, text).map(|t| t.headed())
    })
}

/// a plain name receiver — capitalized and primitive spellings
/// name themselves; anything else is the bindings' resolve (the
/// declared-or-inferred head) then the module consts. A QUALIFIED
/// annotation (`c: m::Counter`) resolves through the TYPE
/// ladder's qualified lane to its declaring view; the view's bare
/// name then reaches the type through the computed-head lane
/// ([`type_via_imports`](super::type_via_imports))
pub(crate) fn named_recv(w: &World, file: FileId, pos: u32, id: IdentId) -> Option<String> {
    let doc = w.file(file);
    let text = doc.doc.ast().name(id);
    if crate::doc::is_cap(text) || crate::doc::is_primitive_ty(text) {
        return Some(text.to_string());
    }
    let b = rut_ast::resolve_binding(doc.doc.bindings(), pos, id)?;
    binding_ty(w, file, b)
        .map(|t| {
            let t = canonical_ty(w, file, &t);
            qualified_ty_name(w, file, &t).unwrap_or_else(|| t.head())
        })
        .or_else(|| {
            let files: Vec<&File> = w.chain(file).map(|id| w.file(id)).collect();
            crate::resolve::ty_infer::module_const_ty(files, text).map(|t| t.head())
        })
}

/// a qualified TYPE annotation's resolution — `m::Counter` as
/// written resolves through the TYPE ladder's qualified lane (the
/// own family — `resolve_qualified_ty`'s law) to its declaring
/// view; the view's bare name is the type head the member lane
/// then resolves. `None` when the spelling is unqualified or the
/// lane misses — [`Ty::head`] keeps the old shape then.
pub(crate) fn qualified_ty_name(w: &World, file: FileId, t: &Ty) -> Option<String> {
    let Shape::Named { segs, .. } = &t.shape else {
        return None;
    };
    if segs.len() < 2 {
        return None;
    }
    super::qualified_scope(w, file, segs, true)?
        .types
        .first()
        .map(|t| t.name().to_string())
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
    let out = t.canonical(|name| {
        let view =
            super::type_decl(w, file, name).or_else(|| super::type_via_imports(w, file, name))?;
        if view.form() != TyForm::Alias {
            return None;
        }
        let ast = view.file.doc.ast();
        let d = view.h.downcast::<rut_ast::AliasNode>()?;
        Some(Ty::of(ast, d.get(ast).target))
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
    let Some(h) = lit.downcast::<StructLitNode>() else {
        return false;
    };
    let ty = Ty::of(w.file(file).doc.ast(), h.get(w.file(file).doc.ast()).ty);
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
    impl Fn(&[String], bool) -> Option<QualHit<'a>> + 'a,
) {
    let files: Vec<&'a File> = w.chain(file).map(|id| w.file(id)).collect();
    let qual = move |segs: &[String], is_ty: bool| -> Option<QualHit<'a>> {
        if !is_ty && segs.len() == 1 {
            return super::functions(w, file, &segs[0])
                .into_iter()
                .find(|f| f.owner().is_none())
                .map(QualHit::Fn);
        }
        let scope = super::qualified_scope(w, file, segs, is_ty)?;
        Some(if is_ty {
            QualHit::Ty(Ty::named(scope.types.first()?.name()))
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
fn body_member<'a>(ty: TyView<'a>, member: &str) -> Option<MemberTarget<'a>> {
    let m = ty.methods().into_iter().find(|m| m.name() == member)?;
    Some(match ty.form() {
        TyForm::Class => MemberTarget::ClassMember(m),
        TyForm::Struct => MemberTarget::StructMember(m),
        TyForm::Primitive => MemberTarget::PrimitiveMember(m),
        TyForm::Interface => MemberTarget::IfaceMember(m),
        // an enum's members are variants and an alias transparent —
        // neither carries a method list, so `find` never answers for
        // them
        TyForm::Enum | TyForm::Alias => return None,
    })
}

/// THE CALLEE DOOR — where the member named `member` on `ty_name`
/// declares, over ANY file window (the chain door below and the
/// inference pass's slice share the body — the [`enclosing_type`]
/// precedent: one law, two shapes). Per file in window order: a
/// member declared in the type's own body answers FINAL (never a
/// same-named method from another file leaks past it — the
/// known-receiver-is-final law), else the method whose owner is the
/// target type's name. UNGATED by design — the panel owns refusals;
/// the display family (type inlay, param hints, signature help)
/// prices what the door answers.
pub(crate) fn member_callee_in<'a, I>(
    files: I,
    ty_name: &str,
    member: &str,
) -> Option<MemberTarget<'a>>
where
    I: IntoIterator<Item = &'a File>,
{
    for i in files.into_iter() {
        if let Some(hit) = i.ty(ty_name).and_then(|t| body_member(t, member)) {
            return Some(hit);
        }
        for f in i.fns() {
            if f.name() == member && f.owner().as_deref() == Some(ty_name) {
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
    ty_name: &str,
    member: &str,
) -> Option<MemberTarget<'a>> {
    member_callee_in(w.chain(file).map(|id| w.file(id)), ty_name, member)
}

/// the callee verdict's fn view — a body member wraps into the
/// [`FnView`] over its own node (the `MethodDeclNode` downcast is
/// infallible by the door's contract: [`body_member`] answers method
/// rows only), an owner-matched method rides as recorded; an enum
/// variant is no callee — nothing prices
pub(crate) fn callee_fn_view(t: MemberTarget<'_>) -> Option<FnView<'_>> {
    match t {
        MemberTarget::Method(f) => Some(f),
        MemberTarget::ClassMember(m)
        | MemberTarget::StructMember(m)
        | MemberTarget::PrimitiveMember(m)
        | MemberTarget::IfaceMember(m) => Some(FnView {
            file: m.file,
            h: m.h,
        }),
        MemberTarget::EnumMember(_) => None,
    }
}

/// the unique free fn by name over ANY file window — the `call_ty`
/// law's body, shared with the chain door below and the inference
/// pass (one law, two shapes, the [`enclosing_type`] precedent): fns
/// named `name` with no owner; exactly one, else `None` (ambiguity is
/// a miss, never a wrong answer).
pub(crate) fn unique_free_fn_in<'a, I>(files: I, name: &str) -> Option<FnView<'a>>
where
    I: IntoIterator<Item = &'a File>,
{
    let hits: Vec<FnView<'a>> = files
        .into_iter()
        .flat_map(|f| f.fns())
        .filter(|f| f.name() == name && f.owner().is_none())
        .collect();
    match hits.as_slice() {
        [one] => Some(*one),
        _ => None,
    }
}

/// THE unique-free-fn door — [`unique_free_fn_in`] over
/// `w.chain(file)`, the typed answer ([`Def`]): the free callee
/// resolves exactly once across the world, else it does not resolve.
pub(crate) fn unique_free_fn(w: &World, file: FileId, name: &str) -> Option<Def> {
    unique_free_fn_in(w.chain(file).map(|id| w.file(id)), name).map(|f| Def::Node {
        file: w.id_of(f.file),
        node: f.h,
    })
}

/// the class's designated constructor — a body method
/// `[constructor] pub fn new(..) -> Self` — the ctor hover /
/// signature-help lanes' shared door. The sweep is the RESOLVED
/// class's OWN FILE's, never a name-keyed flat sweep over the
/// world (the compiler's member-home rule: a class's members live in
/// its own body — module ↔ file is 1:1 — so a
/// same-named class in another package can never donate a ctor,
/// and a cross-module `[constructor]` impl is NOT a ctor of that
/// class). First hit in the file's own source order (the checker
/// enforces one `[constructor]` per class). A newtype never
/// answers here — the checker refuses the marker on a newtype
/// (the engine's `Ctx::class_ctors` law: a newtype never
/// registers; its call surface already IS the mint), so the
/// newtype arm never rides this sweep.
pub(crate) fn constructor_of(ty: TyView<'_>) -> Option<FnView<'_>> {
    let ty_name = ty.name();
    let ast = ty.file.doc.ast();
    for f in ty.file.fns() {
        if f.owner().as_deref() != Some(ty_name) {
            continue;
        }
        if let Some(m) = f.h.downcast::<MethodDeclNode>() {
            if m.get(ast).marker() == Some(rut_core::sym::CONSTRUCTOR_MARKER) {
                return Some(f);
            }
        }
    }
    None
}

/// the interface named `name` — the file scope's answer
/// ([`type_decl`](super::type_decl)) with the computed-head fallback (a
/// value-reached receiver's interface), cut to the interface form
/// (the declaration and the observing receiver may live in
/// different files). The use-both gate reads this answer — a
/// foreign interface resolves only once the document names it.
pub(crate) fn iface_decl<'a>(w: &'a World, file: FileId, name: &str) -> Option<TyView<'a>> {
    super::type_decl(w, file, name)
        .or_else(|| super::type_via_imports(w, file, name))
        .filter(|t| t.form() == TyForm::Interface)
}

// ---- the enclosing-type walk (the self-receiver's resolver) ----

/// the type whose body contains `pos` — a class/struct/interface body,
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
            // the body method's owner — the owner string IS the type's
            // name
            let Some(target) = fv.owner() else {
                continue;
            };
            if let Some(t) = f.ty(&target) {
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
    ClassMember(MemberView<'a>),
    /// a STRUCT's member — its fields carry no dial (always public),
    /// its body methods take the vis dial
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

/// interface names the open document `use`s — the use-both gate's
/// document side: a foreign interface's members resolve only when its
/// name appears here; an interface declared in this document is in
/// scope natively. Derived from the head doc's own use edges.
pub(crate) fn used_ifaces(doc_head: &File) -> HashSet<String> {
    let ast = doc_head.doc.ast();
    let mut out = HashSet::new();
    for &h in doc_head.use_handles() {
        let Some(u) = h.downcast::<UseNode>() else {
            continue;
        };
        let d = u.get(ast);
        out.extend(d.names.iter().map(|n| ast.name(n.ident).to_string()));
    }
    out
}
