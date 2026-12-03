//! The pass-2 member walk (`members`): a type's own body declares its
//! methods, so marker validation and the constructor / disposal
//! registration read the DataDecl directly.

use super::*;

impl<'a> Ctx<'a> {
    /// Pass 2 — a struct/class decl's body members: the marker
    /// validation (the closed set and each contract's signature), the
    /// duplicate-method check, the `[constructor]` designation, and the
    /// eager `[disposal]` queue.
    pub(crate) fn validate_data_members(&mut self, name: IdentId, d: &DataDecl) {
        let mut mths: Vec<(IdentId, Handle<MethodDeclNode>)> = Vec::new();
        for &(n, mh) in &d.methods {
            mths.push((n, mh));
        }
        let param_env: Vec<(IdentId, TypeId)> = d
            .generics
            .iter()
            .map(|&p| (p, self.param_placeholder(p)))
            .collect();
        let sp = mths
            .first()
            .map(|(_, m)| m.span(self.ast))
            .unwrap_or(self.ast.root().span(self.ast));
        self.validate_markers(name, d, &mths, &param_env, sp);
        // duplicate method names within the one body
        for (i, (n, mnode)) in mths.iter().enumerate() {
            if mths[..i].iter().any(|(pn, _)| pn == n) {
                self.err(
                    mnode.span(self.ast),
                    format!(
                        "duplicate method `{}` on `{}`",
                        self.name(*n),
                        self.name(name)
                    ),
                );
            }
        }
        // the engine calls a `[disposal]` member with NO call site: its
        // body queues eagerly, so the per-type disposal row finds a
        // compiled fn (an `[iterable]` member binds at its for-of sites
        // like any method)
        let disposal = sym::DISPOSAL_MARKER;
        let marked: Vec<IdentId> = mths
            .iter()
            .filter(|(_, m)| m.get(self.ast).marker() == Some(disposal))
            .map(|(n, _)| *n)
            .collect();
        // the `[constructor]` designation registers here — the 1-seg
        // call's fallback reads it (`Point(..)` lowers exactly like
        // `Point.<member>(..)`); a call-site consumer, so no eager
        // queue and no engine row
        let constructor = sym::CONSTRUCTOR_MARKER;
        if let Some((cn, _)) = mths
            .iter()
            .find(|(_, m)| m.get(self.ast).marker() == Some(constructor))
        {
            self.class_ctors.insert(name, *cn);
        }
        for n in marked {
            self.ensure_inst(Inst {
                key: FnKey::Method {
                    data: name,
                    name: n,
                },
                subst: vec![],
                iface_origins: vec![],
            });
        }
    }

