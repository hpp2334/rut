//! The binding table: the scope stack of locals a body binds — one
//! sealed file (BC2). `FnScope` — the body's OWN level (level 0 of the
//! scope chain; the package's outer levels live in `PkgScope`). Every direct binding enters through one of the
//! three bind doors (`bind`, `bind_cell`, `bind_on_frame`); a block's
//! scope is `mark`/`unwind`; the compiler's binding recipes
//! (`bind_local`, the capture law's read/write/mirror paths) live
//! beside their table.

use super::*;

#[derive(Clone)]
pub(crate) struct Local {
    name: rut_ir::Name,
    reg: u16,
    ty: TypeId,
    /// the shallow const law's opt-out: `true` only when the head
    /// spelled `const` — the binding itself may not be reassigned,
    /// writes through it stay legal
    is_const: bool,
    /// The capture law's shared-slot storage: `Some(cell record type)`
    /// for a PROMOTED binding (captured ∧ reassigned ∧ ref-headed).
    /// The register then holds the one-field cell's handle — reads go
    /// through `read_local` (`GetF`), writes through `write_local
    /// (`SetF`) — and closures capture the cell itself, so both frames
    /// stay linked for the binding's whole scope. `None`: the register
    /// IS the storage (today's law: copy semantics for primitives,
    /// handle copies for refs).
    cell: Option<TypeId>,
    /// origin counting: the concrete types a trait-typed
    /// binding is known to hold. Single origin ⇒ static dispatch;
    /// empty ⇒ unknown/multiple ⇒ vtable. Only direct constructions
    /// (a widening let, a copied binding, a specialized parameter)
    /// populate it — conservative by construction.
    origins: Vec<TypeId>,
    /// the async frame-cell field backing this binding —
    /// `NO_FIELD` outside an async body. The hidden frame edge stays
    /// `NO_FIELD` even inside one: the driving loop supplies the frame
    /// per drive, so the argv is always fresher than any mirror.
    field: u32,
}

impl Local {
    pub(crate) fn name(&self) -> &rut_ir::Name {
        &self.name
    }
    pub(crate) fn reg(&self) -> u16 {
        self.reg
    }
    pub(crate) fn ty(&self) -> TypeId {
        self.ty
    }
    pub(crate) fn is_const(&self) -> bool {
        self.is_const
    }
    pub(crate) fn cell(&self) -> Option<TypeId> {
        self.cell
    }
    pub(crate) fn origins(&self) -> &[TypeId] {
        &self.origins
    }
    pub(crate) fn field(&self) -> u32 {
        self.field
    }
}

/// `Local.field` outside an async body.
const NO_FIELD: u32 = u32::MAX;

/// The binding table: the scope stack of locals. `locals` is this
/// file's (BC2); questions and writes go through the doors. The
/// poisoned names ride beside them: a binding whose `let` FAILED
/// (sibling recovery) poisons its name — a later statement's use of
/// one fails SILENTLY, the real cause already on the diag list, a
/// second diagnostic ("unknown name") reading as a false error for a
/// name the programmer plainly declared. Block-scoped: the block loops
/// poison on a failed `let` and unpoison at exit, so shadowing and
/// lifetimes stay exact.
pub(crate) struct FnScope {
    locals: Vec<Local>,
    poisoned: std::collections::HashSet<rut_ir::IdentId>,
}

impl FnScope {
    pub(crate) fn new() -> FnScope {
        FnScope {
            locals: Vec::new(),
            poisoned: std::collections::HashSet::new(),
        }
    }

    /// Poison a name — a binding whose `let` statement failed. `true`
    /// when the name was not poisoned already (the caller records it
    /// for the block's exit).
    pub(crate) fn poison(&mut self, name: rut_ir::IdentId) -> bool {
        self.poisoned.insert(name)
    }

    /// Drop one poison addition (a block scope exits).
    pub(crate) fn unpoison(&mut self, name: rut_ir::IdentId) {
        self.poisoned.remove(&name);
    }

    /// The poisoned-binding check: `true` when `name` names a binding
    /// whose `let` statement failed.
    pub(crate) fn is_poisoned(&self, name: rut_ir::IdentId) -> bool {
        self.poisoned.contains(&name)
    }

    /// A block's lower mark: the table's length now — `unwind` rolls
    /// back to it (BC7: a block's scope is `mark`/`unwind`).
    pub(crate) fn mark(&self) -> usize {
        self.locals.len()
    }

    /// Roll the table back to a `mark` (a block's scope pop, a failed
    /// statement's partial-scope rollback).
    pub(crate) fn unwind(&mut self, mark: usize) {
        self.locals.truncate(mark);
    }

    /// Pop exactly `n` bindings, in reverse bind order (the for..of
    /// loop's exit: the loop bound exactly what it pops).
    pub(crate) fn unbind(&mut self, n: usize) {
        for _ in 0..n {
            self.locals.pop();
        }
    }

