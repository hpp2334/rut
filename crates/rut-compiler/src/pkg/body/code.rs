//! The emitter capsule: the register file, the op buffer, the span
//! table, the operand pools, the label table and the two peephole
//! tails — one sealed file (BC2), the walk's verbs beside them, and
//! the body's one exit (`finish`).

use super::*;

/// The per-function operand pools: ops address their variadic
/// `Reg` lists and `BrTable` arms by `(off, len)` span into these tables
/// instead of owning a `Vec` — that is what keeps `Op` at 16 bytes. Lists
/// are interned (deduplicated) at emission; rewriters that remap registers
/// re-intern, so sharing stays consistent. The empty list is the span
/// `(0, 0)` and is never stored.
pub(crate) struct Pools {
    pub(super) argv: Vec<Reg>,
    argv_ix: HashMap<Vec<Reg>, u32>,
    pub(super) labels: Vec<Label>,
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

/// The emitter's state, sealed in this file (BC2): the walk reaches it
/// through the doors below, and the `impl FnCompiler` verbs beside
/// them own it outright.
pub(crate) struct Code {
    regs: Vec<TypeId>,
    ops: Vec<Op>,
    spans: Vec<(u32, u32, u32)>,
    pools: Pools,
    labels: Vec<Option<u32>>,
    fixups: Vec<(usize, u32, Fix)>, // (op index, label id, which target)
    /// the frame-slot ops whose `field` is still register-relative — the
    /// park-spill run's base is added once the frame places the run
    slot_fixups: Vec<usize>,
    /// the register holding the value produced by the last compile_expr
    last_reg: u16,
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

impl Code {
    pub(super) fn new() -> Code {
        Code {
            regs: Vec::new(),
            ops: Vec::new(),
            spans: Vec::new(),
            pools: Pools::new(),
            labels: Vec::new(),
            fixups: Vec::new(),
            slot_fixups: Vec::new(),
            last_reg: 0,
            typeid_tail: None,
            cond_fold_tail: None,
        }
    }

    pub(crate) fn last_reg(&self) -> u16 {
        self.last_reg
    }

    /// The highest allocated register (the frame register always exists
    /// before any park asks).
    pub(crate) fn highest_reg(&self) -> u16 {
        self.regs.len() as u16 - 1
    }

    pub(crate) fn set_last_reg(&mut self, reg: u16) {
        self.last_reg = reg;
    }

    /// The type a register was allocated with.
    pub(crate) fn ty_of(&self, reg: u16) -> TypeId {
        self.regs[reg as usize]
    }

    /// Resolve the parked slot ops against the spill run's base: each
    /// recorded op's register-relative `field` becomes its frame field.
    pub(crate) fn resolve_slots(&mut self, base: u32) {
        for op_idx in std::mem::take(&mut self.slot_fixups) {
            match &mut self.ops[op_idx] {
                Op::SetF { field, .. } | Op::GetF { field, .. } => *field += base,
                _ => unreachable!(),
            }
        }
    }

    /// The code tail's typeid constant, as the previous op left it.
    pub(crate) fn typeid_tail(&self) -> Option<(u16, TypeId)> {
        self.typeid_tail
    }

    /// Mark the just-emitted `Const` as the typeid fold's constant.
    pub(crate) fn mark_typeid_tail(&mut self, reg: u16, ty: TypeId) {
        self.typeid_tail = Some((reg, ty));
    }
}

/// One unresolved jump: which target of the op at the fixup's index
/// the label fills once it binds — a `Br`'s then/else arm, a
/// `BrTable`'s default, or one arm of the interned table (`Arm(i)`).
enum Fix {
    Then,
    Else,
    Arm(u16),
}

/// What the three entries differ by at the exit. An open record.
pub(crate) struct FuncShape {
    pub(crate) name: Box<str>,
    pub(crate) params: Vec<TypeId>,
    pub(crate) ret: TypeId,
    pub(crate) n_captures: u32,
}

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
    // ---- infrastructure ----

    pub(super) fn new_reg(&mut self, ty: TypeId) -> u16 {
        // the file must stay below the NOREG sentinel (u16::MAX) — optional
        // operands use it as "no register" (rut_ir::ops::NOREG)
        assert!(
            self.code.regs.len() < NOREG as usize,
            "register file overflow"
        );
        self.code.regs.push(ty);
        let r = (self.code.regs.len() - 1) as u16;
        self.code.last_reg = r;
        r
    }

