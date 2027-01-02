//! The tier outs — the bare/locals/member/import tiers. Enumeration
//! and the gates live in the collection doors (`members`,
//! `bare`, `import_exports`, keyed on the walk's node); each tier here
//! maps the rows it found to the wire items and applies the typed
//! prefix (presentation, at the call site).

use super::rows::{filtered, push_item, BindRow, CompletionOut, Row};
use super::specifier::specifier_candidates;
use super::CompletionKind;
use crate::resolve;
use crate::world::{Binding, FileId, World};

/// The member tier — the enumeration and the gates live in the
/// collection door (`members`, keyed on the walk's node); this
/// maps its view rows to the wire items and applies the typed prefix
/// (presentation, at the call site).
pub(super) fn member_tier_out(
    rows: Vec<crate::resolve::MemberRow>,
    prefix: &str,
) -> Vec<CompletionOut> {
    let mut out: Vec<CompletionOut> = Vec::new();
    for r in rows {
        match r {
            crate::resolve::MemberRow::Field(m) | crate::resolve::MemberRow::Method(m) => {
                push_item(&mut out, CompletionOut::of(&Row::Member(m)));
            }
        }
    }
    filtered(out, prefix)
}

/// The locals tier at a bare position: every fn-local binding visible at
/// `pos`, under the same shadow-correct, scope-exit-correct rule the
/// resolve rides — per NAME the innermost in-scope declaration wins (an
/// inner re-decl replaces the outer inside its scope; past the block the
/// name is gone), and a binding whose own declaring ident holds the
/// cursor stays off (don't offer the name mid-typing at its own
/// declaration). Emitted ahead of the keyword table — the name being
/// typed is most often a binding just declared. The file's own locals
/// record is read internally (`File::locals` — rebuilt per version).
pub(super) fn local_completions(w: &World, file: FileId, pos: u32) -> Vec<CompletionOut> {
    let doc = w.file(file);
    let mut best: Vec<&Binding> = Vec::new();
    for b in doc.locals.rows() {
        if b.name.span.lo > pos || !(b.scope_span.lo <= pos && pos < b.scope_span.hi) {
            continue; // declared later, or its scope ended before the cursor
        }
        if b.name.span.lo <= pos && pos <= b.name.span.hi {
            continue; // the cursor sits in the declaration's own ident
        }
        match best.iter().position(|x| x.name.ident == b.name.ident) {
            Some(i) => {
                if best[i].name.span.lo < b.name.span.lo {
                    best[i] = b; // the inner shadow wins inside its scope
                }
            }
            None => best.push(b),
        }
    }
    let mut out: Vec<CompletionOut> = best
        .into_iter()
        .map(|b| {
            let row = Row::Bind(BindRow {
                b,
                doc,
                ty: resolve::binding_ty(w, file, b),
            });
            CompletionOut::of(&row)
        })
        .collect();
    out.sort_by(|a, b| a.label.cmp(&b.label));
    out
}

/// The bare tier — the keyword table (the grammar's reserved set, one
/// canonical list) ahead of the collection door's visible decls
/// (`bare`: the bare-name gates — own, ambient, imported —
/// live inside). The label filter is the call site's.
pub(super) fn bare_tier_out(w: &World, file: FileId) -> Vec<CompletionOut> {
    let mut out: Vec<CompletionOut> = Vec::new();
    for kw in crate::doc::RESERVED_KW {
        out.push(CompletionOut::of(&Row::Kw(kw)));
    }
    let bare = resolve::bare(w, file);
    for t in bare.types {
        push_item(&mut out, CompletionOut::of(&Row::Ty(t)));
    }
    for f in bare.fns {
        push_item(&mut out, CompletionOut::of(&Row::Fn(f)));
    }
    out.sort_by(|a, b| a.label.cmp(&b.label));
    out
}

// ---- the import tiers ----

/// The specifier tier — the specifier slot's answer: the candidates
/// off the world's stamped records (the own package's `@/` spellings)
/// plus, for a bare prefix, the direct deps and the prelude. The
/// enumeration lives in [`super::specifier`]; this maps the rows to
/// the wire items and applies the typed prefix (presentation, at the
/// call site).
pub(super) fn specifier_tier_out(
    w: &World,
    file: FileId,
    prefix: &str,
    direct_deps: &std::collections::HashSet<String>,
) -> Vec<CompletionOut> {
    let mut out: Vec<CompletionOut> = Vec::new();
    for c in specifier_candidates(w, file, prefix, direct_deps) {
        out.push(CompletionOut::plain(
            c.spec,
            c.detail,
            Vec::new(),
            CompletionKind::Module,
        ));
    }
    filtered(out, prefix)
}

/// The import-clause tier — the enumeration, the walk and the
/// visibility gates live in the collection door (`import_exports`,
/// keyed on the walk's import node); this maps its view rows to the
/// wire items and applies the typed prefix (presentation, at the call
/// site).
pub(super) fn import_tier_out(
    rows: Option<Vec<crate::resolve::ExportRow>>,
    prefix: &str,
) -> Vec<CompletionOut> {
    let Some(rows) = rows else {
        return Vec::new();
    };
    let mut out: Vec<CompletionOut> = Vec::new();
    for r in rows {
        match r {
            crate::resolve::ExportRow::Ty(t) => {
                push_item(&mut out, CompletionOut::of(&Row::Ty(t)));
            }
            crate::resolve::ExportRow::Fn(fv) => {
                push_item(&mut out, CompletionOut::of(&Row::Fn(fv)));
            }
            crate::resolve::ExportRow::Const(l) => {
                push_item(&mut out, CompletionOut::of(&Row::Const(l)));
            }
            // a re-export row: the imported name joined the target's
            // surface. The cap law picks the icon
            // until real resolution (same as the import classifier)
            crate::resolve::ExportRow::ReExport(u) => {
                push_item(
                    &mut out,
                    CompletionOut::plain(
                        u.name().to_string(),
                        format!("re-export of {}::{}", u.spec(), u.imported()),
                        Vec::new(),
                        if crate::doc::is_cap(u.name()) {
                            CompletionKind::Type
                        } else {
                            CompletionKind::Fn
                        },
                    ),
                );
            }
            // a namespace re-export — the surface nests through it
            crate::resolve::ExportRow::Namespace(u) => {
                push_item(
                    &mut out,
                    CompletionOut::plain(
                        u.name().to_string(),
                        format!("namespace {} — {}", u.name(), u.spec()),
                        Vec::new(),
                        CompletionKind::Module,
                    ),
                );
            }
        }
    }
    filtered(out, prefix)
}
