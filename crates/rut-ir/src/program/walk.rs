//! The type-id walk — the claim-is-total law's eyes.
//!
//! [`Program::for_each_type_id`] visits EVERY `TypeId` a program
//! carries inside its rows: the export record's signatures and
//! descriptors, the mounted and carried type rows, the interface
//! descriptors, the declared-conformance pairs, the async registry,
//! the consts, the function bodies' ops, the instantiation ledgers
//! and the template rows. It never yields a table's own row
//! positions — the vtable matrix and the disposal matrix ARE
//! positions — and it never yields anything the program does not
//! store.
//!
//! The walk is the forcing function: the `Program` destructuring
//! names every field (no `..`), `TyKind` and the op table are matched
//! exhaustively with no wildcard, so a field or id-bearing operand
//! added anywhere breaks THIS build until the walk visits it. Its
//! production consumer is the link's tail check (the claim-is-total
//! law: no pair the claim retired survives the link); its test
//! consumer is the completeness pin (`tests/type_sites.rs`).

use crate::ops::Op;
use crate::program::{
    ConstVal, FuncCode, IfaceDesc, InstFnKind, InstTy, ModuleExports, Program, TemplateRow,
    TemplateStub,
};
use crate::types::{RutType, TyKind, TypeId};

/// Where a visited type id lives — the `Program` field path, named at
/// family granularity so a survivor of the link's tail check names
/// the row family that must ride the claim table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TypeSite {
    /// `exports.funcs` — `ExportedFn`'s `params`/`ret`
    ExportsFuncs,
    /// `exports.consts` — the exported constants' `ty`
    ExportsConsts,
    /// `exports.type_blocks` — the carried descriptors' rows
    ExportsTypeBlocks,
    /// `exports.type_exports` — the exported types' `impls` and own
    /// `(scope, local)` pair
    ExportsTypeExports,
    /// `exports.fn_generics` — the generic fns' `args`/`ret`
    ExportsFnGenerics,
    /// `exports.ifaces` — the exported traits' `args` and methods
    ExportsIfaces,
    /// `exports.inherents` — the inherent rows' `target` and methods
    ExportsInherents,
    /// `types` — the mounted blocks' rows
    Types,
    /// `ifaces` — the interface descriptors' `args` and methods
    Ifaces,
    /// `type_impls` — the declared-conformance pairs' type half
    TypeImpls,
    /// `async_rows` — the registry's keys and row ids
    AsyncRows,
    /// `frame_yield_slots` — the pairs' type half
    FrameYieldSlots,
    /// `consts` — `ConstVal::TypeId`
    Consts,
    /// `funcs` — the functions' `params`/`ret`/`regs`
    Funcs,
    /// `funcs.code` — the ops' type-id operands
    FuncsCode,
    /// `inst_types` — the instantiation ledger's `args` and `ty`
    InstTypes,
    /// `inst_fns` — the instantiation fns' `subst`/`origins`
    InstFns,
    /// `templates` — the template rows' `param_rows`
    Templates,
    /// `template_stubs` — the stubs' `param`
    TemplateStubs,
}

