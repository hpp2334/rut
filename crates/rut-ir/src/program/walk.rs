//! The type-id walk — the final-id law's eyes.
//!
//! [`Program::for_each_type_id`] visits EVERY `TypeId` a program
//! carries inside its rows: the mounted type rows, the interface
//! descriptors, the declared-conformance pairs, the consts and the
//! function bodies' ops. It never yields a table's own row positions
//! — the vtable, disposal, repr and data-ref tables ARE positions —
//! and it never yields anything the program does not store.
//!
//! The walk is the forcing function: the `Program` destructuring
//! names every field (no `..`), `TyKind` and the op table are matched
//! exhaustively with no wildcard, so a field or id-bearing operand
//! added anywhere breaks THIS build until the walk visits it. Its
//! production consumer is the ids proof ([`Program::unsettled_id`]:
//! the first visited id that names no row); its test consumer is the
//! completeness pin (`tests/type_sites.rs`).

use crate::ops::Op;
use crate::program::{ConstVal, Func, IfaceDesc, Program};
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
            TyKind::Future { elem } => f(*elem),
            TyKind::Struct { fields } => {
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
    /// Visit the row's own ids: the kind's.
    pub(crate) fn for_each_type_id(&self, f: &mut impl FnMut(TypeId)) {
        self.kind.for_each_type_id(f);
    }
}

