//! Body compilation — fused into one walk (M1
//! simplification: bidirectional inference + emission together; the
//! separate SSA-ish HIR is a later pass). Output: typed
//! register bytecode per function, monomorphized.

use crate::check::{Capture, Ctx, FnKey, Inst, TcResult};
use crate::filed::InFile;
use crate::session::files::{ModuleFileId, ModuleFileSpan};
use rut_ast::*;
use rut_ir::ops::*;
use rut_ir::program::ConstVal;
use rut_ir::sym;
use rut_ir::types::*;
use std::collections::HashMap;

pub(crate) mod asyncfn;
mod call;
mod compile;
mod expr;
mod generic;
// crate-internal (never public — `lir::intrinsic::api` is sealed)
pub(crate) mod intrinsic;
mod lit;
mod ops;
mod peephole;
mod slice;
mod sroa;
mod stmt;
mod utf8;

const NEST_MAX: u32 = 1024;

/// The per-function operand pools: ops address their variadic
/// `Reg` lists and `BrTable` arms by `(off, len)` span into these tables
/// instead of owning a `Vec` — that is what keeps `Op` at 16 bytes. Lists
/// are interned (deduplicated) at emission; rewriters that remap registers
/// re-intern, so sharing stays consistent. The empty list is the span
/// `(0, 0)` and is never stored.
pub(crate) struct Pools {
    pub(crate) argv: Vec<Reg>,
    argv_ix: HashMap<Vec<Reg>, u32>,
    pub(crate) labels: Vec<Label>,
}

impl Pools {
    fn new() -> Pools {
        Pools {
            argv: Vec::new(),
            argv_ix: HashMap::new(),
            labels: Vec::new(),
        }
    }

    /// Intern an argument list; returns its `(off, argc)` span.
    pub(crate) fn args(&mut self, a: &[Reg]) -> (u32, u16) {
        if a.is_empty() {
            return (0, 0);
        }
        debug_assert!(
            a.len() <= u16::MAX as usize,
            "operand list longer than the register file"
        );
        if let Some(&off) = self.argv_ix.get(a) {
            return (off, a.len() as u16);
        }
        let off = self.argv.len() as u32;
        self.argv.extend_from_slice(a);
        self.argv_ix.insert(a.to_vec(), off);
        (off, a.len() as u16)
    }

    /// `[recv] ++ args` — the callee's whole parameter list in one span
    /// (`Call`/`CallI` on a receiver member: the receiver is `argv[0]`).
    pub(crate) fn recv_args(&mut self, recv: Reg, a: &[Reg]) -> (u32, u16) {
        let mut l = Vec::with_capacity(a.len() + 1);
        l.push(recv);
        l.extend_from_slice(a);
        self.args(&l)
    }

    /// Intern a branch table; returns its `(off, count)` span.
    pub(crate) fn table(&mut self, t: &[Label]) -> (u32, u16) {
        if t.is_empty() {
            return (0, 0);
        }
        // branch tables are rare (`when` chains); no dedup map for them —
        // identical tables simply share nothing
        let off = self.labels.len() as u32;
        self.labels.extend_from_slice(t);
        (off, t.len() as u16)
    }
}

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

/// `Local.field` outside an async body.
pub(crate) const NO_FIELD: u32 = u32::MAX;

/// The async weave's per-function state, carried on the FnCompiler while
/// an async fn's body compiles.
#[derive(Clone)]
pub(crate) struct AsyncFrame {
    /// argv[0] — the hidden frame cell (register 0 by construction)
    pub(crate) frame_reg: u16,
    /// the engine-minted frame type (locals patch its field list as
    /// bindings compile — the `mk_data_inst` in-place law)
    pub(crate) frame_ty: TypeId,
    /// the checkpoint enum: `s0` plus one member per await; the member
    /// list is patched after the body compiles
    pub(crate) ckpt_ty: TypeId,
    /// next checkpoint index to assign (1 — `s0` is the entry state)
    pub(crate) next_state: u32,
    /// next frame field index for a binding (`LOCALS_BASE` + params)
    pub(crate) next_field: u32,
    /// each await's resume-arm label, in state order — the dispatch
    /// table reads it after the body compiles
    pub(crate) arm_labels: Vec<u32>,
}

