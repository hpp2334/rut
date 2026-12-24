//! The type-id walk — the final-id law's eyes.
//!
//! [`Program::for_each_type_id`] visits EVERY `TypeId` a program
//! carries inside its rows: the mounted type rows, the interface
//! descriptors, the declared-conformance pairs, the async registry,
//! the consts and the function bodies' ops. It never yields a table's
//! own row positions — the vtable, disposal, yield, repr and
//! data-ref tables ARE positions — and it never yields anything the
//! program does not store.
//!
//! The walk is the forcing function: the `Program` destructuring
//! names every field (no `..`), `TyKind` and the op table are matched
//! exhaustively with no wildcard, so a field or id-bearing operand
//! added anywhere breaks THIS build until the walk visits it. Its
//! production consumer is the ids proof ([`Program::unsettled_id`]:
//! the first visited id that names no row); its test consumer is the
//! completeness pin (`tests/type_sites.rs`).

use crate::ops::Op;
use crate::program::{ConstVal, FuncCode, IfaceDesc, Program};
use crate::types::{RutType, TyKind, TypeId};

/// Where a visited type id lives — the `Program` field path, named at
/// family granularity so a survivor of the ids proof names the row
/// family the unsettled id lives in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TypeSite {
    /// `types` — the mounted rows
    Types,
    /// `ifaces` — the interface descriptors' `args` and methods
    Ifaces,
    /// `type_impls` — the declared-conformance pairs' type half
    TypeImpls,
    /// `async_rows` — the registry's keys and row ids
    AsyncRows,
    /// `consts` — `ConstVal::TypeId`
    Consts,
    /// `funcs` — the functions' `params`/`ret`/`regs`
    Funcs,
    /// `funcs.code` — the ops' type-id operands
    FuncsCode,
}

impl std::fmt::Display for TypeSite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            TypeSite::Types => "types",
            TypeSite::Ifaces => "ifaces",
            TypeSite::TypeImpls => "type_impls",
            TypeSite::AsyncRows => "async_rows",
            TypeSite::Consts => "consts",
            TypeSite::Funcs => "funcs",
            TypeSite::FuncsCode => "funcs.code",
        };
        f.write_str(s)
    }
}

impl TyKind {
    /// Visit every `TypeId` this kind carries — elems, keys, vals,
    /// fields, arguments, signatures. Names, trait ids and enum
    /// members carry none. Exhaustive with no wildcard: a new
    /// id-bearing variant breaks this match.
    pub(crate) fn for_each_type_id(&self, f: &mut impl FnMut(TypeId)) {
        match self {
            TyKind::Nil
            | TyKind::Prim(_)
            | TyKind::Str
            | TyKind::Bytes
            | TyKind::Opaque
            | TyKind::Enum { .. }
            | TyKind::Param { .. }
            | TyKind::Err => {}
            TyKind::Array { elem } => f(*elem),
            TyKind::Map { key, val } => {
                f(*key);
                f(*val);
            }
            TyKind::Opt { elem } => f(*elem),
            TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => {
                for field in fields {
                    f(field.ty);
                }
            }
            TyKind::IfaceObj { args, .. } => {
                for &a in args {
                    f(a);
                }
            }
            TyKind::Fn { params, ret } => {
                for &p in params {
                    f(p);
                }
                f(*ret);
            }
        }
    }
}

impl RutType {
    /// Visit the row's own ids: the instantiation base and arguments,
    /// then the kind's.
    pub(crate) fn for_each_type_id(&self, f: &mut impl FnMut(TypeId)) {
        if let Some(inst) = &self.inst {
            f(inst.base);
            for &a in &inst.args {
                f(a);
            }
        }
        self.kind.for_each_type_id(f);
    }
}