    /// Coerce a computed register into a slot's type: a `?T`
    /// slot takes the boxed handle — the mirror of the read-side deref.
    /// The register is returned unchanged when no coercion applies.
    pub(super) fn coerce_to(
        &mut self,
        t: TypeId,
        to: TypeId,
        reg: u16,
        sp_lo: ModuleFileSpan,
    ) -> u16 {
        if t != to {
            if let TyKind::Opt { elem } = self.types.table().kind(to).clone() {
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
    /// primitives and `function` values copy their immediate slot (Mov).
    /// Binding is O(1) for records, arrays, `str`, `?T` — a share, never
    /// a copy.
    pub(super) fn mov_slot(&mut self, dst: u16, src: u16, ty: TypeId, sp_lo: ModuleFileSpan) {
        if self.types.table().is_ref(ty) {
            self.emit(Op::MovRef { dst, src }, sp_lo);
        } else {
            self.emit(Op::Mov { dst, src }, sp_lo);
        }
    }

    /// Intern an argument list into the function's operand pool.
    pub(super) fn pool_args(&mut self, a: &[Reg]) -> (u32, u16) {
        self.code.pools.args(a)
    }

    /// Intern `[recv] ++ args` (the callee's whole parameter list).
    pub(super) fn pool_recv_args(&mut self, recv: Reg, a: &[Reg]) -> (u32, u16) {
        self.code.pools.recv_args(recv, a)
    }

    pub(super) fn emit(&mut self, op: Op, at: ModuleFileSpan) {
        self.code
            .spans
            .push((self.code.ops.len() as u32, at.file.0, at.value.lo));
        // any op ends both tails: the typeid Const and the comparison
        // fold's ConstRaw must each be the code's DEFINING op for the
        // fold detection and the pruning to fire
        self.code.typeid_tail = None;
        self.code.cond_fold_tail = None;
        self.code.ops.push(op);
    }

    /// Emit a frame-slot op whose field is register-relative until the
    /// frame's park-spill run is placed.
    pub(super) fn emit_frame_slot(&mut self, op: Op, at: ModuleFileSpan) {
        debug_assert!(matches!(op, Op::SetF { .. } | Op::GetF { .. }));
        self.emit(op, at);
        self.code.slot_fixups.push(self.code.ops.len() - 1);
    }

    /// Mark the just-emitted `ConstRaw` as the typeid comparison
    /// fold's constant — the pruning signal the if lowerings read.
    pub(crate) fn mark_cond_fold(&mut self, dst: u16, bits: bool) {
        self.code.cond_fold_tail = Some((dst, bits as u64));
    }

    /// The folded value of a condition register: `Some(bits)` when the
    /// condition's compile ENDED on the typeid-comparison fold's
    /// `ConstRaw` producing `cond_reg` — the if lowerings prune the
    /// dead arm (it neither compiles nor typechecks). Anything compiled
    /// after the fold clears the tail, so the answer is conservative.
    pub(super) fn folded_cond(&self, cond_reg: u16) -> Option<u64> {
        match self.code.cond_fold_tail {
            Some((dst, bits)) if dst == cond_reg => Some(bits),
            _ => None,
        }
    }

    /// A null-slot constant in a fresh register (the DONE sentinel and
    /// the drop path's releases).
    pub(super) fn emit_null(&mut self, sp_lo: ModuleFileSpan) -> u16 {
        let dst = self.new_reg(TY_OPAQUE);
        self.emit(Op::ConstRaw { dst, bits: 0 }, sp_lo);
        dst
    }

    pub(crate) fn konst(&mut self, v: ConstVal) -> u32 {
        self.build.konst(v)
    }

    pub(super) fn new_label(&mut self) -> u32 {
        self.code.labels.push(None);
        (self.code.labels.len() - 1) as u32
    }
    pub(super) fn bind(&mut self, l: u32) {
        self.code.labels[l as usize] = Some(self.code.ops.len() as u32);
    }
    fn resolve_labels(&mut self) {
        for (op_idx, l, fix) in std::mem::take(&mut self.code.fixups) {
            let target = self.code.labels[l as usize].unwrap_or(0);
            match (&mut self.code.ops[op_idx], fix) {
                (Op::Jmp { target: t }, _) => *t = target,
                (Op::Br { then_t, .. }, Fix::Then) => *then_t = target,
                (Op::Br { else_t, .. }, Fix::Else) => *else_t = target,
                (Op::BrTable { default, .. }, Fix::Else) => *default = target,
                (Op::BrTable { table_off, .. }, Fix::Arm(i)) => {
                    self.code.pools.labels[*table_off as usize + i as usize] = target;
                }
                _ => unreachable!(),
            }
        }
    }
    pub(super) fn jmp(&mut self, l: u32) {
        self.code.fixups.push((self.code.ops.len(), l, Fix::Then));
        self.emit(Op::Jmp { target: 0 }, self.flow.span());
    }
    pub(super) fn br(&mut self, cond: u16, then_l: u32, else_l: u32) {
        self.code
            .fixups
            .push((self.code.ops.len(), then_l, Fix::Then));
        self.code
            .fixups
            .push((self.code.ops.len(), else_l, Fix::Else));
        self.emit(
            Op::Br {
                cond,
                then_t: 0,
                else_t: 0,
            },
            self.flow.span(),
        );
    }

    /// Emit a `BrTable` over `arms` (interned label ids) with `default`
    /// (BC6): the arms intern into the pool and ONE fixup per arm plus
    /// one for the default lets `resolve_labels` fill the table and the
    /// default once the labels bind.
    pub(super) fn br_table(&mut self, idx: u16, arms: &[u32], default: u32, at: ModuleFileSpan) {
        let (table_off, count) = self.code.pools.table(arms);
        let brt = self.code.ops.len();
        for (i, l) in arms.iter().enumerate() {
            self.code.fixups.push((brt, *l, Fix::Arm(i as u16)));
        }
        self.code.fixups.push((brt, default, Fix::Else));
        self.emit(
            Op::BrTable {
                idx,
                table_off,
                count,
                default: 0,
            },
            at,
        );
    }

    /// The body's one exit (BC8): resolve the labels, run the
    /// post-passes, build the `FuncCode` from `shape` and place it at
    /// the slot `fid` of the Build.
    pub(super) fn finish(mut self, fid: u32, shape: FuncShape) {
        assert!(
            self.code.slot_fixups.is_empty(),
            "a woven body staged a park without placing its spill run"
        );
        self.resolve_labels();
        let (code, spans) = opt::sroa::run(
            self.code.ops,
            self.code.spans,
            &mut self.code.pools,
            &self.pkg_scope.disposal_set(),
        );
        let (code, spans, pools) = opt::peephole::run(
            code,
            spans,
            self.code.pools,
            self.types.table(),
            &self.code.regs,
        );
        let Pools { argv, labels, .. } = pools;
        let regs = self.code.regs;
        // pc → (line, col) beside the byte-offset span table, HERE
        // where the body is placed — this package's module-file map is
        // in hand (the compiler's lowering carries byte offsets only).
        // 1-based both; parallel to `spans` entry-for-entry, consumed
        // lazily by the StackTrace members. Each frame's line is read
        // from ITS module file's own table — over the normalized text
        // the span indexes; never a caller's raw input, and never a
        // scan of a joined text (there is none). The engine-minted
        // bodies carry no spans and so no positions.
        let files = self.pkg_scope.files();
        let pos: Vec<(u32, u32)> = spans
            .iter()
            .map(|&(_, module_file, lo)| {
                let at = crate::filed::InFile::new(
                    crate::module_tree::ModuleId(module_file),
                    rut_ast::lexer::span::Span::new(lo, lo),
                );
                (
                    files.line_of(at) + 1,
                    at.value.lo - files.line_start_of(at) + 1,
                )
            })
            .collect();
        let fc = rut_ir::program::FuncCode {
            name: shape.name,
            params: shape.params,
            ret: shape.ret,
            n_captures: shape.n_captures,
            regs,
            argv,
            labels,
            code,
            spans,
            pos,
            host: None,
        };
        self.build.place(fid, fc);
    }
}
