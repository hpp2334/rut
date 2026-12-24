//! The widening law: `widens` and `widens_val` — the boundary coercion verdicts — the boxed pass, tuple shape equality, and origin counting.

use super::*;

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
    /// Does `t` mention a `#<param>` placeholder row — the generic-body
    /// check's unknown concrete type? A verdict that compares such a
    /// type with another defers to the instantiating compile, where the
    /// substitution is concrete.
    pub(crate) fn placeholder_mentions(&self, t: TypeId) -> bool {
        self.types.mentions_placeholder(t)
    }

    /// Is `t` ITSELF a `#<param>` placeholder row — its concrete kind
    /// unknown until an instantiating compile? A verdict that inspects
    /// the type's kind defers there.
    pub(crate) fn placeholder_head(&self, t: TypeId) -> bool {
        self.types.is_placeholder(t)
    }

    /// The quiet-audit + placeholder deferral of a type-agreement
    /// verdict: a poison side (`<err>`, already diagnosed) or a
    /// placeholder-mentioning side (the instantiating compile settles
    /// it) skips the diagnostic.
    pub(crate) fn verdict_deferred(&self, a: TypeId, b: TypeId) -> bool {
        self.types.is_err(a)
            || self.types.is_err(b)
            || self.placeholder_mentions(a)
            || self.placeholder_mentions(b)
    }

    /// A deferred check value of type `t` — a fresh register holding a
    /// placeholder constant; the check's scratch code never ships.
    pub(crate) fn defer_value(&mut self, t: TypeId, sp: ModuleFileSpan) -> TypeId {
        let dst = self.new_reg(t);
        self.emit(Op::ConstRaw { dst, bits: 0 }, sp);
        t
    }

    /// Implicit widening — exact > interface-typed when the concrete
    /// type's DECLARATION names the interface (the head clause). The
    /// boundary reads the declaration, never re-searches the member set;
    /// the admitted pair records the itable fill demand. Same-type
    /// always widens.
    pub(crate) fn widens(&mut self, from: TypeId, to: TypeId) -> bool {
        if from == to {
            return true;
        }
        // the poison law: a failing resolution answers `TY_ERR` (the
        // row minted beside its diagnostic), and its cause is already
        // on the diag list — the poison widens from and to anything,
        // so the failure diagnoses once instead of cascading a false
        // mismatch at every boundary it touches
        if matches!(self.types.table().kind(from), TyKind::Err)
            || matches!(self.types.table().kind(to), TyKind::Err)
        {
            return true;
        }
        // the generic-body check compiles a body ONCE against its
        // `#<param>` placeholder rows: a compatibility verdict about a
        // placeholder-mentioning type defers to the instantiating
        // compile (every concrete instantiation compiles the body with
        // the concrete substitution)
        if self.placeholder_mentions(from) || self.placeholder_mentions(to) {
            return true;
        }
        if let TyKind::IfaceObj { iface_id, .. } = self.types.table().kind(to).clone() {
            // a BOUND parameter implements its bound — the declaration's
            // own `requires` is the proof (the generic-body check
            // compiles the body against the `#<param>` rows, and the
            // concrete call sites re-prove the bound at their
            // admission)
            if let TyKind::Param { name } = self.types.table().kind(from) {
                if self
                    .env
                    .ifaces_of(name.id)
                    .is_some_and(|b| b.contains(&iface_id))
                {
                    return true;
                }
            }
            if self.types.declares_impl(
                self.build,
                self.pkg_scope,
                self.names,
                self.emit,
                from,
                iface_id,
            ) {
                return true;
            }
            let msg = self.types.impl_refusal(self.pkg_scope, from, iface_id);
            self.build.err(
                self.flow
                    .span()
                    .range(self.flow.span().value.lo, self.flow.span().value.lo),
                msg,
            );
            return false;
        }
        false
    }

    /// The value-position widening: [`Self::widens`] plus the
    /// BOXED-TO-BOXED pass. A trait-typed VALUE (`width: Readable<f64>`,
    /// already boxed at its binding) flowing into a DIFFERENT trait's
    /// slot (`set<T>(s: Writable<T>, ..)`) finds no inherent members on
    /// the box — the plain check refuses — but the value is not
    /// anonymous: origin counting pinned its concrete origin at the
    /// boxing site. The pass re-binds through that origin: conformance
    /// re-checks there (the write-side law answers with a span — an
    /// origin whose declaration does not name the target refuses), and
    /// the itable fill demands at the ORIGIN's row — the row the
    /// payload cell carries at runtime, exactly what the callee's
    /// dynamic dispatch reads. This is the fill/dispatch identity law:
    /// a fill recorded against one row (the box) while the dispatch
    /// reads another (the payload) is the trap shape — the demand must
    /// land on the dispatch's row. A value with no tracked origin (a
    /// merge of boxes, an untracked arrival) proves nothing: the honest
    /// structural refusal. `node` names the value expression; the bare
    /// path carries its binding's origins — a LOCAL of the walk in
    /// progress (read through the walk's own tree at the mint).
    pub(crate) fn widens_val(&mut self, node: ExprRef, from: TypeId, to: TypeId) -> bool {
        let origins = self.origins_of_expr(node);
        self.widens_val_origins(from, to, origins)
    }

    /// [`Self::widens_val`]'s read half with the value's origin set
    /// PRE-READ: the caller computes them in the ARGUMENT's own file's
    /// scope (a call's unify window runs under the callee's, so the
    /// caller-node read must not ride the walk's tree there — law 5).
    pub(crate) fn widens_val_origins(
        &mut self,
        from: TypeId,
        to: TypeId,
        origins: Vec<TypeId>,
    ) -> bool {
        if from == to {
            return true;
        }
        // the poison law (see `widens`): one honest failure, never a
        // cascade — checked before the boxed pass so a poison side
        // never runs a satisfaction check of its own
        if matches!(self.types.table().kind(from), TyKind::Err)
            || matches!(self.types.table().kind(to), TyKind::Err)
        {
            return true;
        }
        // the check's placeholder world: a compatibility verdict about a
        // placeholder-mentioning type defers to the instantiating
        // compile
        if self.placeholder_mentions(from) || self.placeholder_mentions(to) {
            return true;
        }
        if matches!(self.types.table().kind(from), TyKind::IfaceObj { .. }) {
            if matches!(self.types.table().kind(to), TyKind::IfaceObj { .. }) {
                if let TyKind::IfaceObj {
                    iface_id: from_if, ..
                } = self.types.table().kind(from).clone()
                {
                    if let TyKind::IfaceObj {
                        iface_id: to_if, ..
                    } = self.types.table().kind(to).clone()
                    {
                        if from_if != to_if {
                            return self.widen_boxed(from, to_if, origins);
                        }
                        // same base, different rows: the member sets are
                        // spelled per instantiation — the plain check's
                        // structural answer
                    }
                }
            } else {
                // the origin-directed unbox: the value's tracked origin
                // names the concrete target exactly — the slot already
                // carries that row's cell (a box is representational),
                // so the static bind through the origin answers. A
                // merged origin set pins no single row: refuse.
                if origins.len() == 1 && origins[0] == to {
                    return true;
                }
            }
        }
        self.widens(from, to)
    }

    /// The boxed pass behind [`Self::widens_val`]: the value's origin
    /// set, pre-read in its own file's scope.
    fn widen_boxed(&mut self, from: TypeId, to_if: u32, origins: Vec<TypeId>) -> bool {
        let sp = self
            .flow
            .span()
            .range(self.flow.span().value.lo, self.flow.span().value.lo);
        if origins.is_empty() {
            self.build.err(sp, format!(
                "`{}` does not implement `{}` — the value's concrete origin is untracked (the origin law)",
                self.types.name(from),
                self.types.iface_display(self.pkg_scope, to_if),
            ));
            return false;
        }
        let mut first_err: Option<String> = None;
        for &origin in &origins {
            if !self.types.declares_impl(
                self.build,
                self.pkg_scope,
                self.names,
                self.emit,
                origin,
                to_if,
            ) && first_err.is_none()
            {
                first_err = Some(self.types.impl_refusal(self.pkg_scope, origin, to_if));
            }
        }
        if let Some(msg) = first_err {
            self.build.err(sp, msg);
            return false;
        }
        // no fill demand here — the declared-fill table is complete at
        // the declarations and instantiations, and `declares_impl`'s
        // read above kept the proven origin's pair recorded
        true
    }

    /// The origin set of a VALUE EXPRESSION (origin counting): a bare
    /// path carries its binding's origins; anything else is untracked.
    pub(super) fn origins_of_expr(&self, node: ExprRef) -> Vec<TypeId> {
        match node {
            ExprRef::Path(ph) if ph.get(self.ast()).segs.len() == 1 => self
                .fn_scope
                .origins_of(ph.get(self.ast()).segs[0].name.ident),
            _ => Vec::new(),
        }
    }
}
