//! The type environment: ONE frame per body — the return type, the
//! `Self` type, the substitution in scope, the owner struct and the
//! two bound tables the decl's bounds arm. The frame is swapped whole
//! through doors (`see_as`/`unsee`, `splice_frame`/`restore`); a site
//! that only resolves a type node under another env hands that env to
//! the resolver door and swaps nothing.

use super::*;

/// A lambda's resolved signature: `(generic params, ret, named params)`.
pub(crate) type LambdaSig = (Vec<TypeId>, TypeId, Vec<(rut_ir::Name, TypeId)>);

/// An `async { }` block's plan: the answer type `T` (the future's
/// `Future<T>`) and the infer-pass flag (pass 1 records the returns'
/// found types; pass 2 checks against the unified answer).
#[derive(Clone, Copy, Debug)]
pub(crate) struct AsyncBlockSig {
    pub(crate) ret: TypeId,
    pub(crate) infer: bool,
}

/// The env a site swapped with [`TyEnv::see_as`], handed back to
/// [`TyEnv::unsee`]: the substitution and the `Self` type it replaced.
pub(crate) type Saved = (Vec<(rut_ir::Name, TypeId)>, Option<TypeId>);

/// The constructor's input: the decl whose body this is. Open record.
/// `is_async` is the parked-stack law's legality key (`await` is legal
/// only inside an async fn/method body and an `async { }` block's
/// body); `block_infer` marks the async block's FIRST pass — the
/// returns' found types are recorded, never checked (the call site
/// unifies them and re-compiles).
pub(crate) struct TyEnvIn {
    pub(crate) subst: Vec<(rut_ir::Name, TypeId)>,
    pub(crate) self_ty: Option<TypeId>,
    pub(crate) current_struct: Option<IdentId>,
    pub(crate) bounds: Vec<(rut_ir::Name, InFile<TyRef>)>,
    pub(crate) is_async: bool,
    pub(crate) block_infer: bool,
}

pub(crate) struct TyEnv {
    ret_ty: TypeId,
    self_ty: Option<TypeId>,
    subst: Vec<(rut_ir::Name, TypeId)>,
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
}

