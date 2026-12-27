//! The emitter capsule: the register file, the op buffer, the span
//! table, the operand pools, the label table and the two peephole
//! tails — one sealed file, the lowering's verbs beside them, and the
//! body's one exit (`finish`).

use rut_ir::ops::{Label, Op, Reg, NOREG};
use rut_ir::program::FuncCode;
use rut_ir::types::{TypeId, TypeTable};
use std::collections::HashMap;

use crate::keyed::{BodyKey, TypeKey};
use crate::pkg::lower::place::PlaceCtx;
use crate::pkg::state::TcResult;
use crate::session::files::ModuleFileSpan;
use crate::typed::TypedIr;

use super::opt;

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
}

/// The emitter's state, sealed in this file: the lowering reaches it
/// through the doors below.
pub(crate) struct Code {
    regs: Vec<TypeId>,
    ops: Vec<Op>,
    spans: Vec<(u32, u32, u32)>,
    pools: Pools,
    labels: Vec<Option<u32>>,
    fixups: Vec<(usize, u32, Fix)>, // (op index, label id, which target)
    /// the register holding the value produced by the last lower_expr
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
    /// it through [`Code::folded_cond`] to prune the dead arm,
    /// which then neither compiles nor typechecks — the closed-union
    /// dispatch (`typeid T == typeid f32` in a per-member body).
    /// Literal-true conditions keep today's both-arms compile (the
    /// agreement diagnostic stays).
    cond_fold_tail: Option<(u16, u64)>,
}

impl Code {
    pub(crate) fn new() -> Code {
        Code {
            regs: Vec::new(),
            ops: Vec::new(),
            spans: Vec::new(),
            pools: Pools::new(),
            labels: Vec::new(),
            fixups: Vec::new(),
            last_reg: 0,
            typeid_tail: None,
            cond_fold_tail: None,
        }
    }

    pub(crate) fn last_reg(&self) -> u16 {
        self.last_reg
    }

    pub(crate) fn set_last_reg(&mut self, reg: u16) {
        self.last_reg = reg;
    }

    /// The code tail's typeid constant, as the previous op left it.
    pub(crate) fn typeid_tail(&self) -> Option<(u16, TypeId)> {
        self.typeid_tail
    }

    /// Mark the just-emitted `Const` as the typeid fold's constant.
    pub(crate) fn mark_typeid_tail(&mut self, reg: u16, ty: TypeId) {
        self.typeid_tail = Some((reg, ty));
    }

    /// Mark the just-emitted comparison fold's `ConstRaw`.
    pub(crate) fn mark_cond_fold(&mut self, dst: u16, bits: bool) {
        self.cond_fold_tail = Some((dst, bits as u64));
    }

    /// The folded condition as the lowering left it.
    pub(crate) fn folded_cond(&self, cond_reg: u16) -> Option<u64> {
        match self.cond_fold_tail {
            Some((dst, bits)) if dst == cond_reg => Some(bits),
            _ => None,
        }
    }

    /// Allocate a fresh register of type `ty`.
    pub(crate) fn alloc_reg(&mut self, ty: TypeId) -> u16 {
        assert!(self.regs.len() < NOREG as usize, "register file overflow");
        self.regs.push(ty);
        let r = (self.regs.len() - 1) as u16;
        self.last_reg = r;
        r
    }

    /// Intern an argument list.
    pub(crate) fn intern_args(&mut self, a: &[Reg]) -> (u32, u16) {
        self.pools.args(a)
    }

    /// Intern `[recv] ++ args`.
    pub(crate) fn intern_recv_args(&mut self, recv: Reg, a: &[Reg]) -> (u32, u16) {
        self.pools.recv_args(recv, a)
    }

    /// Push one op with its span.
    pub(crate) fn push_op(&mut self, op: Op, at: ModuleFileSpan) {
        self.spans
            .push((self.ops.len() as u32, at.file.0, at.value.lo));
        self.typeid_tail = None;
        self.cond_fold_tail = None;
        self.ops.push(op);
    }

    pub(crate) fn new_lab(&mut self) -> u32 {
        self.labels.push(None);
        (self.labels.len() - 1) as u32
    }

    pub(crate) fn bind_lab(&mut self, l: u32) {
        self.labels[l as usize] = Some(self.ops.len() as u32);
    }

    pub(crate) fn emit_jmp(&mut self, l: u32, sp: ModuleFileSpan) {
        self.fixups.push((self.ops.len(), l, Fix::Then));
        self.push_op(Op::Jmp { target: 0 }, sp);
    }

    pub(crate) fn emit_br(&mut self, cond: u16, then_l: u32, else_l: u32, sp: ModuleFileSpan) {
        self.fixups.push((self.ops.len(), then_l, Fix::Then));
        self.fixups.push((self.ops.len(), else_l, Fix::Else));
        self.push_op(
            Op::Br {
                cond,
                then_t: 0,
                else_t: 0,
            },
            sp,
        );
    }