    /// The bracket markers' CHECKER half: the parser accepts any
    /// `[word]`, this validates the DESIGNATED SURFACES' closed set and
    /// each surface's law.
    ///
    /// - the set: `[disposal]`, `[iterable]`, `[constructor]` — the
    ///   three designated surfaces, nothing else marks;
    /// - at most one per surface per class (a second `[disposal]`
    ///   member has no slot to fill; a second `[constructor]` leaves
    ///   `Type(..)` ambiguous — the duplicate names both members);
    /// - body-members-only (a type carries its own members, nowhere
    ///   else);
    /// - the signature per surface: `[disposal] fn <free>(mut self,
    ///   cx: DisposalContext)` — the name is FREE, the bracket
    ///   designates; the engine calls it at refcount zero, so the
    ///   target must be a CONCRETE struct/class (the row keys the
    ///   cell's type id; a generic type has no single concrete cell
    ///   type); `[iterable] fn <free>(self, emit: fn(E) -> bool)` — the
    ///   element type falls out of the marked member's own signature;
    ///   `[constructor] fn <free>(..) -> Self | ?Self` — class targets
    ///   only, no receiver: the call form `Type(..)` lowers exactly
    ///   like `Type.<member>(..)` (a call-site consumer, not an engine
    ///   row), so the visibility seal rides the member's `pub` and a
    ///   `?Self` return makes the call a try-construction. A newtype
    ///   never carries it — the newtype's `Name(v)` surface already IS
    ///   the construction.
    fn validate_markers(
        &mut self,
        tname: IdentId,
        d: &DataDecl,
        mths: &[(IdentId, Handle<MethodDeclNode>)],
        param_env: &[(IdentId, TypeId)],
        sp: rut_lexer::span::Span,
    ) {
        let disposal = sym::DISPOSAL_MARKER;
        let iterable = sym::ITERABLE_MARKER;
        let constructor = sym::CONSTRUCTOR_MARKER;
        for (i, (n, mnode)) in mths.iter().enumerate() {
            let md = mnode.get(self.ast);
            let Some(word) = md.marker() else { continue };
            if word != disposal && word != iterable && word != constructor {
                self.err(
                    mnode.span(self.ast),
                    format!(
                        "`[{}]` is not a designated surface — the closed marker set is `[disposal]`, `[iterable]`, and `[constructor]`",
                        self.name(word)
                    ),
                );
                continue;
            }
            if md.is_async() {
                self.err(
                    mnode.span(self.ast),
                    format!(
                        "`[{}]` marks a synchronous contract — `async` is not allowed here",
                        self.name(word)
                    ),
                );
            }
            // at most one per surface per type — only an EARLIER member
            // makes this one a duplicate (the later member is the one
            // the diagnostic names)
            let already = mths[..i].iter().any(|(pn, mh)| {
                let other = mh.get(self.ast);
                *pn != *n && other.marker() == Some(word)
            });
            if already {
                if word == constructor {
                    // the duplicate names BOTH member spellings — the
                    // call form `Type(..)` has to pick one
                    let other = mths[..i].iter().find(|(pn, mh)| {
                        let o = mh.get(self.ast);
                        *pn != *n && o.marker() == Some(word)
                    });
                    match other {
                        Some((on, _)) => self.err(
                            mnode.span(self.ast),
                            format!(
                                "`{}` already carries a `[constructor]` member — `{}` and `{}` both designate the construction surface; at most one per class (`{}(..)` must lower to one member)",
                                self.name(tname),
                                self.name(*on),
                                self.name(*n),
                                self.name(tname)
                            ),
                        ),
                        None => self.err(
                            mnode.span(self.ast),
                            format!(
                                "`{}` already carries a `[constructor]` member — at most one per class (`{}(..)` must lower to one member)",
                                self.name(tname),
                                self.name(tname)
                            ),
                        ),
                    }
                } else {
                    self.err(
                        mnode.span(self.ast),
                        format!(
                            "`{}` already carries a `[{}]` member — at most one per contract per class (the engine's slot is singular)",
                            self.name(tname),
                            self.name(word)
                        ),
                    );
                }
            }
            match word {
                w if w == disposal => {
                    if !d.generics.is_empty() {
                        self.err(
                            sp,
                            format!(
                                "`{}` cannot carry `[disposal]` — a generic type has no single concrete cell type; declare it on a concrete struct or class's own body (the engine's row keys the cell's type id)",
                                self.name(tname)
                            ),
                        );
                        continue;
                    }
                    if !matches!(self.types.kind(d.ty), TyKind::Data { .. }) {
                        self.err(
                            sp,
                            format!(
                                "`{}` cannot carry `[disposal]` — only a struct or class can (the engine calls the member on the record's cell at refcount zero)",
                                self.name(tname)
                            ),
                        );
                        continue;
                    }
                    // signature: `(self, cx: DisposalContext)` -> nil
                    let mut params = md.params.iter();
                    let has_self = params.next().is_some_and(|p| self.is_self_param(*p));
                    if !has_self {
                        self.err(
                            mnode.span(self.ast),
                            "a `[disposal]` member takes `self` first — the engine calls it on the pinned cell",
                        );
                    }
                    let cx_ok = match params.next().and_then(|p| self.param_ty(*p)) {
                        Some(t) => {
                            let ty = self.resolve_sig_ty(t, param_env, None);
                            self.types.type_at(ty).name == sym::DISPOSAL_CONTEXT
                        }
                        None => false,
                    };
                    if !cx_ok {
                        self.err(
                            mnode.span(self.ast),
                            "a `[disposal]` member's second parameter is `cx: DisposalContext` — the engine mints it per call",
                        );
                    }
                    if params.next().is_some() {
                        self.err(
                            mnode.span(self.ast),
                            "a `[disposal]` member takes exactly `(self, cx: DisposalContext)`",
                        );
                    }
                    if md
                        .ret
                        .map(|r| self.resolve_sig_ty(r, param_env, None))
                        .unwrap_or(TY_NIL)
                        != TY_NIL
                    {
                        self.err(
                            mnode.span(self.ast),
                            "a `[disposal]` member returns nil — the engine ignores any answer",
                        );
                    }
                    // (the engine calls the member with NO call site;
                    // the eager queue happens in validate_data_members)
                }
                w if w == iterable => {
                    // signature: `(self, emit: fn(E) -> bool)` -> nil —
                    // the element type falls out of the emit parameter
                    let mut params = md.params.iter();
                    let has_self = params.next().is_some_and(|p| self.is_self_param(*p));
                    if !has_self {
                        self.err(
                            mnode.span(self.ast),
                            "an `[iterable]` member takes a receiver — `fn <name>(self, emit: fn(E) -> bool)`",
                        );
                    }
                    let emit_ok = match params.next().and_then(|p| self.param_ty(*p)) {
                        Some(t) => {
                            let et = self.resolve_sig_ty(t, param_env, None);
                            // a fn type names the element directly; a
                            // target parameter (`emit: fn(E) -> bool`)
                            // falls out at instantiation
                            matches!(self.types.kind(et), TyKind::Fn { .. })
                                || param_env.iter().any(|(_, ph)| *ph == et)
                        }
                        None => false,
                    };
                    if !emit_ok {
                        self.err(
                            mnode.span(self.ast),
                            "an `[iterable]` member's second parameter is the emit callback — `emit: fn(E) -> bool` (`false` stops the iteration; the element type falls out of the marked member's signature)",
                        );
                    }
                    if params.next().is_some() {
                        self.err(
                            mnode.span(self.ast),
                            "an `[iterable]` member takes exactly `(self, emit: fn(E) -> bool)`",
                        );
                    }
                    if md
                        .ret
                        .map(|r| self.resolve_sig_ty(r, param_env, None))
                        .unwrap_or(TY_NIL)
                        != TY_NIL
                    {
                        self.err(
                            mnode.span(self.ast),
                            "an `[iterable]` member returns nil — the drive consumes through `emit`",
                        );
                    }
                }
                w if w == constructor => {
                    // NEWTYPES NEVER CARRY THE MARKER (Law 2a): the
                    // newtype's call surface (`Name(v)`) already IS the
                    // construction — the compile_newtype_ctor mint — and
                    // nothing designates it.
                    if d.newtype {
                        self.err(
                            sp,
                            format!(
                                "`{}` cannot carry `[constructor]` — the newtype's call surface (`{0}(v)`) already IS the construction; there is nothing to designate",
                                self.name(tname)
                            ),
                        );
                        continue;
                    }
                    // CLASS targets only (Law 4): a struct constructs by
                    // literal, an enum's members are its own singletons
                    match d.kind {
                        crate::check::DataKind::Class => {}
                        crate::check::DataKind::Struct => {
                            self.err(
                                sp,
                                format!(
                                    "`{}` cannot carry `[constructor]` — structs construct by literal (`{0} {{ .. }}`); the marker designates a class's call form",
                                    self.name(tname)
                                ),
                            );
                            continue;
                        }
                    }
                    // signature: NO receiver (the class itself is the
                    // call's subject) and the return is `Self` or `?Self`
                    if md.params.first().is_some_and(|p| self.is_self_param(*p)) {
                        self.err(
                            mnode.span(self.ast),
                            "a `[constructor]` member takes no receiver — `fn <free>(..) -> Self` (the call `Type(..)` spells the class, not a value)",
                        );
                    }
                    // the return resolves against the target's own
                    // binders as placeholders — `Self` binds the target
                    // type, `?Self` its nullable (the try-construction)
                    let target_ty = d.ty;
                    let ret_ok = md
                        .ret
                        .map(|r| {
                            let t = self.resolve_sig_ty(r, param_env, Some(target_ty));
                            t == target_ty || t == self.mk_opt(target_ty)
                        })
                        .unwrap_or(false);
                    if !ret_ok {
                        self.err(
                            mnode.span(self.ast),
                            "a `[constructor]` member returns `Self` (or `?Self` — the try-construction: `Type(..)` then yields `?Type`)",
                        );
                    }
                    // (the call sites lower the member like any class
                    // method — `Type(..)` IS `Type.<member>(..)`; the
                    // designation registry rides validate_data_members
                    // above, no eager queue, no engine row)
                }
                _ => {}
            }
        }
    }
}
