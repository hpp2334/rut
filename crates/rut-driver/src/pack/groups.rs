//! Where a group's files live: the dir-vs-archive shape the encode
//! loop and the strip arm share. Dir reads go through the packer's own
//! [`Fs`](crate::Fs) seam; the group file readers live in [`dir`]
//! (the packer's FS half — `group_manifest`/`group_file`). Archive
//! reads index the walked archives' entries.

use crate::bundle::bundle_key;
use crate::fs::Fs;
use crate::session::MountedBody;
use std::collections::BTreeMap;

use super::dir::group_read;

/// Collect a package's SOURCE file set — the group shape — under
/// `prefix` (empty for a root, `<pkg>/` for a dep group): its `rut.jsonc`
/// byte-for-byte and its root module (`mod.rut`) when the pkg is flat.
/// A pkg with mounted
/// mod children rides its module rows too (`rut.mods` — the additive
/// envelope section; its root source is the `""` row, so the tree needs
/// no standalone file). A
/// compiled group does not take this shape (its `.rutc` is the linking
/// truth); host pkgs and declared-but-unused pkgs ride the bundle
/// exactly like this. Dir reads go through the seam; same
/// input ⇒ same bytes.
pub(crate) fn collect_source_group(
    dir_key: &str,
    manifest: &crate::bundle::Manifest,
    mods: &BTreeMap<String, crate::mods::ModSource>,
    prefix: &str,
    staged: &BTreeMap<String, Vec<(String, Vec<u8>)>>,
    fs: &dyn Fs,
    out: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), String> {
    let name = crate::bundle::files::MANIFEST_NAME;
    let text = group_read(dir_key, name, staged, fs)?;
    out.push((format!("{prefix}{name}"), text));
    // the body: the rows entry carries the tree when children mount
    // (the root text is the `""` row), so the standalone file is a
    // FLAT pkg's shape. A bodyless pkg (a host group — the surface is
    // the whole pkg) rides its `entry.type` surface instead.
    if !mods.is_empty() {
        // a mod-rooted pkg: the tree rides the rows entry the caller
        // writes beside this file set
    } else {
        // a flat pkg's root module — unless there is none (a host
        // group: the surface IS the whole pkg), which rides its
        // `entry.type` surface at the canonical `mod.d.rut` name
        // (wire 13: the archive is name-free; the directory keeps
        // whatever spelling its grammar allows). Both probes live
        // under the package's `src/` shell.
        if let Ok(body) = group_read(dir_key, "src/mod.rut", staged, fs) {
            let key = bundle_key(&format!("{prefix}mod.rut"))?;
            out.push((key, body));
        } else if let Some(rel) = &manifest.entry.type_path {
            let rel = crate::bundle::src_rel(rel);
            let body = group_read(dir_key, &rel, staged, fs)?;
            let key = bundle_key(&format!("{prefix}mod.d.rut"))?;
            out.push((key, body));
        } else {
            return Err(format!(
                "module at {dir_key} has no entry — the root module is `src/mod.rut`"
            ));
        }
    }
    Ok(())
}

/// The `.rutc`-or-source classifier — the packer's ONE group-kind
/// decision, shared by the strip arm and the encode loop. A source
/// body rides compiled iff the graph linked it; a COMPILED body (an
/// archive-backed module, rebased onto this session's numbering by the
/// mount→compile pipeline) always encodes from `units`; a host body
/// has nothing to compile.
pub(super) fn rides_compiled(
    session: &crate::session::Session,
    spec: &str,
    units: &crate::graph::Units,
) -> bool {
    match session.resolve(spec).map(|m| &m.body) {
        Ok(MountedBody::Source { .. }) => units.linked.contains_key(spec),
        Ok(MountedBody::Compiled(_)) => true,
        _ => false,
    }
}

/// Does the program export generic BODIES — free generic fns or
/// generic-method rows (a generic struct's members)? The
/// templates-must-emit trigger (v22 — the mount seam's anti-doctoring
/// check and the pack's gate both read it): these are the decls whose
/// bodies must ride the binary as template rows. A generic TYPE export
/// alone (a method-less `Pair<A, B>`) carries no bodies — its
/// instantiations are identity rows the link lane mints structurally,
/// no template needed — so it opens a generic surface without entering
/// this predicate. (A plain struct's surface row can carry `local = 0`
/// for an engine-designated member whose body the caller mints — that
/// is not a generic-method marker; the CLASS's genericity is.)
///
/// (v22 role note: the old `has_open_generic_surface` riding trigger
/// retired with the riding law — the binary-only delivery needs the
/// BODY-level predicate, and a generic type export alone passes the
/// seam trivially.)
pub(crate) fn has_generic_bodies(prog: &rut_core::binary::Program) -> bool {
    let s = &prog.surface;
    !s.fn_generics.is_empty()
        || s.inherents.iter().any(|ih| {
            let cname = prog.types.type_at(ih.target).name;
            let struct_generic = s
                .type_exports
                .iter()
                .find(|t| t.name == cname)
                .is_some_and(|t| t.is_generic);
            struct_generic || ih.methods.iter().any(|m| !m.generics.is_empty())
        })
}

/// The LEAF of a (possibly module-qualified) surface name — the
/// reconciliation spelling: the surface's rows qualify module-resident
/// decls (`math::sqrt`), the unit-local ids the checker keys (and the
/// template rows carry) spell the bare leaf.
fn leaf_of(text: &str) -> &str {
    text.rsplit("::").next().unwrap_or(text)
}

/// The templates-must-emit law's SERVING check: a generic-owning
/// program ([`has_generic_bodies`]) passes when every exported generic
/// FN is served — by a template row (the placeholder body) or by its
/// closed-union enumeration's LEDGER rows (the members compile at pack
/// time as ordinary fns with REAL bodies, below the template window —
/// the ledger IS the closed-surface evidence, which is why no wire
/// section spells it) — and any generic METHOD surface by templates
/// (methods never enumerate). The name match reconciles the qualified
/// surface spelling against the checker's bare keys by leaf; a
/// same-leaf collision across two modules could over-serve a row, but
/// the delivery lane never reads this table — a false pass here only
/// weakens the anti-doctoring trip, never correctness.
pub(crate) fn generic_surface_served(prog: &rut_core::binary::Program) -> bool {
    let s = &prog.surface;
    let body_at = |fid: u32| {
        prog.funcs
            .get(fid as usize)
            .map(|f| !f.code.is_empty() || f.host_id.is_some())
            .unwrap_or(false)
    };
    for g in &s.fn_generics {
        let row_leaf = leaf_of(prog.interner.name(g.name));
        let templated = prog.templates.iter().any(|t| {
            matches!(&t.kind,
                rut_core::binary::TemplateKind::Free { name }
                    if leaf_of(prog.interner.name(*name)) == row_leaf)
        });
        let enumerated = prog.inst_fns.iter().any(|r| {
            matches!(&r.kind,
                rut_core::binary::InstFnKind::Free { name, .. }
                    if leaf_of(prog.interner.name(*name)) == row_leaf)
                && body_at(r.fid)
        });
        if !templated && !enumerated {
            return false;
        }
    }
    let methods_generic = s.inherents.iter().any(|ih| {
        let cname = prog.types.type_at(ih.target).name;
        let struct_generic = s
            .type_exports
            .iter()
            .find(|t| t.name == cname)
            .is_some_and(|t| t.is_generic);
        struct_generic || ih.methods.iter().any(|m| !m.generics.is_empty())
    });
    if methods_generic && prog.templates.is_empty() {
        return false;
    }
    true
}