impl std::fmt::Display for TypeSite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            TypeSite::ExportsFuncs => "exports.funcs",
            TypeSite::ExportsConsts => "exports.consts",
            TypeSite::ExportsTypeBlocks => "exports.type_blocks",
            TypeSite::ExportsTypeExports => "exports.type_exports",
            TypeSite::ExportsFnGenerics => "exports.fn_generics",
            TypeSite::ExportsIfaces => "exports.ifaces",
            TypeSite::ExportsInherents => "exports.inherents",
            TypeSite::Types => "types",
            TypeSite::Ifaces => "ifaces",
            TypeSite::TypeImpls => "type_impls",
            TypeSite::AsyncRows => "async_rows",
            TypeSite::FrameYieldSlots => "frame_yield_slots",
            TypeSite::Consts => "consts",
            TypeSite::Funcs => "funcs",
            TypeSite::FuncsCode => "funcs.code",
            TypeSite::InstTypes => "inst_types",
            TypeSite::InstFns => "inst_fns",
            TypeSite::Templates => "templates",
            TypeSite::TemplateStubs => "template_stubs",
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
    /// this op carry a type id?" has an answer; the link's rebase and
    /// this walk both ride it.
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
            Op::WeakNew { dst, src, ty } => Op::WeakNew {
                dst,
                src,
                ty: f(ty),
            },
            Op::WeakUpgrade { recv, dst, ty } => Op::WeakUpgrade {
                recv,
                dst,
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
            | Op::TidOf { .. }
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
    /// until the walk visits it. A pre-link `Program` names its
    /// export rows' own pairs through `scope.unwrap_or(self.scope)`;
    /// the linked program spells every row's scope out.
    pub fn for_each_type_id(&self, visit: &mut impl FnMut(TypeSite, TypeId)) {
        let Program {
            name: _,
            scope,
            exports,
            types,
            ifaces,
            iface_slots: _,
            type_impls,
            vtables: _,
            disposal_impls: _,
            async_rows,
            frame_yield_slots,
            consts,
            funcs,
            offers: _,
            inst_types,
            inst_fns,
            templates,
            template_stubs,
            template_first_fid: _,
            template_end_fid: _,
        } = self;

        fn exports_walk(
            ex: &ModuleExports,
            scope: crate::id::ScopeId,
            visit: &mut impl FnMut(TypeSite, TypeId),
        ) {
            for f in &ex.funcs {
                for &t in &f.params {
                    visit(TypeSite::ExportsFuncs, t);
                }
                visit(TypeSite::ExportsFuncs, f.ret);
            }
            for c in &ex.consts {
                visit(TypeSite::ExportsConsts, c.ty);
            }
            for (_, rows) in &ex.type_blocks {
                for row in rows {
                    row.for_each_type_id(&mut |t| visit(TypeSite::ExportsTypeBlocks, t));
                }
            }
            for t in &ex.type_exports {
                // the row's own packed pair names the type it exports
                visit(
                    TypeSite::ExportsTypeExports,
                    TypeId::pack(t.scope.unwrap_or(scope), t.local),
                );
                for &i in &t.impls {
                    visit(TypeSite::ExportsTypeExports, i);
                }
            }
            for g in &ex.fn_generics {
                for &t in &g.args {
                    visit(TypeSite::ExportsFnGenerics, t);
                }
                visit(TypeSite::ExportsFnGenerics, g.ret);
            }
            for t in &ex.ifaces {
                for &a in &t.args {
                    visit(TypeSite::ExportsIfaces, a);
                }
                for meth in &t.methods {
                    for &p in &meth.params {
                        visit(TypeSite::ExportsIfaces, p);
                    }
                    visit(TypeSite::ExportsIfaces, meth.ret);
                }
            }
            for ih in &ex.inherents {
                visit(TypeSite::ExportsInherents, ih.target);
                for meth in &ih.methods {
                    for &p in &meth.params {
                        visit(TypeSite::ExportsInherents, p);
                    }
                    visit(TypeSite::ExportsInherents, meth.ret);
                }
            }
        }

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

        fn inst_walk(
            inst_types: &[InstTy],
            inst_fns: &[crate::program::InstFn],
            visit: &mut impl FnMut(TypeSite, TypeId),
        ) {
            for r in inst_types {
                for &a in &r.args {
                    visit(TypeSite::InstTypes, a);
                }
                visit(TypeSite::InstTypes, r.ty);
            }
            for r in inst_fns {
                let (subst, origins) = match &r.kind {
                    InstFnKind::Free { subst, origins, .. } => (subst, origins),
                    InstFnKind::Method { subst, origins, .. } => (subst, origins),
                    InstFnKind::HostThunk { .. } => continue,
                };
                for &t in subst.iter().chain(origins.iter()) {
                    visit(TypeSite::InstFns, t);
                }
            }
        }

        fn templates_walk(
            templates: &[TemplateRow],
            template_stubs: &[TemplateStub],
            visit: &mut impl FnMut(TypeSite, TypeId),
        ) {
            for t in templates {
                for &p in &t.param_rows {
                    visit(TypeSite::Templates, p);
                }
            }
            for s in template_stubs {
                visit(TypeSite::TemplateStubs, s.param);
            }
        }

        exports_walk(exports, *scope, visit);
        for block in types.blocks.iter().flatten() {
            for row in &block.rows {
                row.for_each_type_id(&mut |t| visit(TypeSite::Types, t));
            }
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
        for &(t, _) in frame_yield_slots {
            visit(TypeSite::FrameYieldSlots, t);
        }
        for c in consts {
            if let ConstVal::TypeId(t) = c {
                visit(TypeSite::Consts, *t);
            }
        }
        funcs_walk(funcs, visit);
        inst_walk(inst_types, inst_fns, visit);
        templates_walk(templates, template_stubs, visit);
    }
}
