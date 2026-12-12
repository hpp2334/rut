//! The surface section's codec — encode, decode, the template decode,
//! and the id-bounds validation.

use super::bytes::{Dec, Enc};
use super::kind::{decode_kind, encode_kind};
use crate::program::IfaceMethod;
use crate::surface::{
    Surface, SurfaceConst, SurfaceFn, SurfaceGenericFn, SurfaceIface, SurfaceInherent,
    SurfaceLinkage, SurfaceMethod, SurfaceType, TemplateKind, TemplateRow, TemplateStub,
    MARKER_DISPOSAL,
};
use crate::sym::{IdentId, Interner};
use crate::types::{RutType, TypeId, TypeTable};

/// The surface section (v16): funcs, consts, the carried
/// type descriptors + scope blocks + type exports, fn generics,
/// trait decls, the inherent-method rows, and the native rows with
/// their ambient bits — in that wire order.
/// A module's rows spell their module path qualified (`math::sqrt`,
/// the host rows' `net::connect` convention); the root's stay bare.
/// v27: a `pub use` re-export is a surface row of the re-exporter — a
/// fn row carries the DECLARING unit's scope tag, and a type or
/// generic-fn row carries the declaring package's owner tag, so a
/// consumer binds the row like any of the exporter's own exports
/// (nothing chases a path across a package boundary).
pub(super) fn encode_surface(e: &mut Enc, s: &Surface) {
    // funcs: the usable name, its signature, the exporter's local fn
    // id, the declaring unit's scope (v27 re-export rows), and the
    // async/host rows (decl/native modules only)
    e.u32(s.funcs.len() as u32);
    for f in &s.funcs {
        e.u32(f.name.0);
        e.tys(&f.params);
        e.u32(f.ret);
        e.u32(f.local);
        // v27: the declaring unit's scope tag
        match f.scope {
            Some(sc) => {
                e.u8(1);
                e.u16(sc);
            }
            None => e.u8(0),
        }
        e.u8(f.is_async as u8);
        match f.host {
            Some(h) => {
                e.u8(1);
                e.u32(h.0);
            }
            None => e.u8(0),
        }
        // v37: the declared type-parameter count (the compiler's own
        // lane — the argv leads with one linked type id per parameter)
        e.u32(f.type_params);
        // v38: the manifest gate's origin bit (a re-export of a gated
        // surface)
        e.u8(f.gated_origin as u8);
        // v39: the linkage byte
        e.u8(f.linkage as u8);
    }
    // consts: raw scalar payloads (`ConstRaw` materializes them)
    e.u32(s.consts.len() as u32);
    for c in &s.consts {
        e.u32(c.name.0);
        e.u32(c.ty);
        e.u64(c.bits);
    }
    // the carried non-boot type descriptors — the same kind encoding
    // as the program's own table
    e.u32(s.types.len() as u32);
    for t in &s.types {
        e.u32(t.name.0);
        encode_kind(e, &t.kind);
    }
    // scope blocks: (scope, local offset inside the descriptors above)
    e.u32(s.scope_blocks.len() as u32);
    for &(scope, off) in &s.scope_blocks {
        e.u16(scope);
        e.u32(off);
    }
    // exported (pub) type names
    e.u32(s.type_exports.len() as u32);
    for t in &s.type_exports {
        e.u32(t.name.0);
        e.u32(t.local);
        e.u8(t.is_generic as u8);
        e.u32(t.params.len() as u32);
        for p in &t.params {
            e.u32(p.0);
        }
        match t.scope {
            Some(sc) => {
                e.u8(1);
                e.u16(sc);
            }
            None => e.u8(0),
        }
        // v27: the declaring package's owner tag (generic re-export rows)
        match t.owner {
            Some(o) => {
                e.u8(1);
                e.u32(o.0);
            }
            None => e.u8(0),
        }
        // v39: the linkage byte (before the impls count)
        e.u8(t.linkage as u8);
        // v29: the head's crossable declared impl rows
        e.u32(t.impls.len() as u32);
        for imp in &t.impls {
            e.u32(*imp);
        }
        // v38: the manifest gate's origin bit (a re-export of a gated
        // surface)
        e.u8(t.gated_origin as u8);
    }
    // exported generic fns: names + placeholder signatures (the bodies
    // ride the request machinery)
    e.u32(s.fn_generics.len() as u32);
    for g in &s.fn_generics {
        e.u32(g.name.0);
        e.u32(g.params.len() as u32);
        for p in &g.params {
            e.u32(p.0);
        }
        e.tys(&g.args);
        e.u32(g.ret);
        // v27: the declaring package's owner tag (re-export rows)
        match g.owner {
            Some(o) => {
                e.u8(1);
                e.u32(o.0);
            }
            None => e.u8(0),
        }
        // v38: the manifest gate's origin bit (a re-export of a gated
        // surface)
        e.u8(g.gated_origin as u8);
    }
    // trait decls: keyed by the exporter's trait-table index
    e.u32(s.ifaces.len() as u32);
    for t in &s.ifaces {
        e.u32(t.local);
        e.u32(t.name.0);
        e.u32(t.generics as u32);
        e.u32(t.methods.len() as u32);
        for m in &t.methods {
            e.u32(m.name.0);
            e.tys(&m.params);
            e.u32(m.ret);
            e.u8(m.is_async as u8);
        }
    }
    // inherent impls (struct methods): one row per struct with methods —
    // the table v16 reserved (length-prefixed, zero rows) so this
    // population rides the same format without a second bump
    e.u32(s.inherents.len() as u32);
    for ih in &s.inherents {
        e.u32(ih.target);
        e.u32(ih.methods.len() as u32);
        for m in &ih.methods {
            e.u32(m.name.0);
            e.tys(&m.params);
            e.u32(m.ret);
            e.u32(m.local);
            // v20: the designated-slot marker rides the row
            e.u8(m.marker);
            e.u32(m.generics.len() as u32);
            for g in &m.generics {
                e.u32(g.0);
            }
        }
    }
}

