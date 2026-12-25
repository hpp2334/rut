//! The quick-fix lane — the lightbulb's one answer: the import line
//! that binds the unresolved name under the caret. ONE enumeration feeds
//! it, the auto-import tier asked with the FULL name as the prefix
//! (exact-label rows only — an action binds THE name, not a prefix
//! family), so the quick fix rides the same rows the completion offer
//! does: the direct-dep gate, builtin's `public` gate, the same-package
//! let cut, the one insert position. The classification is the caret's
//! own: `Cursor::Name` asks (its `is_ty` picks the slot), and so does
//! a `::` path's HEAD — the head is an importable name (b15 answers
//! its miss as the type tier's own), its slot Type always: an import
//! row binds a path head only as a type. The tail is a member miss and a
//! middle segment rides a namespace walk whose head may itself be
//! broken — an import fixes neither. Every other shape answers
//! nothing, and a name that resolves through the one walk binds
//! already: nothing to fix.

use std::collections::{HashMap, HashSet};
use std::str::FromStr;

use ls_types::{CodeAction, TextEdit, WorkspaceEdit};

use crate::feature::completion::{auto_import_completions, ImportSlot};
use crate::resolve::cursor::{self, Cursor};
use crate::world::{FileId, World};

/// the quick fixes at `pos`: for the unresolved name under the caret,
/// the import lines that bind it — one CodeAction per exact-label
/// auto-import row. `Cursor::Name` asks (its `is_ty` picks the slot)
/// and a `::` path's HEAD asks (slot Type always — an import row
/// binds a path head only as a type); the tail is a member miss, a
/// middle segment rides a namespace walk whose head may itself be
/// broken, a name that resolves answers nothing, and every other shape
/// answers nothing. `ask_uri` is the request's own spelling of the
/// document — the changes map keys at it (an open doc may have
/// ADOPTED a loader stamp whose origin is a plain rooted path, which
/// no URI can spell; the wire answers what the client asked with).
pub(crate) fn actions(
    w: &World,
    file: FileId,
    pos: u32,
    ask_uri: &str,
    direct_deps: &HashSet<String>,
) -> Vec<CodeAction> {
    let c = cursor::cursor(w, file, pos);
    let head = w.file(file);
    let ast = head.doc.ast();
    // the importable name under the caret: a lone name, or the HEAD of
    // a `::` path (b15's law — the head is a type-position name in the
    // compiler's vocabulary, its miss the type tier's own). The tail
    // is a member miss and a middle segment rides a namespace walk
    // whose head may itself be broken — an import fixes neither.
    let (name, slot) = match &c {
        Cursor::Name { span, is_ty, .. } => {
            let slot = if *is_ty {
                ImportSlot::Type
            } else {
                ImportSlot::Value
            };
            (head.doc.text(*span), slot)
        }
        Cursor::Path { node, at, .. } if *at == 0 => {
            // the head's family is position-independent — an import row
            // binds a path head only as a type
            let sp = cursor::path_seg(ast, *node, 0).span;
            (head.doc.text(sp), ImportSlot::Type)
        }
        // Decl, Import, Member, a path's tail or middle, Selfy,
        // Nothing — an import fixes none of them
        _ => return Vec::new(),
    };
    if name.is_empty() {
        return Vec::new();
    }
    // the name binds already — nothing to fix
    if !crate::resolve::walk::resolve(w, file, &c).is_empty() {
        return Vec::new();
    }
    let rows = auto_import_completions(w, file, ast, head.doc.src(), name, direct_deps, slot);
    // the changes map keys at the asking document — the request's own
    // uri spelling. A spelling that cannot key a wire edit: the honest
    // empty answer.
    let Ok(key) = ls_types::Uri::from_str(ask_uri) else {
        return Vec::new();
    };
    rows.into_iter()
        .filter(|r| r.label == name)
        .map(|row| {
            let edits: Vec<TextEdit> = row
                .additional_text_edits
                .into_iter()
                .map(|(range, new_text)| TextEdit { range, new_text })
                .collect();
            // the title IS the import line the action writes — the row's
            // own insert text with its fresh-line newline trimmed: one
            // source, never a second rendering
            let title = edits
                .first()
                .map(|e| e.new_text.trim_matches('\n').to_string())
                .unwrap_or_default();
            CodeAction {
                title,
                kind: Some("quickfix".into()),
                edit: Some(WorkspaceEdit {
                    changes: Some(HashMap::from([(key.clone(), edits)])),
                    ..Default::default()
                }),
                ..Default::default()
            }
        })
        .collect()
}
