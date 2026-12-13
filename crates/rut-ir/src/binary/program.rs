use super::cursor::{Dec, Enc};
use super::exports::{decode_exports, encode_exports};
use super::kind::{decode_kind, encode_kind};
use super::op_decode::decode_op;
use super::op_encode::encode_op;
use super::templates::{decode_templates, encode_templates};
use super::version::{MAGIC, VERSION};
use crate::id::ScopeId;
use crate::program::{
    ConstVal, FuncCode, IfaceDesc, IfaceMethod, InstFn, InstFnKind, InstTy, Program,
};
use crate::sym::{IdentId, Interner};
use crate::types::{Block, RutType, TypeId, TypeTable};

// ---- encoding ----

pub fn encode(prog: &Program) -> Vec<u8> {
    let mut e = Enc::default();
    e.bytes(MAGIC);
    e.u32(VERSION);
    e.str(&prog.name);

    // the name table: only the instance-local tail of the interner — the
    // well-known range is implied by the format itself
    let wk = prog.interner.well_known_len() as usize;
    let tail = &prog.interner.names()[wk..];
    e.u32(tail.len() as u32);
    for n in tail {
        e.str(n);
    }

    // types: the scope blocks (the v41 id law) — `u32 nblocks`, then
    // per block `u32 scope; u32 nrows; <rows>`; the boot block is
    // included (scope 0, self-describing). A hole (a scope the table
    // never mounted) encodes as nothing — decode rebuilds the None
    // gaps between mounted scopes.
    let mounted: Vec<(u32, &[RutType])> = prog
        .types
        .blocks
        .iter()
        .enumerate()
        .filter_map(|(s, b)| b.as_ref().map(|b| (s as u32, b.rows.as_slice())))
        .collect();
    e.u32(mounted.len() as u32);
    for (s, rows) in &mounted {
        e.u32(*s);
        e.u32(rows.len() as u32);
        for t in rows.iter() {
            e.u32(t.name.0);
            encode_kind(&mut e, &t.kind);
        }
    }
    // ifaces
    e.u32(prog.ifaces.len() as u32);
    for t in &prog.ifaces {
        e.u32(t.name.0);
        e.u32(t.methods.len() as u32);
        for m in &t.methods {
            e.u32(m.name.0);
            e.tys(&m.params);
            e.u32(m.ret.as_bits());
            e.u8(m.is_async as u8);
        }
    }
    // trait slots
    e.u32(prog.iface_slots.len() as u32);
    for &(t, m) in &prog.iface_slots {
        e.u32(t);
        e.u32(m);
    }
    // declared-conformance pairs (v29): (type, interface instantiation)
    e.u32(prog.type_impls.len() as u32);
    for &(ty, iface) in &prog.type_impls {
        e.u32(ty.as_bits());
        e.u32(iface);
    }
    // vtables: entries as (ty, [(slot, func)]) — the wire keeps the row
    // shape (v15); only the in-memory layout nests by scope (the v41 id
    // law), so a row spells its type id as the packed bits.
    let mut vt_entries: Vec<(u32, Vec<(u32, u32)>)> = Vec::new();
    for (s, per_ty) in prog.vtables.iter().enumerate() {
        for (l, vt) in per_ty.iter().enumerate() {
            if !vt.iter().any(|f| f.is_some()) {
                continue;
            }
            let slots: Vec<(u32, u32)> = vt
                .iter()
                .enumerate()
                .filter_map(|(slot, f)| f.map(|f| (slot as u32, f)))
                .collect();
            vt_entries.push((TypeId::pack(s as ScopeId, l as u32).as_bits(), slots));
        }
    }
    e.u32(vt_entries.len() as u32);
    for (ty, slots) in &vt_entries {
        e.u32(*ty);
        e.u32(slots.len() as u32);
        for (s, f) in slots {
            e.u32(*s);
            e.u32(*f);
        }
    }
    // disposal rows: entries as (ty, func) — the None majority is
    // implied (the decode rebuilds it); the same nested-by-scope law.
    let mut disp_entries: Vec<(u32, u32)> = Vec::new();
    for (s, per_ty) in prog.disposal_impls.iter().enumerate() {
        for (l, f) in per_ty.iter().enumerate() {
            if let Some(f) = f {
                disp_entries.push((TypeId::pack(s as ScopeId, l as u32).as_bits(), *f));
            }
        }
    }
    e.u32(disp_entries.len() as u32);
    for (ty, f) in &disp_entries {
        e.u32(*ty);
        e.u32(*f);
    }
    // consts
    e.u32(prog.consts.len() as u32);
    for c in &prog.consts {
        match c {
            ConstVal::I64(v) => {
                e.u8(0);
                e.i64(*v);
            }
            ConstVal::F64(v) => {
                e.u8(1);
                e.f64(*v);
            }
            ConstVal::Bool(v) => {
                e.u8(2);
                e.u8(*v as u8);
            }
            ConstVal::Str(s) => {
                e.u8(4);
                e.str(s);
            }
            ConstVal::TypeId(t) => {
                e.u8(5);
                e.u32(t.as_bits());
            }
        }
    }
    // funcs
    e.u32(prog.funcs.len() as u32);
    for f in &prog.funcs {
        e.u32(f.name.0);
        e.tys(&f.params);
        e.u32(f.ret.as_bits());
        e.u32(f.n_captures);
        e.tys(&f.regs);
        e.u16s(&f.argv);
        e.u32s(&f.labels);
        e.u32(f.code.len() as u32);
        for op in &f.code {
            encode_op(&mut e, op);
        }
        e.u32(f.spans.len() as u32);
        for (pc, lo) in &f.spans {
            e.u32(*pc);
            e.u32(*lo);
        }
        for (line, col) in &f.pos {
            e.u32(*line);
            e.u32(*col);
        }
        e.u8(f.host_id.is_some() as u8);
        if let Some(h) = f.host_id {
            e.u32(h.0);
        }
    }
    // exports
    e.u32(prog.entry_points.len() as u32);
    for (n, f) in &prog.entry_points {
        e.u32(n.0);
        e.u32(*f);
    }
    // the instantiation ledger (v17): the owner-anchored identity of
    // every instantiation this program compiled — type rows first, then
    // fn identities. Names are interner ids (the tail is serialized
    // above); type ids are this program's packed ids, shared scope
    // semantics with every other table.
    e.u32(prog.inst_types.len() as u32);
    for r in &prog.inst_types {
        e.u32(r.owner.0);
        e.u32(r.decl.0);
        e.tys(&r.args);
        e.u32(r.ty.as_bits());
    }
    e.u32(prog.inst_fns.len() as u32);
    for r in &prog.inst_fns {
        e.u32(r.owner.0);
        e.u32(r.fid);
        match &r.kind {
            InstFnKind::Free {
                name,
                subst,
                origins,
            } => {
                e.u8(0);
                e.u32(name.0);
                e.tys(subst);
                e.tys(origins);
            }
            InstFnKind::Method {
                data,
                name,
                subst,
                origins,
            } => {
                e.u8(1);
                e.u32(data.0);
                e.u32(name.0);
                e.tys(subst);
                e.tys(origins);
            }
            InstFnKind::HostThunk { name } => {
                e.u8(3);
                e.u32(name.0);
            }
        }
    }
    // the exports (v16): the module's export record. Names are ids into
    // the program interner — its instance-local tail is already
    // serialized above, so a decoded record shares the rebuilt table
    // (the compiler mounts a clone of it, `ModuleExports::names`). Decode
    // validates every row against the tables above it.
    encode_exports(&mut e, &prog.exports);
    encode_templates(&mut e, prog);
    e.out
}