/// One mutable id-bearing reference inside an op, handed to `Op::map_refs`.
pub enum Ref<'a> {
    Fn(&'a mut u32),
    Slot(&'a mut u32),
    Const(&'a mut u32),
}

impl TyKind {
    /// Map every embedded type id and interface id through the closures.
    pub fn map_ids(&mut self, ty: &dyn Fn(TypeId) -> TypeId, iface: &dyn Fn(u32) -> u32) {
        match self {
            TyKind::Nil
            | TyKind::Prim(_)
            | TyKind::Str
            | TyKind::Bytes
            | TyKind::Opaque
            | TyKind::Enum { .. }
            | TyKind::Param { .. }
            | TyKind::Err => {}
            TyKind::Array { elem } => *elem = ty(*elem),
            TyKind::Map { key, val } => {
                *key = ty(*key);
                *val = ty(*val);
            }
            TyKind::Opt { elem } => *elem = ty(*elem),
            TyKind::Future { elem } => *elem = ty(*elem),
            TyKind::Struct { fields } => {
                for field in fields {
                    field.ty = ty(field.ty);
                }
            }
            TyKind::IfaceObj { iface_id, args, .. } => {
                *iface_id = iface(*iface_id);
                for a in args {
                    *a = ty(*a);
                }
            }
            TyKind::Fn { params, ret } => {
                for p in params {
                    *p = ty(*p);
                }
                *ret = ty(*ret);
            }
        }
    }
}

impl IfaceDesc {
    /// Map every type id carried by the descriptor.
    pub fn map_type_ids(&mut self, f: &dyn Fn(TypeId) -> TypeId) {
        for a in &mut self.args {
            *a = f(*a);
        }
        for m in &mut self.methods {
            for p in &mut m.params {
                *p = f(*p);
            }
            m.ret = f(m.ret);
        }
    }
}

impl Op {
    /// THE table of which ops carry a `TypeId` operand: every carrier
    /// maps in place through `f`, every other op passes through
    /// unchanged. The match is exhaustive with NO wildcard — a new
    /// variant, or a new id-bearing operand on an existing one, breaks
    /// this build until the table names it.
    pub fn map_type_ids(&mut self, f: &mut dyn FnMut(TypeId) -> TypeId) {
        match self {
            Op::NewCell { ty, .. }
            | Op::MakeRecord { ty, .. }
            | Op::Own { ty, .. }
            | Op::MakeOpt { ty, .. }
            | Op::DecodeUtf8 { ty, .. }
            | Op::MapNew { ty, .. }
            | Op::MapEntries { ty, .. }
            | Op::ArrNew { ty, .. }
            | Op::ArrLit { ty, .. }
            | Op::EnumNew { ty, .. }
            | Op::Unbox { ty, .. }
            | Op::Box { ty, .. }
            | Op::Holds { ty, .. } => *ty = f(*ty),
            Op::Mov { .. }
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
            | Op::MakeFuture { .. }
            | Op::Await { .. }
            | Op::Panic { .. }
            | Op::Conv { .. }
            | Op::StrCodeAt { .. }
            | Op::LoopHead => {}
            Op::Pad { .. } => {}
        }
    }

    /// Visit every id-bearing operand: `Call.func`, `MakeClosure.func`,
    /// `MakeFuture.func` (`Ref::Fn`); `CallI.slot` (`Ref::Slot`);
    /// `Const.k` (`Ref::Const`).
    pub fn map_refs(&mut self, f: &mut dyn FnMut(Ref<'_>)) {
        match self {
            Op::Call { func, .. } | Op::MakeClosure { func, .. } | Op::MakeFuture { func, .. } => {
                f(Ref::Fn(func))
            }
            Op::CallI { slot, .. } => f(Ref::Slot(slot)),
            Op::Const { k, .. } => f(Ref::Const(k)),
            _ => {}
        }
    }

    /// Visit every `TypeId` operand — rides [`Op::map_type_ids`], so
    /// the table stays the one exhaustive answer.
    pub(crate) fn for_each_type_id(&self, f: &mut impl FnMut(TypeId)) {
        let mut copy = self.clone();
        copy.map_type_ids(&mut |t| {
            f(t);
            t
        });
    }
}

/// One unsettled reference the proof found.
#[derive(Clone, Debug)]
pub struct Unsettled {
    pub kind: &'static str,
    pub site: String,
    pub id: u32,
}

impl Program {
    /// The reference proof: the first type, function, slot, interface or
    /// const index the program carries that names no row/table entry.
    pub fn unsettled_ref(&self) -> Option<Unsettled> {
        let mut found: Option<Unsettled> = None;
        let mut miss = |kind: &'static str, site: &str, id: u32, ok: bool| {
            if found.is_none() && !ok {
                found = Some(Unsettled {
                    kind,
                    site: site.to_string(),
                    id,
                });
            }
        };
        let ntypes = self.types.rows.len() as u32;
        let nfuncs = self.funcs.len() as u32;
        let nifaces = self.ifaces.len() as u32;
        let nslots = self.iface_slots.len() as u32;
        let nconsts = self.consts.len() as u32;
        self.for_each_type_id(&mut |site, id| {
            miss(
                "type",
                &site.to_string(),
                id.as_bits(),
                id.as_bits() < ntypes,
            );
        });
        for d in &self.ifaces {
            for &a in &d.args {
                miss("type", "ifaces", a.as_bits(), a.as_bits() < ntypes);
            }
            for m in &d.methods {
                for &p in &m.params {
                    miss("type", "ifaces", p.as_bits(), p.as_bits() < ntypes);
                }
                miss("type", "ifaces", m.ret.as_bits(), m.ret.as_bits() < ntypes);
            }
        }
        for row in &self.types.rows {
            if let TyKind::IfaceObj { iface_id, .. } = &row.kind {
                miss("iface", "types", *iface_id, *iface_id < nifaces);
            }
        }
        for &(t, i) in &self.type_impls {
            miss("type", "type_impls", t.as_bits(), t.as_bits() < ntypes);
            miss("iface", "type_impls", i, i < nifaces);
        }
        for (i, row) in self.vtables.iter().enumerate() {
            for (slot, ent) in row.iter().enumerate() {
                if let Some(fid) = ent {
                    miss("fn", "vtables", *fid, *fid < nfuncs);
                }
                if slot as u32 >= nslots && ent.is_some() {
                    miss("slot", "vtables", slot as u32, false);
                }
                let _ = i;
            }
        }
        for (i, d) in self.disposal_impls.iter().enumerate() {
            if let Some(fid) = d {
                miss("fn", "disposal_impls", *fid, *fid < nfuncs);
            }
            let _ = i;
        }
        for c in &self.consts {
            if let crate::program::ConstVal::TypeId(t) = c {
                miss("type", "consts", t.as_bits(), t.as_bits() < ntypes);
            }
        }
        for f in &self.funcs {
            match f {
                Func::Rut(f) => {
                    for &t in &f.params {
                        miss("type", "funcs", t.as_bits(), t.as_bits() < ntypes);
                    }
                    miss("type", "funcs", f.ret.as_bits(), f.ret.as_bits() < ntypes);
                    for &t in &f.regs {
                        miss("type", "funcs", t.as_bits(), t.as_bits() < ntypes);
                    }
                    for op in &f.code {
                        let mut copy = op.clone();
                        copy.map_type_ids(&mut |t| {
                            miss("type", "funcs.code", t.as_bits(), t.as_bits() < ntypes);
                            t
                        });
                        copy.map_refs(&mut |r| match r {
                            Ref::Fn(fid) => {
                                miss("fn", "funcs.code", *fid, *fid < nfuncs);
                            }
                            Ref::Slot(slot) => {
                                miss("slot", "funcs.code", *slot, *slot < nslots);
                            }
                            Ref::Const(k) => {
                                miss("const", "funcs.code", *k, *k < nconsts);
                            }
                        });
                    }
                }
                Func::Host(h) => {
                    for &t in &h.params {
                        miss("type", "funcs", t.as_bits(), t.as_bits() < ntypes);
                    }
                    miss("type", "funcs", h.ret.as_bits(), h.ret.as_bits() < ntypes);
                }
            }
        }
        found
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

        fn funcs_walk(funcs: &[Func], visit: &mut impl FnMut(TypeSite, TypeId)) {
            for f in funcs {
                match f {
                    Func::Rut(f) => {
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
                    Func::Host(h) => {
                        for &t in &h.params {
                            visit(TypeSite::Funcs, t);
                        }
                        visit(TypeSite::Funcs, h.ret);
                    }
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
