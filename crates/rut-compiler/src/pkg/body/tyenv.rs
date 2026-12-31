//! The type environment: ONE frame per body — the return type, the
//! `Self` type, the substitution in scope, the owner struct and the
//! two bound tables the decl's bounds arm. The frame is swapped whole
//! through doors (`see_as`/`unsee`); a site
//! that only resolves a type node under another env hands that env to
//! the resolver door and swaps nothing.

use super::*;

/// The env a site swapped with [`TyEnv::see_as`], handed back to
/// [`TyEnv::unsee`]: the substitution and the `Self` type it replaced.
pub(crate) type Saved = (Vec<(crate::vocab::Name, TypeId)>, Option<TypeId>);

/// The constructor's input: the decl whose body this is. Open record.
/// The root body is a plain sync frame; a nested body derives its frame
/// through [`TyEnv::child`].
pub(crate) struct TyEnvIn {
    pub(crate) subst: Vec<(crate::vocab::Name, TypeId)>,
    pub(crate) self_ty: Option<TypeId>,
    pub(crate) current_struct: Option<IdentId>,
    pub(crate) bounds: Vec<(crate::vocab::Name, InFile<TyRef>)>,
}

pub(crate) struct TyEnv {
    ret_ty: TypeId,
    self_ty: Option<TypeId>,
    subst: Vec<(crate::vocab::Name, TypeId)>,
    current_struct: Option<IdentId>,
    /// the body is an async fn/method's or an async block's — `await`
    /// is legal inside it
    is_async: bool,
    /// the async block's first (infer) pass: `return`s record their
    /// found types, the tail records its own — the call site unifies
    /// and re-compiles
    block_infer: bool,
    /// the infer pass's harvest: each `return`'s found type (and the
    /// tail's), in order. Drained once, at the body's end, onto the
    /// build's block tables.
    block_founds: Vec<TypeId>,
    /// Type-union bounds in scope for THIS instantiation (native-fastpath
    /// phase 1): fn/method bounds plus — for methods of a
    /// generic struct — the struct's own `requires`, filtered to
    /// union-SPELLED bounds (trait bounds stay admission-only). Read by
    /// the method-call capability gate.
    union_bounds: HashMap<IdentId, InFile<TyRef>>,
    /// interface bounds in scope: generic param ident → the interfaces
    /// the bound spells (a union admits either; the carried-member law
    /// picks the descriptor declaring the member)
    iface_bounds: HashMap<IdentId, Vec<u32>>,
    /// locals bound from a union-bounded generic (param/let/field-copy
    /// provenance): local name → the bounded generic
    union_syms: HashMap<IdentId, IdentId>,
    /// The expected type and root expression span of an equality operand
    /// being compiled: the comparison site classifies mixed `?T`/`T`
    /// explicitly, so the wrapper's peel diagnostic is suspended for
    /// that root expression only, never its nested operands.
    suspend_peel: Option<(TypeId, ModuleFileSpan)>,
}

impl TyEnv {
    /// The constructor: the frame of the body about to compile. ONE
    /// walk of the decl's bounds arms BOTH tables (BC7) — per bound,
    /// the same two calls the entry's two walks made, in the same
    /// order (the decl's own bounds, then — for a method — the
    /// struct's `requires`); bound members resolve under the frame's
    /// substitution (a bound may name another generic parameter).
    pub(crate) fn new(compile: &mut Compile<'_>, frame: TyEnvIn) -> TyEnv {
        let mut env = TyEnv {
            ret_ty: TY_NIL,
            self_ty: frame.self_ty,
            subst: frame.subst,
            current_struct: frame.current_struct,
            is_async: false,
            block_infer: false,
            block_founds: Vec::new(),
            union_bounds: HashMap::new(),
            iface_bounds: HashMap::new(),
            union_syms: HashMap::new(),
            suspend_peel: None,
        };
        let TyEnv {
            subst,
            union_bounds,
            iface_bounds,
            ..
        } = &mut env;
        for (g, b) in &frame.bounds {
            // union-SPELLED bounds register: a trait bound stays
            // admission-only, and its method calls keep resolving per
            // instantiation (the single-trait `K requires Trait` law)
            if compile.bound_is_union(b.file, b.value) {
                union_bounds.insert(g.id, *b);
            }
            // a NON-union bound naming an interface arms param ident →
            // interface id, so a member call on a carried instantiation
            // binds through the bound's descriptor
            let members = compile.resolve_bound_members(*b, subst.as_slice());
            for m in &members {
                if let crate::pkg::resolve::BoundMember::Trait(tid) = m {
                    iface_bounds.entry(g.id).or_default().push(*tid);
                }
            }
        }
        env
    }