impl TyEnv {
    /// The constructor: the frame of the body about to compile. ONE
    /// walk of the decl's bounds arms BOTH tables (BC7) — per bound,
    /// the same two calls the entry's two walks made, in the same
    /// order (the decl's own bounds, then — for a method — the
    /// struct's `requires`).
    pub(crate) fn new(
        scope: &PkgScope,
        names: &mut Interner,
        emit: &mut Emitter<'_>,
        types: &mut Types,
        build: &mut Build,
        frame: TyEnvIn,
    ) -> TyEnv {
        let mut env = TyEnv {
            ret_ty: TY_NIL,
            self_ty: frame.self_ty,
            subst: frame.subst,
            current_struct: frame.current_struct,
            is_async: frame.is_async,
            block_infer: frame.block_infer,
            block_founds: Vec::new(),
            union_bounds: HashMap::new(),
            iface_bounds: HashMap::new(),
            union_syms: HashMap::new(),
        };
        for (g, b) in &frame.bounds {
            // union-SPELLED bounds register: a trait bound stays
            // admission-only, and its method calls keep resolving per
            // instantiation (the single-trait `K requires Trait` law)
            if types.bound_is_union(scope, b.file, b.value) {
                env.union_bounds.insert(g.id, *b);
            }
            // a NON-union bound naming an interface arms param ident →
            // interface id, so a member call on a carried instantiation
            // binds through the bound's descriptor
            let members = types.resolve_bound_members(scope, build, names, emit, *b, &[]);
            for m in &members {
                if let crate::pkg::resolve::BoundMember::Trait(tid) = m {
                    env.iface_bounds.entry(g.id).or_default().push(*tid);
                }
            }
        }
        env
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

    pub(crate) fn subst(&self) -> &[(rut_ir::Name, TypeId)] {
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

    /// Register the union-spelled bounds of a decl being spliced inline
    /// (its own bounds plus its struct's `requires`). The standalone
    /// instantiation compiles the same body, so the capability gate
    /// applies inside inlines too — a small body is not exempt from the
    /// union law.
    pub(crate) fn arm_union_bounds(
        &mut self,
        scope: &PkgScope,
        types: &Types,
        bounds: &[(rut_ir::Name, InFile<TyRef>)],
        struct_name: Option<IdentId>,
    ) {
        for (g, b) in bounds {
            if types.bound_is_union(scope, b.file, b.value) {
                self.union_bounds.insert(g.id, *b);
            }
        }
        if let Some(cn) = struct_name {
            if let Some(d) = scope.find_data(cn) {
                let rs = d.requires.clone();
                for (g, b) in rs {
                    if types.bound_is_union(scope, b.file, b.value) {
                        self.union_bounds.insert(g.id, b);
                    }
                }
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

    pub(crate) fn set_subst(&mut self, subst: Vec<(rut_ir::Name, TypeId)>) {
        self.subst = subst;
    }

    /// Borrow another decl's eyes while compiling expressions: the
    /// substitution and `Self` type swap in whole; [`TyEnv::unsee`]
    /// puts the caller's pair back.
    pub(crate) fn see_as(
        &mut self,
        subst: Vec<(rut_ir::Name, TypeId)>,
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

    /// Hand the frame to a spliced callee body: the caller's frame
    /// comes back as the [`TyEnv`] [`TyEnv::restore`] puts back, the
    /// callee's substitution, return type, no `Self`, no owner struct
    /// and its own union-spelled bounds arm in. Today's splice saves
    /// six of the seven pieces and leaves the interface table armed —
    /// preserved byte for byte (the armed interface table is today's law).
    pub(crate) fn splice_frame(
        &mut self,
        scope: &PkgScope,
        types: &mut Types,
        subst: Vec<(rut_ir::Name, TypeId)>,
        ret_ty: TypeId,
        bounds: &[(rut_ir::Name, InFile<TyRef>)],
    ) -> TyEnv {
        let caller = TyEnv {
            ret_ty: self.ret_ty,
            self_ty: self.self_ty,
            subst: std::mem::replace(&mut self.subst, subst),
            current_struct: self.current_struct,
            is_async: self.is_async,
            block_infer: self.block_infer,
            block_founds: std::mem::take(&mut self.block_founds),
            union_bounds: std::mem::take(&mut self.union_bounds),
            iface_bounds: self.iface_bounds.clone(),
            union_syms: std::mem::take(&mut self.union_syms),
        };
        self.self_ty = None;
        self.current_struct = None;
        self.ret_ty = ret_ty;
        self.arm_union_bounds(scope, types, bounds, None);
        caller
    }

    pub(crate) fn restore(&mut self, caller: TyEnv) {
        *self = caller;
    }
}

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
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
        if let TyKind::Opt { .. } = self.types.table().kind(ty) {
            self.build.err(
                sp,
                format!(
                    "`{}` derefs only through `!` — spell the assert (`v!`)",
                    self.types.name(ty)
                ),
            );
            return Err(());
        }
        Ok(())
    }

    /// The assert's ONE-layer peel — the explicit-deref law's `e!`:
    /// operand `?T` answers `T` (ONE `?` layer per `!`; `??T` answers
    /// `?T`), the payload read at its own repr via field 0 — the same
    /// op the engine already traps `NilDeref` on, so a nil operand
    /// traps at the `!`'s own site. A non-Opt operand diagnoses (the
    /// type has no `?` to peel) and the poison row stays silent (the
    /// quiet-audit law). This is the assert's OWN emission site — the
    /// ONE `?T → T` lowering in the compiler (the law: every implicit
    /// peel beside it died; `demand_assert` is their demand door).
    pub(crate) fn deref_one(
        &mut self,
        ty: TypeId,
        reg: u16,
        sp: ModuleFileSpan,
    ) -> TcResult<(TypeId, u16)> {
        match self.types.table().kind(ty).clone() {
            TyKind::Opt { elem } => {
                let d = self.new_reg(elem);
                let repr = self.types.table().repr_of(elem);
                self.emit(
                    Op::GetF {
                        dst: d,
                        obj: reg,
                        field: 0,
                        repr,
                    },
                    sp,
                );
                Ok((elem, d))
            }
            _ => {
                // the check's placeholder world: peeling a `#<param>`
                // value defers to the instantiating compile
                if self.placeholder_head(ty) {
                    let d = self.new_reg(ty);
                    self.emit(Op::ConstRaw { dst: d, bits: 0 }, sp);
                    return Ok((ty, d));
                }
                if !self.types.is_err(ty) {
                    self.build.err(
                        sp,
                        format!(
                            "`!` asserts non-nil — `{}` has no `?` to peel",
                            self.types.name(ty)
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
        self.types.resolve(
            self.build,
            self.pkg_scope,
            self.names,
            self.emit,
            module,
            node,
            &subst,
            self_ty,
        )
    }
}
