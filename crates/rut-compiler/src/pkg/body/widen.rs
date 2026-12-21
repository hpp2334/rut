//! The widening law: `widens` and `widens_val` — the boundary coercion verdicts — the boxed pass, tuple shape equality, and origin counting.

use super::*;

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// Implicit widening — exact > interface-typed when the concrete
    /// type's DECLARATION names the interface (the head clause). The
    /// boundary reads the declaration, never re-searches the member set;
    /// the admitted pair records the itable fill demand. Same-type
    /// always widens.
    /// Are `a` and `b` both `#<param>` placeholder rows of the same
    /// parameter? (The template law's identity — see `widens`.)
    pub(crate) fn same_template_row(&self, a: TypeId, b: TypeId) -> bool {
        a != b
            && matches!(
                (self.ctx.types.kind(a), self.ctx.types.kind(b)),
                (TyKind::Param { name: na }, TyKind::Param { name: nb }) if na.id == nb.id
            )
    }

    pub(crate) fn widens(&mut self, from: TypeId, to: TypeId) -> bool {
        if from == to {
            return true;
        }
        // the poison law: a failing resolution answers `TY_ERR` (the
        // row minted beside its diagnostic), and its cause is already
        // on the diag list — the poison widens from and to anything,
        // so the failure diagnoses once instead of cascading a false
        // mismatch at every boundary it touches
        if matches!(self.ctx.types.kind(from), TyKind::Err)
            || matches!(self.ctx.types.kind(to), TyKind::Err)
        {
            return true;
        }
        // the template law (v22): two `#<param>` placeholder rows of the
        // same spelling are ONE parameter — the template window's compile
        // resolves the same generic through several envs, and equal
        // spellings dedup to one row unless an env minted its own; the
        // placeholder's identity IS its name
        if self.same_template_row(from, to) {
            return true;
        }
        // mirrors of one owner-anchored instantiation unify at link —
        // the checker treats the keys as the identity they compile to
        if self.ctx.same_instantiation(from, to) || self.ctx.spells_same(from, to) {
            return true;
        }
        // equal TUPLE shapes are one shape: a dep export row and
        // the consumer's own annotation may be minted in different scope
        // blocks (and a carried export row may be NAME-ONLY — its field
        // list did not cross). The tuple's spelling — its element types
        // in order — is the identity, exactly as the link's layout law
        // speaks it.
        if self.ctx.is_tuple_ty(from) && self.tuple_widenable(from, to) {
            return true;
        }
        if let TyKind::IfaceObj { iface_id, .. } = self.ctx.types.kind(to).clone() {
            if self.ctx.declares_impl(from, iface_id) {
                return true;
            }
            let msg = self.ctx.impl_refusal(from, iface_id);
            self.ctx.err(
                self.flow
                    .span()
                    .range(self.flow.span().value.lo, self.flow.span().value.lo),
                msg,
            );
            return false;
        }
        false
    }

    /// A tuple (or an optional-wrapped tuple) widens when each field has
    /// the SAME spelling: equality by structure (a carried row may be
    /// NAME-ONLY) and nested / `?`-wrapped tuples recurse. There is NO
    /// implicit `T -> ?T` step INSIDE a tuple's fields — tuple fields are
    /// stored raw, and the slot-coercion lane emits no element-wise
    /// `MakeOpt`; `?T -> T` is the explicit-assert law's (`!`) in any
    /// case. The `Opt`-to-`Opt` arm recurses only because both sides
    /// already carry the optionality.
    fn tuple_widenable(&self, from: TypeId, to: TypeId) -> bool {
        if from == to || self.ctx.spells_same(from, to) {
            return true;
        }
        if self.ctx.name_only_same(from, to) {
            return true;
        }
        match (
            self.ctx.types.kind(from).clone(),
            self.ctx.types.kind(to).clone(),
        ) {
            (TyKind::Opt { elem: a }, TyKind::Opt { elem: b }) => self.tuple_widenable(a, b),
            // NO per-element (or outer) implicit `T -> ?T` step for
            // tuples: the slot-coercion lane has no element-wise
            // `MakeOpt` codegen, so accepting it would hand the VM a
            // plain cell where an optional box is expected. The tuple
            // widens only with identical element spellings (equal-shape
            // unification and the name-only carry still apply).
            (TyKind::Struct { fields: a }, TyKind::Struct { fields: b })
                if self.ctx.is_tuple_ty(from) && self.ctx.is_tuple_ty(to) && a.len() == b.len() =>
            {
                a.iter()
                    .zip(b.iter())
                    .all(|(x, y)| self.tuple_widenable(x.ty, y.ty))
            }
            _ => false,
        }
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
        if matches!(self.ctx.types.kind(from), TyKind::Err)
            || matches!(self.ctx.types.kind(to), TyKind::Err)
        {
            return true;
        }
        if self.same_template_row(from, to) {
            return true;
        }
        if self.ctx.same_instantiation(from, to) || self.ctx.spells_same(from, to) {
            return true;
        }
        if matches!(self.ctx.types.kind(from), TyKind::IfaceObj { .. }) {
            if matches!(self.ctx.types.kind(to), TyKind::IfaceObj { .. }) {
                if let TyKind::IfaceObj {
                    iface_id: from_if, ..
                } = self.ctx.types.kind(from).clone()
                {
                    if let TyKind::IfaceObj {
                        iface_id: to_if, ..
                    } = self.ctx.types.kind(to).clone()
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
            self.ctx.err(sp, format!(
                "`{}` does not implement `{}` — the value's concrete origin is untracked (the origin law)",
                self.ctx.type_name(from),
                self.ctx.iface_display(to_if),
            ));
            return false;
        }
        let mut first_err: Option<String> = None;
        for &origin in &origins {
            if !self.ctx.declares_impl(origin, to_if) && first_err.is_none() {
                first_err = Some(self.ctx.impl_refusal(origin, to_if));
            }
        }
        if let Some(msg) = first_err {
            self.ctx.err(sp, msg);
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
            ExprRef::Path(ph) if ph.get(self.ctx.ast()).segs.len() == 1 => self
                .scope
                .origins_of(ph.get(self.ctx.ast()).segs[0].name.ident),
            _ => Vec::new(),
        }
    }

    /// Identity-sensitive type equality for the assignment checks: the
    /// ordinary id compare, plus the owner-anchored mirrors (distinct
    /// ids pre-link, one row at link).
    pub(crate) fn same_ty(&self, a: TypeId, b: TypeId) -> bool {
        self.ctx.same_instantiation(a, b)
    }
}