    /// The binding a name resolves to — last-bound first.
    pub(crate) fn lookup(&self, name: IdentId) -> Option<&Local> {
        self.locals.iter().rev().find(|l| l.name.id == name)
    }

    /// The origin set of a binding (origin counting): the
    /// concrete types a trait-typed local is known to hold. Empty =
    /// unknown/multiple.
    pub(crate) fn origins_of(&self, name: IdentId) -> Vec<TypeId> {
        self.locals
            .iter()
            .rev()
            .find(|l| l.name.id == name)
            .map(|l| l.origins.clone())
            .unwrap_or_default()
    }

    /// Record a binding's origins after a write: a concrete value pins
    /// the origin; a trait-typed value from an untracked source erases
    /// it (branch merges, cross-function values — conservative).
    pub(crate) fn set_origins(&mut self, name: IdentId, origins: Vec<TypeId>) {
        if let Some(l) = self.locals.iter_mut().rev().find(|l| l.name.id == name) {
            l.origins = origins;
        }
    }

    /// Bind: the register IS the storage (no cell, no frame field).
    pub(crate) fn bind(
        &mut self,
        name: rut_ir::Name,
        reg: u16,
        ty: TypeId,
        is_const: bool,
        origins: Vec<TypeId>,
    ) {
        self.locals.push(Local {
            name,
            reg,
            ty,
            is_const,
            origins,
            field: NO_FIELD,
            cell: None,
        });
    }

    /// Bind cell-backed (the capture law's promoted binding): the
    /// register holds the shared one-field cell's handle.
    pub(crate) fn bind_cell(
        &mut self,
        name: rut_ir::Name,
        reg: u16,
        ty: TypeId,
        is_const: bool,
        origins: Vec<TypeId>,
        cell: TypeId,
    ) {
        self.locals.push(Local {
            name,
            reg,
            ty,
            is_const,
            origins,
            field: NO_FIELD,
            cell: Some(cell),
        });
    }

    /// Bind with the async frame field that backs this binding (the
    /// weave's producer params).
    pub(crate) fn bind_on_frame(
        &mut self,
        name: rut_ir::Name,
        reg: u16,
        ty: TypeId,
        is_const: bool,
        origins: Vec<TypeId>,
        field: u32,
    ) {
        self.locals.push(Local {
            name,
            reg,
            ty,
            is_const,
            origins,
            field,
            cell: None,
        });
    }

