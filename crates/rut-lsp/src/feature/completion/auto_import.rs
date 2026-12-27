//! The auto-import tier — the foreign public names matching the typed
//! prefix, each carrying the `import { Name } from "…";` insert, sorted
//! after every local item. The slot picks the rows: a value position
//! rides every row, a type position only the types.

use std::collections::HashSet;

use ls_types::Range;
use rut_ast::{Ast, ItemRef};

use super::rows::CompletionOut;
use super::CompletionKind;
use crate::doc::LineIndex;
use crate::world::ty::TyForm;
use crate::world::{File, FileId, World};

// ---- the auto-import tier ----

/// the slot the offer rides — the compiler's binding cut
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImportSlot {
    /// a value position: types, fns, and same-package lets
    Value,
    /// a type position: types only — a value never rides a type position
    Type,
}

/// the foreign public names (indexes whose module is named) matching
/// the typed prefix, each carrying the `import { Name } from "…";`
/// insert — `sortText` sorts them after everything already offered. The
/// slot is the compiler's binding cut ([`ImportSlot`]): a value position offers
/// types, fns, and same-package lets; a TYPE position offers types
/// only — a value never rides a type position. This is the ONE
/// enumeration that answers both askings — the completion offer and
/// the quick-fix lane (which calls with the FULL name as the prefix
/// and keeps only exact-label rows). Names the document
/// already imports are NOT re-offered and builtin's `public` gate keeps
/// holding (an import offer for a gated name would complete a name the
/// compile still rejects until the import lands — the gate is the
/// compiler's ambient split, mirrored).
///
/// The insert rides the row's SPECIFIER: a dep row's bare name, an
/// own-package row's `@/` form (`@` for the root) — `import { X }
/// from "@/a/b";`.
///
/// `direct_deps` is the open document's own dep set — its manifest's
/// `deps`/`dev-deps` rows, a state-derived FACT threaded beside the
/// world (never the state itself). The
/// direct-dep gate DERIVES here, at the read, never stamped on the
/// index: the compiler's program check refuses an import of a
/// mounted-but-undeclared package (the D5 diagnostic), so a
/// TRANSITIVE-only dep stays off — its names
/// would complete into a compile the program rejects. The gate speaks
/// only on mounted dep indexes (a named module); plain workspace
/// files never ride this tier.
pub(crate) fn auto_import_completions(
    w: &World,
    file: FileId,
    ast: &Ast,
    src: &str,
    prefix: &str,
    direct_deps: &HashSet<String>,
    slot: ImportSlot,
) -> Vec<CompletionOut> {
    // the gate itself: the builtin package (its files' `package` stamp
    // is the bare pkg name, never the per-file store origin) or a module
    // the document's own manifest names
    let direct = |f: &File| {
        f.stamp.package.as_deref() == Some(rut_driver::BUILTIN_PKG)
            || f.stamp
                .package
                .as_deref()
                .is_some_and(|m| direct_deps.contains(m))
    };
    // the asking file's own package — the let gate's stamp comparison
    // ([`crate::resolve::pkg::same_pkg`], the gate's one home): the
    // lets loop below keeps only the asking file's own package's lets
    let asking = w.file(file).stamp.package.as_deref();
    // the (name, specifier) set the import map spells — an imported
    // name is never re-offered with an insert edit
    let imported: HashSet<(rut_ast::IdentId, String)> =
        crate::resolve::pkg::import_map(w.file(file))
            .into_iter()
            .collect();
    let gated: HashSet<rut_ast::IdentId> = w
        .chain(file)
        .flat_map(|id| w.file(id).pub_gated())
        .collect();
    let insert = import_insert(src, ast);
    let mut out: Vec<CompletionOut> = Vec::new();
    for id in w.chain(file).skip(1) {
        let f = w.file(id);
        let Some(m) = &f.stamp.package else { continue };
        if !direct(f) {
            continue; // a transitive-only dep — an import of it is the D5 error
        }
        let m = m.as_str();
        // the row's specifier: an own-package row spells the `@/`
        // form from its module name (`@` for the root), a dep row its
        // bare name
        let spec = if f.stamp.package.as_deref() == asking && m != rut_driver::BUILTIN_PKG {
            match f.stamp.module_name.as_deref() {
                Some("") => "@".to_string(),
                Some(k) => format!("@/{k}"),
                None => "@".to_string(),
            }
        } else {
            m.to_string()
        };
        let mut foreign =
            |name: rut_ast::IdentId, spelling: &str, doc: &[String], kind: CompletionKind| {
                if imported.contains(&(name, spec.clone())) {
                    return; // already imported — never re-offered
                }
                if gated.contains(&name) {
                    return; // the ambient split keeps holding
                }
                if !prefix.is_empty() && !spelling.starts_with(prefix) {
                    return;
                }
                // a fresh line either way: after an import the newline
                // leads, at the body top it trails — `rut fmt` owns any
                // tidying
                let text = if insert.1 {
                    format!("\nimport {{ {spelling} }} from \"{spec}\";")
                } else {
                    format!("import {{ {spelling} }} from \"{spec}\";\n")
                };
                out.push(CompletionOut {
                    label: spelling.to_string(),
                    detail: format!("{spec} — import"),
                    doc: doc.to_vec(),
                    kind,
                    sort_text: Some(format!("~{spelling}")),
                    additional_text_edits: vec![(insert.0, text)],
                });
            };
        for t in f.types() {
            if !t.is_pub() {
                continue;
            }
            let doc = t.doc_lines();
            foreign(
                t.ident(),
                t.name(),
                &doc,
                match t.form() {
                    TyForm::Interface => CompletionKind::Interface,
                    _ => CompletionKind::Type,
                },
            );
        }
        for fv in f.fns() {
            if slot == ImportSlot::Type {
                continue; // a type position: values never ride it
            }
            if fv.owner().is_some() {
                continue;
            }
            let doc = fv.doc_lines();
            foreign(fv.ident(), fv.name(), &doc, CompletionKind::Fn);
        }
        for l in f.consts() {
            if slot == ImportSlot::Type {
                continue; // a type position: values never ride it
            }
            // the compiler's own law: a module const crosses no package
            // surface (`program.rs`) — a foreign let is no import
            // offer (the gate's one home is `pkg::same_pkg`; a host
            // surface carries no consts — the lane died with
            // calc_host)
            if !crate::resolve::pkg::same_pkg(asking, f) {
                continue;
            }
            let doc = l.doc_lines();
            foreign(l.ident(), l.name(), &doc, CompletionKind::Const);
        }
    }
    // label dedup across packages: the first package (chain order)
    // wins, so one name offers one import
    let mut seen: HashSet<String> = HashSet::new();
    out.retain(|c| seen.insert(c.label.clone()));
    out.sort_by(|a, b| a.label.cmp(&b.label));
    out
}