/// The templates section (v22) — the decode side of the encode's tail:
/// `(first fid, rows, stubs)`.
pub(super) fn decode_templates(
    d: &mut Dec,
    interner: &Interner,
    surface: &Surface,
    funcs_len: usize,
) -> Result<(u32, u32, Vec<TemplateRow>, Vec<TemplateStub>), String> {
    let first = d.u32()?;
    let end = d.u32()?;
    if first as usize > funcs_len {
        return Err(format!(
            "bad template window (first fid {first} outside the func table, which carries {funcs_len})"
        ));
    }
    if end < first || end as usize > funcs_len {
        return Err(format!(
            "bad template window (end {end} outside [first {first}, the func table's {funcs_len}])"
        ));
    }
    let names_len = interner.names().len();
    let name = |id: IdentId| -> Result<IdentId, String> {
        if id.0 as usize >= names_len {
            return Err(format!(
                "bad template name id {} (the name table carries {names_len})",
                id.0
            ));
        }
        Ok(id)
    };
    // placeholder rows live in the exporter's carried blocks — the same
    // law the surface's type ids speak (boot passes, everything else
    // must land inside a carried scope block)
    let ntypes = surface.types.len();
    let ty = |t: TypeId| -> Result<(), String> {
        let scope = crate::scope_of(t);
        if scope == crate::id::BOOT_SCOPE {
            if (t as usize) < TypeTable::boot().types.len() {
                return Ok(());
            }
            return Err(format!("bad template type id {t} (outside the boot table)"));
        }
        match surface.scope_blocks.iter().find(|&&(b, _)| b == scope) {
            Some(&(_, off)) => {
                let dense = off as u64 + crate::local_of(t) as u64;
                if dense < ntypes as u64 {
                    Ok(())
                } else {
                    Err(format!(
                        "bad template type id {t} (outside scope {scope}'s block)"
                    ))
                }
            }
            None => Err(format!(
                "bad template type id {t} (no carried block for scope {scope})"
            )),
        }
    };
    let n = d.u32()? as usize;
    let mut rows = Vec::with_capacity(n);
    for _ in 0..n {
        let kind = match d.u8()? {
            0 => TemplateKind::Free {
                name: name(IdentId(d.u32()?))?,
            },
            1 => {
                let data = name(IdentId(d.u32()?))?;
                let name = name(IdentId(d.u32()?))?;
                TemplateKind::Method { data, name }
            }
            t => return Err(format!("bad template kind tag {t}")),
        };
        let param_rows = d.tys()?;
        for &p in &param_rows {
            ty(p)?;
        }
        let nbounds = d.u32()? as usize;
        let mut bounds = Vec::with_capacity(nbounds);
        for _ in 0..nbounds {
            bounds.push(name(IdentId(d.u32()?))?);
        }
        let fid = d.u32()?;
        if fid as usize >= funcs_len || fid < first {
            return Err(format!(
                "bad template row (fid {fid} outside the template window [{first}, {funcs_len}))"
            ));
        }
        rows.push(TemplateRow {
            kind,
            param_rows,
            bounds,
            fid,
        });
    }
    let nstubs = d.u32()? as usize;
    let mut stubs = Vec::with_capacity(nstubs);
    for _ in 0..nstubs {
        let sfid = d.u32()?;
        if sfid as usize >= funcs_len || sfid < first {
            return Err(format!(
                "bad template stub (fid {sfid} outside the template window [{first}, {funcs_len}))"
            ));
        }
        let param = d.u32()?;
        ty(param)?;
        let member = name(IdentId(d.u32()?))?;
        stubs.push(TemplateStub {
            fid: sfid,
            param,
            member,
        });
    }
    Ok((first, end, rows, stubs))
}

