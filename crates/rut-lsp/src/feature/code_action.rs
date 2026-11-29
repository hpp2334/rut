//! The quick-fix lane — the lightbulb's one answer: the use line that
//! binds the unresolved name under the caret. ONE enumeration feeds
//! it, the auto-import tier asked with the FULL name as the prefix
//! (exact-label rows only — an action binds THE name, not a prefix
//! family), so the quick fix rides the same rows the completion offer
//! does: the direct-dep gate, the `pub builtin` gate, the same-package
//! let cut, the one insert position. The classification is the caret's
//! own: `Cursor::Name` alone asks (its `is_ty` picks the slot); every
//! other shape answers nothing — an import fixes none of them — and a
//! name that resolves through the one walk binds already: nothing to
//! fix.

use std::collections::{HashMap, HashSet};
use std::str::FromStr;

use ls_types::{CodeAction, TextEdit, WorkspaceEdit};

use crate::feature::completion::{auto_import_completions, ImportSlot};
use crate::resolve::cursor::{self, Cursor};
use crate::world::{FileId, World};

/// the quick fixes at `pos`: for the unresolved name under the caret,
/// the use lines that bind it — one CodeAction per exact-label
/// auto-import row. `Cursor::Name` alone asks (its `is_ty` picks the
/// slot); a name that resolves answers nothing; every other shape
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
    let Cursor::Name { span, is_ty, .. } = &c else {
        // Decl, Use, Member, a multi-seg Path, Selfy, Nothing — an
        // import fixes none of them
        return Vec::new();
    };
    let head = w.file(file);
    let name = head.doc.text(*span);
    if name.is_empty() {
        return Vec::new();
    }
    // the name binds already — nothing to fix
    if !crate::resolve::walk::resolve(w, file, &c).is_empty() {
        return Vec::new();
    }
    let slot = if *is_ty {
        ImportSlot::Type
    } else {
        ImportSlot::Value
    };
    let rows = auto_import_completions(
        w,
        file,
        head.doc.ast(),
        head.doc.src(),
        name,
        direct_deps,
        slot,
    );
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
            // the title IS the use line the action writes — the row's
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