pub(crate) struct FnCompiler<'a, 'b> {
    ctx: &'b mut Ctx<'a>,
    regs: Vec<TypeId>,
    code: Vec<Op>,
    pools: Pools,
    spans: Vec<(u32, u32, u32)>,
    locals: Vec<Local>,
    ret_ty: TypeId,
    self_ty: Option<TypeId>,
    subst: Vec<(rut_ir::Name, TypeId)>,
    current_struct: Option<IdentId>,
    depth: u32,
    loops: Vec<(u32, u32)>, // (continue label, break label)
    labels: Vec<Option<u32>>,
    fixups: Vec<(usize, u32, bool)>, // (op index, label id, is_else_target)
    span: ModuleFileSpan,
    /// the register holding the value produced by the last compile_expr
    last_reg: u16,
    /// The capture law's fn-level pre-pass (names only; types resolve
    /// during the fused walk):
    /// - `assigned`: names that are the single-segment LHS of any
    ///   `Assign` (plain + compound) anywhere in the fn body, plus
    ///   every `for..of` loop variable (the element store in the
    ///   expansion IS an assignment — the sugar law).
    /// - `captured`: names referenced inside any lambda body or `for..of`
    ///   body (a flat over-approximation — shadowing only over-promotes,
    ///   which costs a cell and stays correct).
    ///
    /// A binding promotes iff `captured ∩ assigned ∩ is_ref(ty)`, tested
    /// at `bind_local` where the type is resolved.
    assigned: std::collections::HashSet<IdentId>,
    captured: std::collections::HashSet<IdentId>,
    /// disambiguator for the hidden capture-cell record names
    cell_counter: u32,
    /// while inlining a `Slice` accessor, reads of this local
    /// (`self`) use the receiver register directly — no copy, so element
    /// access pays no per-access ref copy
    inline_self: Option<(IdentId, u16)>,
    /// while inlining a returned method body: `(result reg, end label)` —
    /// `return` writes here and jumps, instead of emitting `Op::Ret`
    inline_ret: Option<(u16, u32)>,
    /// struct methods currently being inlined — a recursion guard
    inline_stack: Vec<(IdentId, IdentId)>,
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
    /// while an async fn's body compiles: the frame edge,
    /// and the checkpoint/field allocation counters
    pub(crate) async_frame: Option<AsyncFrame>,
    /// the async block's infer pass (v20): `return` records the found
    /// type instead of checking it, so the block's `T` unifies after the
    /// first weave; the final weave re-runs with `false`
    pub(crate) async_infer: bool,
    /// the infer pass's harvest: each `return`'s found type, in order
    pub(crate) async_founds: Vec<TypeId>,
    /// Definite-return analysis: the last statement compiled cannot
    /// fall through (`return`, real `break`/`continue`, an if/else
    /// whose arms both terminate, an exhaustive `when` whose arms all
    /// terminate). compile_fn reads it after the body: a non-nil fn
    /// with the flag still clear has a path reaching the body's end —
    /// the "checked loosely" comment, now a diagnostic. Sticky by
    /// design: statements after a terminating one are dead code that
    /// still compiles, and the flag never flips back on their account.
    terminated: bool,
    /// The code tail's typeid constant: `Some((reg, ty))` when the LAST
    /// emitted op is a `typeid T` fold's `Const` producing `reg` (any
    /// other op clears it). A `==`/`!=` whose BOTH operands carry the
    /// mark folds to a constant — the static type question
    /// (`typeid T == typeid U`) never executes.
    typeid_tail: Option<(u16, TypeId)>,
    /// The code tail's comparison fold: `Some((reg, bits))` when the
    /// LAST emitted op is the typeid-comparison fold's `ConstRaw`
    /// producing `reg` (any other op clears it). The if lowerings read
    /// it through [`FnCompiler::folded_cond`] to prune the dead arm,
    /// which then neither compiles nor typechecks — the closed-union
    /// dispatch (`typeid T == typeid f32` in a per-member body).
    /// Literal-true conditions keep today's both-arms compile (the
    /// agreement diagnostic stays).
    cond_fold_tail: Option<(u16, u64)>,
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    // ---- infrastructure ----