    /// A nested body's frame: its parent's `Self` type, substitution,
    /// owner struct and bound tables; its own answer, block harvest and
    /// union provenance start fresh.
    pub(crate) fn child(&self, is_async: bool, block_infer: bool) -> TyEnv {
        TyEnv {
            ret_ty: TY_NIL,
            self_ty: self.self_ty,
            subst: self.subst.clone(),
            current_struct: self.current_struct,
            is_async,
            block_infer,
            block_founds: Vec::new(),
            union_bounds: self.union_bounds.clone(),
            iface_bounds: self.iface_bounds.clone(),
            union_syms: HashMap::new(),
            suspend_peel: None,
        }
    }

    pub(crate) fn ret_ty(&self) -> TypeId {
        self.ret_ty
    }

    /// Once per body, after the parameters (BC4 — the signature's
    /// resolution order, bounds → parameters → return, is diagnostic
    /// order, hence behavior).
    pub(crate) fn set_ret(&mut self, ty: TypeId) {
        self.ret_ty = ty;
    }

    pub(crate) fn self_ty(&self) -> Option<TypeId> {
        self.self_ty
    }

    pub(crate) fn subst(&self) -> &[(crate::vocab::Name, TypeId)] {
        &self.subst
    }

    /// Does this body's OWN substitution bind `t` as a value? The
    /// generic-body check's roots spell their `#<param>` placeholder
    /// rows here — the one gate a placeholder receiver must pass
    /// before a stub mints. A hint window's rows (`see_as`'s
    /// best-effort expected shapes) close before any codegen and are
    /// in no body's substitution, so they never pass.
    pub(crate) fn binds(&self, t: TypeId) -> bool {
        self.subst.iter().any(|(_, v)| *v == t)
    }

    pub(crate) fn current_struct(&self) -> Option<IdentId> {
        self.current_struct
    }

    /// Is this body an async one (`await` is legal inside it)?
    pub(crate) fn in_async_body(&self) -> bool {
        self.is_async
    }

    /// Is this body an async block's FIRST (infer) pass — its returns
    /// record their found types instead of checking?
    pub(crate) fn block_infer(&self) -> bool {
        self.block_infer
    }

    /// Record the infer pass's harvest: one `return`'s (or the tail's)
    /// found type, in order.
    pub(crate) fn note_block_founded(&mut self, t: TypeId) {
        self.block_founds.push(t);
    }

    /// Take the harvest — drained once, at the body's end.
    pub(crate) fn take_block_founds(&mut self) -> Vec<TypeId> {
        std::mem::take(&mut self.block_founds)
    }

    /// The union-spelled bound arming a generic param of this frame —
    /// `None` when the param names no union in scope.
    pub(crate) fn union_bound(&self, param: IdentId) -> Option<InFile<TyRef>> {
        self.union_bounds.get(&param).copied()
    }

    /// The interfaces a bound armed for a generic param — `None` when
    /// unarmed, as today's map miss.
    pub(crate) fn ifaces_of(&self, param: IdentId) -> Option<&[u32]> {
        self.iface_bounds.get(&param).map(|v| v.as_slice())
    }

    /// Record (or clear) the union provenance of a freshly bound local:
    /// the declared type NODE spells a union-bounded generic of this
    /// frame — otherwise the name binds without one. `m` is the file
    /// the binding's annotation was written in.
    pub(crate) fn note_union_binding(
        &mut self,
        scope: &PkgScope,
        m: ModuleId,
        local: IdentId,
        ty: Option<TyRef>,
    ) {
        match ty {
            Some(tn) => match tn {
                TyRef::Path(th)
                    if th.get(scope.ast(m)).segs.len() == 1
                        && th.get(scope.ast(m)).segs[0].generics.is_empty()
                        && self
                            .union_bounds
                            .contains_key(&th.get(scope.ast(m)).segs[0].name.ident) =>
                {
                    self.union_syms
                        .insert(local, th.get(scope.ast(m)).segs[0].name.ident);
                }
                _ => {
                    self.union_syms.remove(&local);
                }
            },
            None => {
                self.union_syms.remove(&local);
            }
        }
    }

    /// Bind (or clear) a local's union provenance: the bounded generic
    /// a copy took from its initializer (`Some`), or none (`None`).
    pub(crate) fn set_union_sym(&mut self, local: IdentId, param: Option<IdentId>) {
        match param {
            Some(g) => {
                self.union_syms.insert(local, g);
            }
            None => {
                self.union_syms.remove(&local);
            }
        }
    }

