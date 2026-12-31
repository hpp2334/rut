//! The label law: one door derives a type row's name from its key.

use std::collections::HashMap;

use crate::vocab::types::TypeId;
use crate::vocab::Name;
use rut_ast::sym;

use super::key::{IfaceKey, NodeKey, TypeKey};

/// The context a label derivation reads: declaration names, boot row
/// labels and the stored labels of local/derived rows. Every lookup is
/// constant-time: the stored-label map is built once per context.
pub(crate) trait LabelNames {
    fn decl_name(&self, key: &NodeKey) -> Name;
    fn boot_label(&self, id: TypeId) -> Name;
    fn stored_label(&self, key: &TypeKey) -> Option<&Name>;

    /// Derive an interface descriptor's label, sharing `memo` across its
    /// type arguments (and their children).
    fn iface_label(&self, key: &IfaceKey, memo: &mut LabelMemo) -> Name;
}

/// The one interface label derivation, over `names` and the shared memo.
pub(crate) fn iface_label(key: &IfaceKey, names: &dyn LabelNames, memo: &mut LabelMemo) -> Name {
    let IfaceKey::Decl { decl, type_args } = key;
    let base = names.decl_name(decl);
    if type_args.is_empty() {
        base
    } else {
        let args: Vec<String> = type_args
            .iter()
            .map(|a| label_with_memo(a, names, memo).text.to_string())
            .collect();
        Name::new(base.id, format!("{}<{}>", base.text, args.join(", ")))
    }
}

/// The memo a label pass carries across rows: every child answer is
/// derived once and reused bottom-up.
pub(crate) type LabelMemo = HashMap<TypeKey, Name>;

pub(crate) fn label(key: &TypeKey, names: &dyn LabelNames, memo: &mut LabelMemo) -> Name {
    // The exhaustive key dispatch the keyed-law gate pins: every
    // `TypeKey` variant is named here and answered by the one memoized
    // derivation below.
    match key {
        TypeKey::Fixed(_) => label_with_memo(key, names, memo),
        TypeKey::Decl { .. } => label_with_memo(key, names, memo),
        TypeKey::GenericParam(_) => label_with_memo(key, names, memo),
        TypeKey::Array(_) => label_with_memo(key, names, memo),
        TypeKey::Opt(_) => label_with_memo(key, names, memo),
        TypeKey::Map(_, _) => label_with_memo(key, names, memo),
        TypeKey::Tuple(_) => label_with_memo(key, names, memo),
        TypeKey::Fn { .. } => label_with_memo(key, names, memo),
        TypeKey::Future(_) => label_with_memo(key, names, memo),
        TypeKey::IfaceObj(_) => label_with_memo(key, names, memo),
        TypeKey::CaptureCell { .. } => label_with_memo(key, names, memo),
        TypeKey::Derived { .. } => label_with_memo(key, names, memo),
        TypeKey::Member { .. } => label_with_memo(key, names, memo),
    }
}

/// Derive `key`'s label using `memo` for already-derived children.
/// `stored_label` is consulted only for the two variants that carry a
/// stored label (`CaptureCell`/`Derived`) — structural nodes never scan
/// the type tables for one.
pub(crate) fn label_with_memo(key: &TypeKey, names: &dyn LabelNames, memo: &mut LabelMemo) -> Name {
    if let Some(n) = memo.get(key) {
        return n.clone();
    }
    let out = match key {
        TypeKey::Fixed(id) => names.boot_label(*id),
        TypeKey::Decl { decl, type_args } => {
            let base = names.decl_name(decl);
            if type_args.is_empty() {
                base
            } else {
                let args: Vec<String> = type_args
                    .iter()
                    .map(|a| label_with_memo(a, names, memo).text.to_string())
                    .collect();
                Name::new(base.id, format!("{}<{}>", base.text, args.join(", ")))
            }
        }
        TypeKey::GenericParam(g) => Name::new(g.param.id, format!("#{}", g.param.text)),
        TypeKey::Array(elem) => Name::new(
            sym::ARRAY,
            format!("Array<{}>", label_with_memo(elem, names, memo).text),
        ),
        TypeKey::Opt(elem) => Name::new(
            sym::OPT,
            format!("?{}", label_with_memo(elem, names, memo).text),
        ),
        TypeKey::Map(k, v) => Name::new(
            sym::MAP,
            format!(
                "map<{}, {}>",
                label_with_memo(k, names, memo).text,
                label_with_memo(v, names, memo).text
            ),
        ),
        TypeKey::Tuple(ts) => Name::new(
            sym::TUPLE,
            format!(
                "({})",
                ts.iter()
                    .map(|t| label_with_memo(t, names, memo).text.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        ),
        TypeKey::Fn { params, ret } => Name::new(
            sym::FN,
            format!(
                "function({}) -> {}",
                params
                    .iter()
                    .map(|t| label_with_memo(t, names, memo).text.to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
                label_with_memo(ret, names, memo).text
            ),
        ),
        TypeKey::Future(elem) => Name::new(
            sym::FUTURE,
            format!("Future<{}>", label_with_memo(elem, names, memo).text),
        ),
        TypeKey::IfaceObj(iface) => Name::new(
            sym::IFACE_OBJ,
            format!("[interface] {}", names.iface_label(iface, memo).text),
        ),
        TypeKey::CaptureCell { .. } | TypeKey::Derived { .. } => {
            let stored = names.stored_label(key);
            stored.cloned().unwrap_or_else(|| Name::new(sym::CELL, "?"))
        }
        TypeKey::Member { receiver, .. } => label_with_memo(receiver, names, memo),
    };
    memo.insert(key.clone(), out.clone());
    out
}