    pub(crate) fn new_reg(&mut self, ty: TypeId) -> u16 {
        // the file must stay below the NOREG sentinel (u16::MAX) — optional
        // operands use it as "no register" (rut_ir::ops::NOREG)
        assert!(self.regs.len() < NOREG as usize, "register file overflow");
        self.regs.push(ty);
        let r = (self.regs.len() - 1) as u16;
        self.last_reg = r;
        r
    }

    /// Coerce a computed register into a slot's type: a `?T`
    /// slot takes the boxed handle — the mirror of the read-side deref.
    /// The register is returned unchanged when no coercion applies.
    pub(crate) fn coerce_to(
        &mut self,
        t: TypeId,
        to: TypeId,
        reg: u16,
        sp_lo: ModuleFileSpan,
    ) -> u16 {
        if t != to {
            if let TyKind::Opt { elem } = self.ctx.types.kind(to).clone() {
                if elem == t {
                    let dst = self.new_reg(to);
                    self.emit(
                        Op::MakeOpt {
                            dst,
                            src: reg,
                            ty: to,
                        },
                        sp_lo,
                    );
                    return dst;
                }
            }
        }
        reg
    }

    /// Move a value into `dst` under the sharing law: every
    /// cell type binds a reference (MovRef — retain new, release old);
    /// primitives and `fn` values copy their immediate slot (Mov).
    /// Binding is O(1) for records, arrays, `str`, `?T` — a share, never
    /// a copy.
    pub(crate) fn mov_slot(&mut self, dst: u16, src: u16, ty: TypeId, sp_lo: ModuleFileSpan) {
        if self.ctx.types.is_ref(ty) {
            self.emit(Op::MovRef { dst, src }, sp_lo);
        } else {
            self.emit(Op::Mov { dst, src }, sp_lo);
        }
    }