    /// The bounded generic a local's binding carries, if any.
    pub(crate) fn union_sym(&self, local: IdentId) -> Option<IdentId> {
        self.union_syms.get(&local).copied()
    }

    pub(crate) fn set_subst(&mut self, subst: Vec<(crate::vocab::Name, TypeId)>) {
        self.subst = subst;
    }

    /// Suspend the wrapper's explicit-deref diagnostic for one expected
    /// type at one root expression span while an equality operand
    /// compiles; returns the prior state for
    /// [`TyEnv::restore_suspend_peel`].
    pub(crate) fn suspend_peel(
        &mut self,
        want: TypeId,
        at: ModuleFileSpan,
    ) -> Option<(TypeId, ModuleFileSpan)> {
        self.suspend_peel.replace((want, at))
    }

    pub(crate) fn restore_suspend_peel(&mut self, saved: Option<(TypeId, ModuleFileSpan)>) {
        self.suspend_peel = saved;
    }

    /// Consume the suspended peel when the demand is the equality
    /// operand's own root peel (`at` and the peeled element match).
    pub(crate) fn take_suspended_peel(&mut self, elem: TypeId, at: ModuleFileSpan) -> bool {
        if self.suspend_peel == Some((elem, at)) {
            self.suspend_peel = None;
            return true;
        }
        false
    }

    /// Borrow another decl's eyes while compiling expressions: the
    /// substitution and `Self` type swap in whole; [`TyEnv::unsee`]
    /// puts the caller's pair back.
    pub(crate) fn see_as(
        &mut self,
        subst: Vec<(crate::vocab::Name, TypeId)>,
        self_ty: Option<TypeId>,
    ) -> Saved {
        let saved = (std::mem::replace(&mut self.subst, subst), self.self_ty);
        self.self_ty = self_ty;
        saved
    }

    pub(crate) fn unsee(&mut self, saved: Saved) {
        self.subst = saved.0;
        self.self_ty = saved.1;
    }
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// The explicit-deref law's ONE demand — every position that used
    /// to peel a nullable implicitly now diagnoses here (ONE message
    /// family, ONE home beside `deref_one`): `` `?Foo` derefs only
    /// through `!` — spell the assert (`v!`) ``, the operand's type
    /// spelled per site. A non-Opt operand passes (the site continues);
    /// the quiet-audit law: the poison row is never an `Opt`, so it
    /// passes too — the cause already diagnosed at its own failure.
    /// This is the only door a `?T → T` peel may demand through: the
    /// assert (`e!`) is the ONE spelling, `deref_one` its ONE emission.
    pub(crate) fn demand_assert(&mut self, ty: TypeId, sp: ModuleFileSpan) -> TcResult<()> {
        if let TyKind::Opt { elem } = self.compile.types.table().kind(ty).clone() {
            if self.env.take_suspended_peel(elem, sp) {
                return Ok(());
            }
            self.compile.build.err(
                sp,
                format!(
                    "`{}` derefs only through `!` — spell the assert (`v!`)",
                    self.ty_name(ty)
                ),
            );
            return Err(());
        }
        Ok(())
    }

    /// The assert's ONE-layer peel — the explicit-deref law's `e!`:
    /// operand `?T` answers `T` (ONE `?` layer per `!`; `??T` answers
    /// `?T`). A non-Opt operand diagnoses (the type has no `?` to peel)
    /// and the poison row stays silent (the quiet-audit law).
    pub(crate) fn deref_ty(&mut self, ty: TypeId, sp: ModuleFileSpan) -> TcResult<TypeId> {
        match self.compile.types.table().kind(ty).clone() {
            TyKind::Opt { elem } => Ok(elem),
            _ => {
                // the check's placeholder world: peeling a `#<param>`
                // value defers to the instantiating compile
                if self.placeholder_head(ty) {
                    return Ok(ty);
                }
                if !self.compile.types.is_err(ty) {
                    self.compile.build.err(
                        sp,
                        format!(
                            "`!` asserts non-nil — `{}` has no `?` to peel",
                            self.ty_name(ty)
                        ),
                    );
                }
                Err(())
            }
        }
    }

    pub(crate) fn resolve_type_now(&mut self, node: TyRef) -> TypeId {
        // `Self` (bare or under `?`, at any structural depth — the
        // rut-json batch phase 1) binds to the enclosing type inside
        // method bodies. The signature door remembers (the
        // one-resolution law) — a body reads what the box question or
        // a call site already resolved.
        let module = self.module();
        let subst = self.env.subst().to_vec();
        let self_ty = self.env.self_ty();
        self.compile.resolve_type(module, node, &subst, self_ty)
    }
}