    fn resolve_labels(&mut self) {
        for (op_idx, l, fix) in std::mem::take(&mut self.fixups) {
            let target = self.labels[l as usize].unwrap_or(0);
            match (&mut self.ops[op_idx], fix) {
                (Op::Jmp { target: t }, _) => *t = target,
                (Op::Br { then_t, .. }, Fix::Then) => *then_t = target,
                (Op::Br { else_t, .. }, Fix::Else) => *else_t = target,
                (Op::BrTable { default, .. }, Fix::Else) => *default = target,
                _ => unreachable!(),
            }
        }
    }

    /// Build the finished body code from the capsule (labels resolved,
    /// optimizer run, positions resolved through `files`).
    pub(crate) fn finish(
        mut self,
        shape: FuncShape,
        disposal_set: &std::collections::HashSet<TypeId>,
        table: &TypeTable,
        positions: &std::collections::HashMap<(u32, u32), (u32, u32)>,
    ) -> FuncCode {
        self.resolve_labels();
        let (code, spans) = opt::sroa::run(self.ops, self.spans, &mut self.pools, disposal_set);
        let (code, spans, pools) = opt::peephole::run(code, spans, self.pools, table, &self.regs);
        let Pools { argv, labels, .. } = pools;
        let regs = self.regs;
        let pos: Vec<(u32, u32)> = spans
            .iter()
            .map(|&(_, module_file, lo)| {
                positions.get(&(module_file, lo)).copied().unwrap_or((1, 1))
            })
            .collect();
        FuncCode {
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
        }
    }
}

/// One unresolved jump: which target of the op at the fixup's index
/// the label fills once it binds — a `Br`'s then/else arm, a
/// `BrTable`'s default, or one arm of the interned table (`Arm(i)`).
enum Fix {
    Then,
    Else,
}

/// What the three entries differ by at the exit. An open record.
pub(crate) struct FuncShape {
    pub(crate) name: Box<str>,
    pub(crate) params: Vec<TypeId>,
    pub(crate) ret: TypeId,
    pub(crate) n_captures: u32,
}

pub(crate) fn positions_of(ir: &TypedIr) -> HashMap<(u32, u32), (u32, u32)> {
    let mut map = HashMap::new();
    for (at, pos) in ir.spans.iter().zip(ir.pos.iter()) {
        map.insert((at.file.0, at.value.lo), *pos);
    }
    map
}

pub(crate) fn binding_name(ir: &TypedIr, binding: crate::keyed::BindingId) -> rut_ir::Name {
    ir.bindings
        .iter()
        .find(|b| b.binding == binding)
        .map(|b| b.name.clone())
        .unwrap_or_else(|| rut_ir::Name::new(rut_ir::sym::CELL, format!("binding@{}", binding.0)))
}

pub(crate) fn root_shape(
    ctx: &PlaceCtx<'_, '_>,
    key: &BodyKey,
    ir: &TypedIr,
) -> TcResult<FuncShape> {
    let params = ir
        .params
        .iter()
        .map(|p| {
            if let TypeKey::Fixed(id) = p.ty {
                Ok(id)
            } else {
                ctx.types.lookup_key(&p.ty).ok_or(())
            }
        })
        .collect::<TcResult<Vec<TypeId>>>()?;
    let ret = match &ir.ret {
        TypeKey::Fixed(id) => *id,
        k => ctx.types.lookup_key(k).ok_or(())?,
    };
    let name: Box<str> = match key {
        BodyKey::Node { node, .. } => ctx
            .decl(node)
            .map(|d| d.name.text.clone())
            .unwrap_or_else(|| name_from_key(ctx, key)),
        _ => name_from_key(ctx, key),
    };
    Ok(FuncShape {
        name,
        params,
        ret,
        n_captures: 0,
    })
}

fn name_from_key(ctx: &PlaceCtx<'_, '_>, key: &BodyKey) -> Box<str> {
    match key {
        BodyKey::Node { node, .. } => ctx
            .decl(node)
            .map(|d| d.name.text.clone())
            .unwrap_or_else(|| "body".into()),
        BodyKey::HostFamily { of, family } => {
            let base = ctx
                .decl(of)
                .map(|d| d.name.text.to_string())
                .unwrap_or_else(|| "host".to_string());
            let suffix = match family {
                crate::keyed::HostAsyncPart::Start => "__start",
                crate::keyed::HostAsyncPart::Yield => "__yield",
                crate::keyed::HostAsyncPart::Take => "__take",
                crate::keyed::HostAsyncPart::Cancel => "__cancel",
            };
            format!("{base}{suffix}").into()
        }
        BodyKey::EngineNative(id) => format!("native@{}", id.0).into(),
    }
}