    /// Concrete → trait-slot widening at a value boundary.
    /// A by-value concrete (a scalar — records/`str`/`bytes` already are
    /// cell handles) is BOXED: `Op::Box` carries the concrete type, so the
    /// slot always holds a cell handle — every ref op on the slot is safe
    /// and the vtable dispatch reads the cell's own type. The mirror is
    /// the prim-target body method's prologue unbox (the slot ABI). A
    /// no-op for slot-typed and ref-typed values.
    pub(crate) fn widen_to_slot(&mut self, _t: TypeId, to: TypeId, _sp_lo: ModuleFileSpan) {
        // The slot always holds a cell handle: only ref-repr values
        // (structs/enums — the types that can carry inherent members)
        // satisfy an interface, so no box is ever minted at an
        // interface widening. (`Op::Box` lives on as the erasure
        // primitive's `opaque(v)` mint, not a slot form.)
        let _ = to;
    }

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
        if let TyKind::Opt { .. } = self.ctx.types.kind(ty) {
            self.ctx.err(
                sp,
                format!(
                    "`{}` derefs only through `!` — spell the assert (`v!`)",
                    self.ctx.type_name(ty)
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
        match self.ctx.types.kind(ty).clone() {
            TyKind::Opt { elem } => {
                let d = self.new_reg(elem);
                let repr = self.ctx.types.repr_of(elem);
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
                if !self.ctx.ty_is_err(ty) {
                    self.ctx.err(
                        sp,
                        format!(
                            "`!` asserts non-nil — `{}` has no `?` to peel",
                            self.ctx.type_name(ty)
                        ),
                    );
                }
                Err(())
            }
        }
    }

    /// Intern an argument list into the function's operand pool.
    pub(crate) fn pool_args(&mut self, a: &[Reg]) -> (u32, u16) {
        self.pools.args(a)
    }

    /// Intern `[recv] ++ args` (the callee's whole parameter list).
    pub(crate) fn pool_recv_args(&mut self, recv: Reg, a: &[Reg]) -> (u32, u16) {
        self.pools.recv_args(recv, a)
    }

    pub(crate) fn emit(&mut self, op: Op, at: ModuleFileSpan) {
        self.spans
            .push((self.code.len() as u32, at.file.0, at.value.lo));
        // any op ends both tails: the typeid Const and the comparison
        // fold's ConstRaw must each be the code's DEFINING op for the
        // fold detection and the pruning to fire
        self.typeid_tail = None;
        self.cond_fold_tail = None;
        self.code.push(op);
    }

    /// Mark the just-emitted `ConstRaw` as the typeid comparison
    /// fold's constant — the pruning signal the if lowerings read.
    fn mark_cond_fold(&mut self, dst: u16, bits: bool) {
        self.cond_fold_tail = Some((dst, bits as u64));
    }

    /// The folded value of a condition register: `Some(bits)` when the
    /// condition's compile ENDED on the typeid-comparison fold's
    /// `ConstRaw` producing `cond_reg` — the if lowerings prune the
    /// dead arm (it neither compiles nor typechecks). Anything compiled
    /// after the fold clears the tail, so the answer is conservative.
    pub(crate) fn folded_cond(&self, cond_reg: u16) -> Option<u64> {
        match self.cond_fold_tail {
            Some((dst, bits)) if dst == cond_reg => Some(bits),
            _ => None,
        }
    }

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
    /// Primitives, `nil`, and `fn` values never promote: their capture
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
        let (mut field, mut frame_reg) = (NO_FIELD, 0);
        if let Some(f) = &self.async_frame {
            field = f.next_field;
            frame_reg = f.frame_reg;
        }
        // capture-law promotion: `self` never promotes (the Slice
        // accessor inlining reads the receiver register raw, and a
        // reassigned `self` has no cross-frame observer worth the risk)
        let promote = name.id != sym::SELF
            && self.captured.contains(&name.id)
            && self.assigned.contains(&name.id)
            && self.ctx.types.is_ref(ty);
        let mut cell = None;
        if promote {
            let cname = rut_ir::Name::new(
                rut_ir::sym::CELL,
                format!("#cell@{}@{}", name.text, self.cell_counter),
            );
            self.cell_counter += 1;
            let field_name = name.clone();
            let cty = self.ctx.types.push(RutType {
                name: cname,
                inst: None,
                kind: TyKind::Struct {
                    fields: vec![FieldInfo {
                        name: field_name,
                        ty,
                        vis: FieldVis::Pub,
                        is_const: false,
                    }],
                },
            });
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
            if field != NO_FIELD {
                if let Some(f) = &mut self.async_frame {
                    f.next_field += 1;
                    let frame_ty = f.frame_ty;
                    // the frame type's field list grows with the body (the
                    // mk_data_inst in-place patch law): NewCell reads the
                    // final list at runtime
                    crate::lir::asyncfn::append_frame_field(self.ctx, frame_ty, name.clone(), cty);
                }
                let repr = self.ctx.types.repr_of(cty);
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
            self.locals.push(Local {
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
        if field != NO_FIELD {
            if let Some(f) = &mut self.async_frame {
                f.next_field += 1;
                let frame_ty = f.frame_ty;
                // the frame type's field list grows with the body (the
                // mk_data_inst in-place patch law): NewCell reads the
                // final list at runtime
                crate::lir::asyncfn::append_frame_field(self.ctx, frame_ty, name.clone(), ty);
            }
            let repr = self.ctx.types.repr_of(ty);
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
        self.locals.push(Local {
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
            let l = &self.locals[idx];
            (l.name.clone(), l.ty)
        };
        if name.id == sym::SELF {
            return;
        }
        if !(self.captured.contains(&name.id)
            && self.assigned.contains(&name.id)
            && self.ctx.types.is_ref(ty))
        {
            return;
        }
        let cname = rut_ir::Name::new(
            rut_ir::sym::CELL,
            format!("#cell@{}@{}", name.text, self.cell_counter),
        );
        self.cell_counter += 1;
        let field_name = name.clone();
        let cty = self.ctx.types.push(RutType {
            name: cname,
            inst: None,
            kind: TyKind::Struct {
                fields: vec![FieldInfo {
                    name: field_name,
                    ty,
                    vis: FieldVis::Pub,
                    is_const: false,
                }],
            },
        });
        let old = self.locals[idx].reg;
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
        self.locals[idx].reg = crec;
        self.locals[idx].cell = Some(cty);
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
                    repr: self.ctx.types.repr_of(l.ty),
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
        let Some(l) = self.locals.iter().rev().find(|l| l.name.id == name) else {
            return;
        };
        if l.cell.is_some() {
            let repr = self.ctx.types.repr_of(l.ty);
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
        let (reg, field, ty) = match self.locals.iter().rev().find(|l| l.name.id == name) {
            Some(l) if l.field != NO_FIELD => (l.reg, l.field, l.ty),
            _ => return,
        };
        let repr = self.ctx.types.repr_of(ty);
        let frame_reg = self.async_frame.as_ref().map(|f| f.frame_reg).unwrap_or(0);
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

    /// A null-slot constant in a fresh register (the DONE sentinel and
    /// the drop path's releases).
    pub(crate) fn emit_null(&mut self, sp_lo: ModuleFileSpan) -> u16 {
        let dst = self.new_reg(TY_OPAQUE);
        self.emit(Op::ConstRaw { dst, bits: 0 }, sp_lo);
        dst
    }

    pub(crate) fn new_label(&mut self) -> u32 {
        self.labels.push(None);
        (self.labels.len() - 1) as u32
    }
    pub(crate) fn bind(&mut self, l: u32) {
        self.labels[l as usize] = Some(self.code.len() as u32);
    }
    pub(crate) fn resolve_labels(&mut self) {
        for (op_idx, l, is_else) in std::mem::take(&mut self.fixups) {
            let target = self.labels[l as usize].unwrap_or(0);
            match &mut self.code[op_idx] {
                Op::Jmp { target: t } => *t = target,
                Op::Br { then_t, else_t, .. } => {
                    if is_else {
                        *else_t = target;
                    } else {
                        *then_t = target;
                    }
                }
                Op::BrTable {
                    table_off,
                    count,
                    default,
                    ..
                } => {
                    if is_else {
                        *default = target;
                    } else if *count > 0 {
                        self.pools.labels[*table_off as usize] = target;
                    }
                }
                _ => unreachable!(),
            }
        }
    }
    pub(crate) fn jmp(&mut self, l: u32) {
        self.fixups.push((self.code.len(), l, false));
        self.emit(Op::Jmp { target: 0 }, self.span);
    }
    pub(crate) fn br(&mut self, cond: u16, then_l: u32, else_l: u32) {
        self.fixups.push((self.code.len(), then_l, false));
        self.fixups.push((self.code.len(), else_l, true));
        self.emit(
            Op::Br {
                cond,
                then_t: 0,
                else_t: 0,
            },
            self.span,
        );
    }

    pub(crate) fn resolve_type_now(&mut self, node: TyRef) -> TypeId {
        // `Self` (bare or under `?`, at any structural depth — the
        // rut-json batch phase 1) binds to the enclosing type inside
        // method bodies. The signature door remembers (the
        // one-resolution law) — a body reads what the box question or
        // a call site already resolved.
        self.ctx.resolve_sig_ty(node, &self.subst, self.self_ty)
    }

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

    pub(crate) fn konst(&mut self, v: ConstVal) -> u16 {
        // dedup
        if let Some(i) = self.ctx.consts.iter().position(|c| *c == v) {
            return i as u16;
        }
        self.ctx.consts.push(v);
        (self.ctx.consts.len() - 1) as u16
    }

    pub(crate) fn enter(&mut self) -> bool {
        self.depth += 1;
        if self.depth > NEST_MAX {
            self.ctx.err(
                self.span.range(self.span.value.lo, self.span.value.lo + 1),
                "expression nesting too deep",
            );
            return false;
        }
        true
    }
    pub(crate) fn leave(&mut self) {
        self.depth -= 1;
    }
}