    /// The frame-backed bindings, in binding order: `(reg, field, ty)`.
    pub(crate) fn frame_backed(&self) -> impl Iterator<Item = (u16, u32, TypeId)> + '_ {
        self.locals
            .iter()
            .filter(|l| l.field() != NO_FIELD)
            .map(|l| (l.reg(), l.field(), l.ty()))
    }

    /// The frame-backed bindings' `(field, ty)` pairs, in binding order.
    pub(crate) fn frame_fields(&self) -> impl Iterator<Item = (u32, TypeId)> + '_ {
        self.locals
            .iter()
            .filter(|l| l.field() != NO_FIELD)
            .map(|l| (l.field(), l.ty()))
    }
}

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
    /// Bind a local, mirroring it into the async frame cell when the
    /// async weave is active: the binding takes the next
    /// frame field and a `SetF` lands the value. Every body binding
    /// goes through here — cell-backed uniformly, no liveness analysis
    /// decides which locals survive a park.
    ///
    /// The capture law's promotion runs here too: a binding that is
    /// (a) referenced inside a nested closure site and (b) reassigned
    /// anywhere in the fn and (c) ref-headed, is promoted to
    /// shared-slot storage — the register re-binds to a hidden
    /// one-field cell holding the handle (`MakeRecord` with the init),
    /// and every later read/write routes through `read_local`/`write_local`.
    /// Primitives, `nil`, and `function` values never promote: their capture
    /// is an immediate-slot copy, now as policy.
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    pub(crate) fn bind_local(
        &mut self,
        name: rut_ir::Name,
        reg: u16,
        ty: TypeId,
        is_const: bool,
        origins: Vec<TypeId>,
        sp_lo: ModuleFileSpan,
    ) {
        // capture-law promotion: `self` never promotes (the Slice
        // accessor inlining reads the receiver register raw, and a
        // reassigned `self` has no cross-frame observer worth the risk)
        let promote = self.captures.promotes(self.types, name.id, ty);
        let mut cell = None;
        if promote {
            let cty = self.captures.mint_cell(self.types, name.clone(), ty);
            let crec = self.new_reg(cty);
            {
                let (argv_off, argc) = self.pool_args(&[reg]);
                self.emit(
                    Op::MakeRecord {
                        dst: crec,
                        ty: cty,
                        argv_off,
                        argc,
                    },
                    sp_lo,
                );
            }
            cell = Some(cty);
            let crec2 = crec;
            let mut field = NO_FIELD;
            if self.weave.is_woven() {
                let frame_reg = self.weave.frame_reg();
                field = self.weave.alloc_field(self.types, name.clone(), cty);
                let repr = self.types.table().repr_of(cty);
                self.emit(
                    Op::SetF {
                        obj: frame_reg,
                        field,
                        val: crec2,
                        repr,
                    },
                    sp_lo,
                );
            }
            self.fn_scope.locals.push(Local {
                name,
                reg: crec2,
                ty,
                is_const,
                origins,
                field,
                cell,
            });
            return;
        }
        let mut field = NO_FIELD;
        if self.weave.is_woven() {
            let frame_reg = self.weave.frame_reg();
            field = self.weave.alloc_field(self.types, name.clone(), ty);
            let repr = self.types.table().repr_of(ty);
            self.emit(
                Op::SetF {
                    obj: frame_reg,
                    field,
                    val: reg,
                    repr,
                },
                sp_lo,
            );
        }
        self.fn_scope.locals.push(Local {
            name,
            reg,
            ty,
            is_const,
            origins,
            field,
            cell,
        });
    }

    /// The capture law's promotion for a param local already bound
    /// directly (params bypass `bind_local`'s uniform path): when the
    /// pre-pass demands it, mint the hidden one-field cell, move the
    /// incoming value in, and re-bind the register to the cell. Async
    /// fn params keep the frame-field law (their frame IS the storage;
    /// a reassigned-and-captured async param is not promoted in v1).
    pub(crate) fn promote_param(&mut self, idx: usize, sp_lo: ModuleFileSpan) {
        let (name, ty) = {
            let l = &self.fn_scope.locals[idx];
            (l.name.clone(), l.ty)
        };
        if !self.captures.promotes(self.types, name.id, ty) {
            return;
        }
        let cty = self.captures.mint_cell(self.types, name.clone(), ty);
        let old = self.fn_scope.locals[idx].reg;
        let crec = self.new_reg(cty);
        {
            let (argv_off, argc) = self.pool_args(&[old]);
            self.emit(
                Op::MakeRecord {
                    dst: crec,
                    ty: cty,
                    argv_off,
                    argc,
                },
                sp_lo,
            );
        }
        self.fn_scope.locals[idx].reg = crec;
        self.fn_scope.locals[idx].cell = Some(cty);
    }

    /// The capture law's read accessor — EVERY read of a local's value
    /// funnels through here. A promoted binding reads its one-field
    /// cell (`GetF` into a fresh register; no register-mastered mirror:
    /// a stashed closure can run between any two accesses, so the cell
    /// is the only truth). An ordinary binding copies its register
    /// (ref handle share / primitive slot copy — the old law, unchanged).
    pub(crate) fn read_local(&mut self, l: &Local, sp_lo: ModuleFileSpan) -> u16 {
        if let Some(cty) = l.cell {
            let d = self.new_reg(l.ty);
            let _ = cty;
            self.emit(
                Op::GetF {
                    dst: d,
                    obj: l.reg,
                    field: 0,
                    repr: self.types.table().repr_of(l.ty),
                },
                sp_lo,
            );
            return d;
        }
        let reg = self.new_reg(l.ty);
        self.mov_slot(reg, l.reg, l.ty, sp_lo);
        reg
    }

    /// The capture law's write path — every whole-value store to a
    /// local goes through here. A promoted binding stores into its
    /// cell (`SetF`); an ordinary binding moves into its register.
    /// Callers still run `mirror_local` after (a promoted binding's
    /// cell handle never changes, so the mirror is a harmless re-write).
    pub(crate) fn write_local(&mut self, name: IdentId, val: u16, sp_lo: ModuleFileSpan) {
        let Some(l) = self
            .fn_scope
            .locals
            .iter()
            .rev()
            .find(|l| l.name.id == name)
        else {
            return;
        };
        if l.cell.is_some() {
            let repr = self.types.table().repr_of(l.ty);
            self.emit(
                Op::SetF {
                    obj: l.reg,
                    field: 0,
                    val,
                    repr,
                },
                sp_lo,
            );
        } else {
            self.mov_slot(l.reg, val, l.ty, sp_lo);
        }
    }

    /// The park-spill law, the other half of cell-backing: after a
    /// write to an async local lands in its register, mirror it into
    /// the frame field (assignments; bindings go through `bind_local`).
    pub(crate) fn mirror_local(&mut self, name: IdentId, sp_lo: ModuleFileSpan) {
        let (reg, field, ty) = match self
            .fn_scope
            .locals
            .iter()
            .rev()
            .find(|l| l.name.id == name)
        {
            Some(l) if l.field != NO_FIELD => (l.reg, l.field, l.ty),
            _ => return,
        };
        let repr = self.types.table().repr_of(ty);
        let frame_reg = self.weave.frame_reg();
        self.emit(
            Op::SetF {
                obj: frame_reg,
                field,
                val: reg,
                repr,
            },
            sp_lo,
        );
    }
}