impl Op {
    /// THE table of which ops carry a `TypeId` operand: every carrier
    /// maps through `f`, every other op passes through unchanged. The
    /// match is exhaustive with NO wildcard — a new variant, or a new
    /// id-bearing operand on an existing one, breaks this build until
    /// the table names it. This is the one place the question "does
    /// this op carry a type id?" has an answer; the walk rides it.
    pub fn map_type_ids(self, f: &mut impl FnMut(TypeId) -> TypeId) -> Op {
        match self {
            Op::NewCell { dst, ty } => Op::NewCell { dst, ty: f(ty) },
            Op::MakeRecord {
                dst,
                ty,
                argv_off,
                argc,
            } => Op::MakeRecord {
                dst,
                ty: f(ty),
                argv_off,
                argc,
            },
            Op::Own { dst, src, ty } => Op::Own {
                dst,
                src,
                ty: f(ty),
            },
            Op::MakeOpt { dst, src, ty } => Op::MakeOpt {
                dst,
                src,
                ty: f(ty),
            },
            Op::DecodeUtf8 { dst, src, ty } => Op::DecodeUtf8 {
                dst,
                src,
                ty: f(ty),
            },
            Op::MapNew { dst, ty, cap } => Op::MapNew {
                dst,
                ty: f(ty),
                cap,
            },
            Op::MapEntries { dst, map, ty } => Op::MapEntries {
                dst,
                map,
                ty: f(ty),
            },
            Op::ArrNew { dst, ty, len } => Op::ArrNew {
                dst,
                ty: f(ty),
                len,
            },
            Op::ArrLit {
                dst,
                ty,
                argv_off,
                argc,
            } => Op::ArrLit {
                dst,
                ty: f(ty),
                argv_off,
                argc,
            },
            Op::EnumNew { dst, ty, member } => Op::EnumNew {
                dst,
                ty: f(ty),
                member,
            },
            Op::Unbox { dst, box_, ty } => Op::Unbox {
                dst,
                box_,
                ty: f(ty),
            },
            Op::Box { dst, val, ty } => Op::Box {
                dst,
                val,
                ty: f(ty),
            },
            Op::Holds { dst, obj, ty } => Op::Holds {
                dst,
                obj,
                ty: f(ty),
            },
            op @ (Op::Mov { .. }
            | Op::MovRef { .. }
            | Op::Const { .. }
            | Op::ConstRaw { .. }
            | Op::Not { .. }
            | Op::AddF { .. }
            | Op::SubF { .. }
            | Op::MulF { .. }
            | Op::DivF { .. }
            | Op::ModF { .. }
            | Op::NegF { .. }
            | Op::EqF { .. }
            | Op::NeF { .. }
            | Op::LtF { .. }
            | Op::GtF { .. }
            | Op::LeF { .. }
            | Op::GeF { .. }
            | Op::AddI { .. }
            | Op::SubI { .. }
            | Op::MulI { .. }
            | Op::DivI { .. }
            | Op::ModI { .. }
            | Op::WAddI { .. }
            | Op::WSubI { .. }
            | Op::WMulI { .. }
            | Op::AndI { .. }
            | Op::OrI { .. }
            | Op::XorI { .. }
            | Op::ShlI { .. }
            | Op::ShrI { .. }
            | Op::WrapShlI { .. }
            | Op::EqI { .. }
            | Op::NeI { .. }
            | Op::LtI { .. }
            | Op::GtI { .. }
            | Op::LeI { .. }
            | Op::GeI { .. }
            | Op::NegI { .. }
            | Op::StrCmp { .. }
            | Op::ArrayCmp { .. }
            | Op::RefEq { .. }
            | Op::OptCmp { .. }
            | Op::Jmp { .. }
            | Op::Br { .. }
            | Op::BrTable { .. }
            | Op::Call { .. }
            | Op::CallI { .. }
            | Op::CallNat { .. }
            | Op::CallFn { .. }
            | Op::Ret { .. }
            | Op::GetF { .. }
            | Op::SetF { .. }
            | Op::ArrGet { .. }
            | Op::ArrSet { .. }
            | Op::ArrGetF { .. }
            | Op::ArrSetF { .. }
            | Op::MakeClosure { .. }
            | Op::Panic { .. }
            | Op::Conv { .. }
            | Op::StrCodeAt { .. }
            | Op::LoopHead
            | Op::Pad { .. }) => op,
        }
    }

    /// Visit every `TypeId` operand — rides [`Op::map_type_ids`], so
    /// the table stays the one exhaustive answer.
    pub(crate) fn for_each_type_id(&self, f: &mut impl FnMut(TypeId)) {
        let mut g = |t: TypeId| {
            f(t);
            t
        };
        let _ = self.clone().map_type_ids(&mut g);
    }
}

impl Program {
    /// THE walk: every `TypeId` the program carries inside its rows,
    /// each named by its [`TypeSite`]. The destructuring names every
    /// `Program` field — no `..` — so a new field breaks this build
    /// until the walk visits it.
    pub fn for_each_type_id(&self, visit: &mut impl FnMut(TypeSite, TypeId)) {
        let Program {
            name: _,
            types,
            ifaces,
            iface_slots: _,
            type_impls,
            vtables: _,
            disposal_impls: _,
            async_rows,
            yield_slot: _,
            type_repr: _,
            ref_regs: _,
            data_ref_fields: _,
            op_tags: _,
            consts,
            funcs,
            offers: _,
        } = self;

        fn ifaces_walk(ifaces: &[IfaceDesc], visit: &mut impl FnMut(TypeSite, TypeId)) {
            for d in ifaces {
                for &a in &d.args {
                    visit(TypeSite::Ifaces, a);
                }
                for meth in &d.methods {
                    for &p in &meth.params {
                        visit(TypeSite::Ifaces, p);
                    }
                    visit(TypeSite::Ifaces, meth.ret);
                }
            }
        }

        fn funcs_walk(funcs: &[FuncCode], visit: &mut impl FnMut(TypeSite, TypeId)) {
            for f in funcs {
                for &t in &f.params {
                    visit(TypeSite::Funcs, t);
                }
                visit(TypeSite::Funcs, f.ret);
                for &t in &f.regs {
                    visit(TypeSite::Funcs, t);
                }
                for op in &f.code {
                    op.for_each_type_id(&mut |t| visit(TypeSite::FuncsCode, t));
                }
            }
        }

        for row in &types.rows {
            row.for_each_type_id(&mut |t| visit(TypeSite::Types, t));
        }
        ifaces_walk(ifaces, visit);
        for &(t, _) in type_impls {
            visit(TypeSite::TypeImpls, t);
        }
        for r in async_rows {
            for &t in &r.key {
                visit(TypeSite::AsyncRows, t);
            }
            visit(TypeSite::AsyncRows, r.frame_ty);
            visit(TypeSite::AsyncRows, r.ckpt_ty);
            visit(TypeSite::AsyncRows, r.fut_ty);
        }
        for c in consts {
            if let ConstVal::TypeId(t) = c {
                visit(TypeSite::Consts, *t);
            }
        }
        funcs_walk(funcs, visit);
    }

    /// The final-id law's proof: the first type id the program carries
    /// that names no row — `None` when every carried id is settled.
    /// Rides the walk (the forcing function): the first visited id the
    /// table cannot answer. The walk's finish is the one production
    /// caller — the proof runs immediately before it.
    pub fn unsettled_id(&self) -> Option<(TypeSite, TypeId)> {
        let mut found: Option<(TypeSite, TypeId)> = None;
        self.for_each_type_id(&mut |site, id| {
            if found.is_none() && self.types.try_type_at(id).is_none() {
                found = Some((site, id));
            }
        });
        found
    }
}