/// The surface section (v16) — the decode side of [`encode_surface`],
/// same wire order. `surface.names` is a clone of the program's rebuilt
/// interner: the compiler mounts a clone of it too (`Surface::names`),
/// so every surface id is an id into the one table.
pub(super) fn decode_surface(
    d: &mut Dec,
    interner: &Interner,
    funcs_len: usize,
    traits_len: usize,
) -> Result<Surface, String> {
    let names_len = interner.names().len();
    // a surface name must be interned in the table the binary carries —
    // `Interner::name` would panic on anything else
    let name = |d: &mut Dec| -> Result<IdentId, String> {
        let id = IdentId(d.u32()?);
        if id.0 as usize >= names_len {
            return Err(format!(
                "bad surface name id {} (the name table carries {names_len})",
                id.0
            ));
        }
        Ok(id)
    };
    let mut s = Surface {
        names: interner.clone(),
        ..Default::default()
    };
    // funcs
    let n = d.u32()? as usize;
    s.funcs = Vec::with_capacity(n);
    for _ in 0..n {
        let fname = name(d)?;
        let params = d.tys()?;
        let ret = d.u32()?;
        let local = d.u32()?;
        let scope = if d.u8()? != 0 { Some(d.u16()?) } else { None };
        let is_async = d.u8()? != 0;
        let host = if d.u8()? != 0 { Some(name(d)?) } else { None };
        let type_params = d.u32()?;
        let gated_origin = d.u8()? != 0;
        let tag = d.u8()?;
        let linkage = SurfaceLinkage::from_tag(tag)
            .ok_or_else(|| format!("bad surface linkage tag {tag}"))?;
        s.funcs.push(SurfaceFn {
            name: fname,
            params,
            ret,
            local,
            scope,
            is_async,
            host,
            type_params,
            gated_origin,
            linkage,
        });
    }
    // consts
    let n = d.u32()? as usize;
    s.consts = Vec::with_capacity(n);
    for _ in 0..n {
        let cname = name(d)?;
        let ty = d.u32()?;
        let bits = d.u64()?;
        s.consts.push(SurfaceConst {
            name: cname,
            ty,
            bits,
        });
    }
    // the carried type descriptors — the program type table's encoding
    let n = d.u32()? as usize;
    s.types = Vec::with_capacity(n);
    for _ in 0..n {
        let tname = name(d)?;
        let kind = decode_kind(d)?;
        s.types.push(RutType { name: tname, kind });
    }
    // scope blocks
    let n = d.u32()? as usize;
    s.scope_blocks = Vec::with_capacity(n);
    for _ in 0..n {
        let scope = d.u16()?;
        let off = d.u32()?;
        s.scope_blocks.push((scope, off));
    }
    // type exports
    let n = d.u32()? as usize;
    s.type_exports = Vec::with_capacity(n);
    for _ in 0..n {
        let tname = name(d)?;
        let local = d.u32()?;
        let is_generic = d.u8()? != 0;
        let nparams = d.u32()? as usize;
        let mut params = Vec::with_capacity(nparams);
        for _ in 0..nparams {
            params.push(name(d)?);
        }
        let scope = if d.u8()? != 0 { Some(d.u16()?) } else { None };
        let owner = if d.u8()? != 0 { Some(name(d)?) } else { None };
        let tag = d.u8()?;
        let linkage = SurfaceLinkage::from_tag(tag)
            .ok_or_else(|| format!("bad surface linkage tag {tag}"))?;
        let nimpls = d.u32()? as usize;
        let mut impls = Vec::with_capacity(nimpls);
        for _ in 0..nimpls {
            impls.push(d.u32()?);
        }
        let gated_origin = d.u8()? != 0;
        s.type_exports.push(SurfaceType {
            name: tname,
            local,
            is_generic,
            params,
            scope,
            owner,
            impls,
            gated_origin,
            linkage,
        });
    }
    // exported generic fns
    let n = d.u32()? as usize;
    s.fn_generics = Vec::with_capacity(n);
    for _ in 0..n {
        let gname = name(d)?;
        let nparams = d.u32()? as usize;
        let mut params = Vec::with_capacity(nparams);
        for _ in 0..nparams {
            params.push(name(d)?);
        }
        let mut args = Vec::new();
        for _ in 0..(d.u32()? as usize) {
            args.push(d.u32()?);
        }
        let ret = d.u32()?;
        let owner = if d.u8()? != 0 { Some(name(d)?) } else { None };
        let gated_origin = d.u8()? != 0;
        s.fn_generics.push(SurfaceGenericFn {
            name: gname,
            params,
            args,
            ret,
            owner,
            gated_origin,
        });
    }
    // trait decls
    let n = d.u32()? as usize;
    s.ifaces = Vec::with_capacity(n);
    for _ in 0..n {
        let local = d.u32()?;
        let tname = name(d)?;
        let generics = d.u32()? as usize;
        let nmethods = d.u32()? as usize;
        let mut methods = Vec::with_capacity(nmethods);
        for _ in 0..nmethods {
            let mname = name(d)?;
            let params = d.tys()?;
            let ret = d.u32()?;
            let is_async = d.u8()? != 0;
            methods.push(IfaceMethod {
                name: mname,
                params,
                ret,
                is_async,
            });
        }
        s.ifaces.push(SurfaceIface {
            local,
            name: tname,
            generics,
            methods,
        });
    }
    // inherent impls (struct methods): one row per struct with methods —
    // v16 reserved the table (zero rows) so this population rides the
    // same format version
    let ninherent = d.u32()? as usize;
    s.inherents = Vec::with_capacity(ninherent);
    for _ in 0..ninherent {
        let target = d.u32()?;
        let nmeths = d.u32()? as usize;
        let mut methods = Vec::with_capacity(nmeths);
        for _ in 0..nmeths {
            let mname = name(d)?;
            let mut params = Vec::new();
            for _ in 0..(d.u32()? as usize) {
                params.push(d.u32()?);
            }
            let ret = d.u32()?;
            let local = d.u32()?;
            // v20: the designated-slot marker — {0, 1} only since v31
            // (codes 2/3 are withdrawn, never re-meaninged; an artifact
            // that forced past the version byte still dies here, the
            // v12 bad-opcode precedent)
            let marker = d.u8()?;
            if marker > MARKER_DISPOSAL {
                return Err(format!(
                    "bad marker code {marker} — the designated-slot set is {{0, 1}}"
                ));
            }
            let mut generics = Vec::new();
            for _ in 0..(d.u32()? as usize) {
                generics.push(name(d)?);
            }
            methods.push(SurfaceMethod {
                name: mname,
                params,
                ret,
                local,
                generics,
                marker,
            });
        }
        s.inherents.push(SurfaceInherent { target, methods });
    }
    validate_surface(&s, TypeTable::boot().types.len(), funcs_len, traits_len)?;
    Ok(s)
}

