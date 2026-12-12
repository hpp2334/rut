use super::cursor::{Dec, Enc};
use crate::program::{ModuleExports, Program, TemplateKind, TemplateRow, TemplateStub};
use crate::sym::{IdentId, Interner};
use crate::types::{TypeId, TypeTable};

/// The templates section (v22) — the encode side of [`decode_templates`]:
/// the window's first fid and END, the index rows, the stubs.
pub(super) fn encode_templates(e: &mut Enc, prog: &Program) {
    // the templates section (v22): the template window's first fid, the
    // window's END (exclusive), then one index row per exported generic
    // decl — the bodies ride `funcs` (every fid in [first, end) is
    // template-derived). The end is WIRE, not implicit: a pack walk
    // that materializes consumer-served instantiations into a decoded
    // dep appends them AFTER the window (they are real ledger
    // instantiations, not window entries), so funcs.len() would
    // overstate the window and the consumer's link would drop the
    // served bodies with it. A program with no templates spells the
    // window as empty regardless of the fields (hand-built programs:
    // the decode-side law is "no templates, no window").
    let first = if prog.templates.is_empty() {
        prog.funcs.len() as u32
    } else {
        prog.template_first_fid
    };
    let end = if prog.templates.is_empty() {
        prog.funcs.len() as u32
    } else {
        prog.template_end_fid
    };
    e.u32(first);
    e.u32(end);
    e.u32(prog.templates.len() as u32);
    for t in &prog.templates {
        match &t.kind {
            TemplateKind::Free { name } => {
                e.u8(0);
                e.u32(name.0);
            }
            TemplateKind::Method { data, name } => {
                e.u8(1);
                e.u32(data.0);
                e.u32(name.0);
            }
        }
        e.tys(&t.param_rows);
        e.u32(t.bounds.len() as u32);
        for b in &t.bounds {
            e.u32(b.0);
        }
        e.u32(t.fid);
    }
    // the window's bound-member stubs: (fid, param placeholder row,
    // member name) — the materialization's resolution table
    e.u32(prog.template_stubs.len() as u32);
    for s in &prog.template_stubs {
        e.u32(s.fid);
        e.u32(s.param);
        e.u32(s.member.0);
    }
}

/// The templates section (v22) — the decode side of the encode's tail:
/// `(first fid, rows, stubs)`.
pub(super) fn decode_templates(
    d: &mut Dec,
    interner: &Interner,
    exports: &ModuleExports,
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
    // law the exports' type ids speak (boot passes, everything else
    // must land inside a carried scope block)
    let ntypes = exports.types.len();
    let ty = |t: TypeId| -> Result<(), String> {
        let scope = crate::scope_of(t);
        if scope == crate::id::BOOT_SCOPE {
            if (t as usize) < TypeTable::boot().types.len() {
                return Ok(());
            }
            return Err(format!("bad template type id {t} (outside the boot table)"));
        }
        match exports.scope_blocks.iter().find(|&&(b, _)| b == scope) {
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