pub fn decode(bytes: &[u8]) -> Result<Program, String> {
    let mut d = Dec { b: bytes, pos: 0 };
    let mut magic = [0u8; 4];
    d.bytes(&mut magic)?;
    if &magic != MAGIC {
        return Err("not a rut module binary (bad magic)".into());
    }
    let ver = d.u32()?;
    if ver != VERSION {
        return Err(format!(
            "unsupported module binary version {ver} — this toolchain reads {VERSION} only; re-pack the directory"
        ));
    }
    let name = d.str()?;
    // the name table: rebuild the interner — well-known range implied,
    // tail restored verbatim
    let mut interner = Interner::new();
    let nnames = d.u32()? as usize;
    for _ in 0..nnames {
        interner.intern(&d.str()?);
    }
    let interned = |d: &mut Dec| -> Result<IdentId, String> { Ok(IdentId(d.u32()?)) };
    // types: the scope blocks (the v41 id law) — `u32 nblocks`, per
    // block `u32 scope; u32 nrows; <rows>`. Gaps between mounted scopes
    // rebuild as None holes; a duplicate scope is a malformed table.
    let nblocks = d.u32()? as usize;
    let mut types = TypeTable::default();
    for _ in 0..nblocks {
        let scope = d.u32()?;
        if scope > crate::id::MAX_SCOPE {
            return Err(format!(
                "bad type block (scope {scope} exceeds the scope budget {})",
                crate::id::MAX_SCOPE
            ));
        }
        let nrows = d.u32()? as usize;
        let mut rows = Vec::with_capacity(nrows);
        for _ in 0..nrows {
            let tname = interned(&mut d)?;
            let kind = decode_kind(&mut d)?;
            rows.push(RutType { name: tname, kind });
        }
        let i = scope as usize;
        if types.blocks.len() <= i {
            types.blocks.resize_with(i + 1, || None);
        }
        if types.blocks[i].is_some() {
            return Err(format!("bad type block (scope {scope} appears twice)"));
        }
        types.blocks[i] = Some(Block { rows, seed: false });
    }
    let ntraits = d.u32()? as usize;
    let mut ifaces = Vec::with_capacity(ntraits);
    for _ in 0..ntraits {
        let tname = interned(&mut d)?;
        let nmethods = d.u32()? as usize;
        let mut methods = Vec::with_capacity(nmethods);
        for _ in 0..nmethods {
            let mname = interned(&mut d)?;
            let params = d.tys()?;
            let ret = TypeId::from_bits(d.u32()?);
            let is_async = d.u8()? != 0;
            methods.push(IfaceMethod {
                name: mname,
                params,
                ret,
                is_async,
            });
        }
        ifaces.push(IfaceDesc {
            name: tname,
            methods,
        });
    }
    let nslots = d.u32()? as usize;
    let mut iface_slots = Vec::with_capacity(nslots);
    for _ in 0..nslots {
        let t = d.u32()?;
        let m = d.u32()?;
        iface_slots.push((t, m));
    }
    // declared-conformance pairs (v29)
    let npairs = d.u32()? as usize;
    let mut type_impls = Vec::with_capacity(npairs);
    for _ in 0..npairs {
        let ty = TypeId::from_bits(d.u32()?);
        let iface = d.u32()?;
        type_impls.push((ty, iface));
    }
    let nvt = d.u32()? as usize;
    // per-scope vtables (the v41 id law): scope → type local → slot →
    // func, sized from the blocks just decoded (every mounted row gets
    // a slot row of Nones). A row key naming no mounted block is a
    // malformed table — the same bounds the exports' ids speak, spelled
    // against the program's own blocks.
    let mut vtables: Vec<Vec<Vec<Option<u32>>>> = types
        .blocks
        .iter()
        .map(|b| vec![vec![None; iface_slots.len()]; b.as_ref().map_or(0, |b| b.rows.len())])
        .collect();
    for _ in 0..nvt {
        let t = TypeId::from_bits(d.u32()?);
        let n = d.u32()? as usize;
        let mut vt = vec![None; iface_slots.len()];
        for _ in 0..n {
            let s = d.u32()? as usize;
            let f = d.u32()?;
            let Some(slot) = vt.get_mut(s) else {
                return Err(format!(
                    "bad vtable row: slot {s} outside the iface-slot table"
                ));
            };
            *slot = Some(f);
        }
        let (scope, local) = (t.scope_id() as usize, t.local_id() as usize);
        match types.blocks.get(scope).and_then(|b| b.as_ref()) {
            Some(b) if local < b.rows.len() => vtables[scope][local] = vt,
            Some(_) => {
                return Err(format!(
                    "bad vtable row: type id {t} (outside scope {}'s block)",
                    t.scope_id()
                ))
            }
            None => {
                return Err(format!(
                    "bad vtable row: type id {t} (no carried block for scope {})",
                    t.scope_id()
                ))
            }
        }
    }
    // disposal rows: entries as (ty, func); every unnamed type is None.
    // Same nested law, same block bounds.
    let ndisp = d.u32()? as usize;
    let mut disposal_impls: Vec<Vec<Option<u32>>> = types
        .blocks
        .iter()
        .map(|b| vec![None; b.as_ref().map_or(0, |b| b.rows.len())])
        .collect();
    for _ in 0..ndisp {
        let t = TypeId::from_bits(d.u32()?);
        let f = d.u32()?;
        let (scope, local) = (t.scope_id() as usize, t.local_id() as usize);
        match types.blocks.get(scope).and_then(|b| b.as_ref()) {
            Some(b) if local < b.rows.len() => disposal_impls[scope][local] = Some(f),
            Some(_) => {
                return Err(format!(
                    "bad disposal row: type id {t} (outside scope {}'s block)",
                    t.scope_id()
                ))
            }
            None => {
                return Err(format!(
                    "bad disposal row: type id {t} (no carried block for scope {})",
                    t.scope_id()
                ))
            }
        }
    }
    let nconsts = d.u32()? as usize;
    let mut consts = Vec::with_capacity(nconsts);
    for _ in 0..nconsts {
        consts.push(match d.u8()? {
            0 => ConstVal::I64(d.i64()?),
            1 => ConstVal::F64(d.f64()?),
            2 => ConstVal::Bool(d.u8()? != 0),
            4 => ConstVal::Str(d.str()?),
            5 => ConstVal::TypeId(TypeId::from_bits(d.u32()?)),
            t => return Err(format!("bad const tag {t}")),
        });
    }
    let nfuncs = d.u32()? as usize;
    let mut funcs = Vec::with_capacity(nfuncs);
    for _ in 0..nfuncs {
        let fname = interned(&mut d)?;
        let params = d.tys()?;
        let ret = TypeId::from_bits(d.u32()?);
        let n_captures = d.u32()?;
        let regs = d.tys()?;
        let argv = d.u16s()?;
        let labels = d.u32s()?;
        let ncode = d.u32()? as usize;
        let mut code = Vec::with_capacity(ncode);
        for oi in 0..ncode {
            match decode_op(&mut d) {
                Ok(op) => code.push(op),
                Err(e) => {
                    return Err(format!(
                        "func #{}/{} op {}/{}: {}",
                        funcs.len(),
                        nfuncs,
                        oi,
                        ncode,
                        e
                    ))
                }
            }
        }
        let nspans = d.u32()? as usize;
        let mut spans = Vec::with_capacity(nspans);
        for _ in 0..nspans {
            let pc = d.u32()?;
            let lo = d.u32()?;
            spans.push((pc, lo));
        }
        // `pos` is parallel to `spans` (v8): one (line, col) per span entry
        let mut pos = Vec::with_capacity(nspans);
        for _ in 0..nspans {
            let line = d.u32()?;
            let col = d.u32()?;
            pos.push((line, col));
        }
        let host_id = if d.u8()? != 0 {
            Some(IdentId(d.u32()?))
        } else {
            None
        };
        funcs.push(FuncCode {
            name: fname,
            params,
            ret,
            n_captures,
            regs,
            argv,
            labels,
            code,
            spans,
            pos,
            host_id,
        });
    }
    let nexp = d.u32()? as usize;
    let mut entry_points = Vec::with_capacity(nexp);
    for _ in 0..nexp {
        let n = interned(&mut d)?;
        let f = d.u32()?;
        entry_points.push((n, f));
    }
    // the instantiation ledger (v17): owner-anchored identity rows —
    // names checked against the rebuilt interner; type ids are the
    // program's packed `(scope, local)` ids, validated like every other
    // table's at mount/verify
    let nkey = d.u32()? as usize;
    let mut inst_types = Vec::with_capacity(nkey);
    for _ in 0..nkey {
        let owner = interned(&mut d)?;
        let decl = interned(&mut d)?;
        let args = d.tys()?;
        let ty = TypeId::from_bits(d.u32()?);
        inst_types.push(InstTy {
            owner,
            decl,
            args,
            ty,
        });
    }
    let nfnkey = d.u32()? as usize;
    let mut inst_fns = Vec::with_capacity(nfnkey);
    for _ in 0..nfnkey {
        let owner = interned(&mut d)?;
        let fid = d.u32()?;
        if fid as usize >= funcs.len() {
            return Err(format!("bad instantiation fn row (func {fid})"));
        }
        let kind = match d.u8()? {
            0 => {
                let name = interned(&mut d)?;
                let subst = d.tys()?;
                let origins = d.tys()?;
                InstFnKind::Free {
                    name,
                    subst,
                    origins,
                }
            }
            1 => {
                let data = interned(&mut d)?;
                let name = interned(&mut d)?;
                let subst = d.tys()?;
                let origins = d.tys()?;
                InstFnKind::Method {
                    data,
                    name,
                    subst,
                    origins,
                }
            }
            3 => {
                let name = interned(&mut d)?;
                InstFnKind::HostThunk { name }
            }
            t => return Err(format!("bad instantiation fn kind tag {t}")),
        };
        inst_fns.push(InstFn { owner, kind, fid });
    }
    // the exports (v16): names are checked against the rebuilt interner
    // at read, every id against the tables above — a bad binary never
    // reaches the VM
    let exports = decode_exports(&mut d, &interner, funcs.len(), ifaces.len())?;
    // the templates section (v22): every row validated against the
    // tables the binary carries — names against the rebuilt interner,
    // fids against the func table, parameter indexes against the row's
    // own placeholder list, type ids against the carried scope blocks
    let (template_first_fid, template_end_fid, templates, template_stubs) =
        decode_templates(&mut d, &interner, &exports, funcs.len())?;
    Ok(Program {
        name,
        scope: 0,
        interner,
        exports,
        types,
        ifaces,
        iface_slots,
        type_impls,
        vtables,
        disposal_impls,
        consts,
        funcs,
        entry_points,
        inst_types,
        inst_fns,
        templates,
        template_stubs,
        template_first_fid,
        template_end_fid,
    })
}