/// Every id a decoded surface row carries must resolve inside the
/// program the binary carries — a bad binary never reaches the VM (the
/// law the version byte, the opcode guards, and the table bounds
/// already enforce). Names were checked at read; type ids are the
/// exporter's packed `(scope, local)` spellings — boot ids are shared,
/// everything else must land inside a carried scope block; fn refs and
/// trait locals are the exporter's module-local ids. A v27 `pub use`
/// re-export row is the exception: its fn `local` names the DECLARING
/// unit's fn table (the row's `scope` tag names that unit), so only an
/// unscoped row is bounded against this program's own `funcs_len` — the
/// declaring unit's bound is link's (`final_func_base`).
pub(super) fn validate_surface(
    s: &Surface,
    boot: usize,
    funcs_len: usize,
    traits_len: usize,
) -> Result<(), String> {
    let types_len = s.types.len();
    for &(scope, off) in &s.scope_blocks {
        if scope == crate::id::BOOT_SCOPE {
            return Err(format!(
                "bad scope block (scope {scope} is the shared boot table)"
            ));
        }
        if off as usize > types_len {
            return Err(format!(
                "bad scope block (scope {scope}, offset {off} outside the carried types)"
            ));
        }
    }
    let ty = |t: TypeId| -> Result<(), String> {
        let scope = crate::scope_of(t);
        if scope == crate::id::BOOT_SCOPE {
            if (t as usize) < boot {
                return Ok(());
            }
            return Err(format!("bad surface type id {t} (outside the boot table)"));
        }
        match s.scope_blocks.iter().find(|&&(b, _)| b == scope) {
            Some(&(_, off)) => {
                let dense = off as u64 + crate::local_of(t) as u64;
                if dense < types_len as u64 {
                    Ok(())
                } else {
                    Err(format!(
                        "bad surface type id {t} (outside scope {scope}'s block)"
                    ))
                }
            }
            None => Err(format!(
                "bad surface type id {t} (no carried block for scope {scope})"
            )),
        }
    };
    for f in &s.funcs {
        for &p in &f.params {
            ty(p)?;
        }
        ty(f.ret)?;
        // a v27 re-export row's `local` names the DECLARING unit's fn
        // table (its `scope` tag names that unit), not this program's
        // own `funcs_len` — the bound cannot be checked here; LINK owns
        // it (`final_func_base`). An ordinary row (no scope tag) is this
        // program's own fn and stays bounded.
        if f.scope.is_none() && f.local as usize >= funcs_len {
            let fname = s.names.name(f.name);
            return Err(format!(
                "bad surface fn `{fname}` (local {} outside the func table)",
                f.local
            ));
        }
    }
    for c in &s.consts {
        ty(c.ty)?;
    }
    for t in &s.ifaces {
        if t.local as usize >= traits_len {
            let tname = s.names.name(t.name);
            return Err(format!(
                "bad surface interface `{tname}` (local {} outside the iface table)",
                t.local
            ));
        }
        for m in &t.methods {
            for &p in &m.params {
                ty(p)?;
            }
            ty(m.ret)?;
        }
    }
    // a type export's `local` names a row inside the carried type block.
    // The coarse total is the honest bound: the row carries no scope
    // tag, so a per-block bound would need one (the funcs lane's
    // re-export caveat).
    for t in &s.type_exports {
        for &imp in &t.impls {
            ty(imp)?;
        }
        match t.scope {
            // a scoped row names a packed id (the boot-table alias rows
            // spell `Some(BOOT_SCOPE)`, a `pub use` row its declaring unit):
            // validate through the same packed-id door as every other type
            // reference, not against this program's carried block.
            Some(scope) => ty(crate::id::pack(scope, t.local))?,
            None => {
                if t.local as usize >= types_len {
                    let tname = s.names.name(t.name);
                    return Err(format!(
                        "bad surface type export `{tname}` (local {} outside the carried types)",
                        t.local
                    ));
                }
            }
        }
    }
    Ok(())
}