/// the bare-position prefix: the partial ident the cursor sits in
/// (`Ve⏐` → `Ve`), else empty
fn import_insert(src: &str, ast: &Ast) -> (Range, bool) {
    let lines = LineIndex::new(src);
    let after_use = leading_import_end(ast);
    let (offset, newline_first) = match after_use {
        Some(off) => (off, true),
        None => (body_start(src), false),
    };
    let (line, ch) = lines.position(src, offset);
    (
        Range {
            start: ls_types::Position {
                line,
                character: ch,
            },
            end: ls_types::Position {
                line,
                character: ch,
            },
        },
        newline_first,
    )
}

/// the source end of the last import in the leading import run —
/// `None` when the module opens with anything else. An import item's
/// span is EXACT (the own-terminator law): it ends at the statement's
/// own `;`
fn leading_import_end(ast: &Ast) -> Option<u32> {
    let mut last: Option<u32> = None;
    for item in ast.root().items(ast) {
        if let ItemRef::Import(h) = item {
            last = Some(h.span(ast).hi);
        } else {
            break; // the run ends at the first item that isn't an import
        }
    }
    last
}

/// the byte offset where the file body starts: past the leading blank
/// and `//` comment lines (a file of only comments → the end)
fn body_start(src: &str) -> u32 {
    let mut off = 0usize;
    for line in src.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") {
            off += line.len();
        } else {
            break;
        }
    }
    off as u32
}
