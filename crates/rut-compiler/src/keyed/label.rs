//! The label law: one door derives a type row's name from its key.

use rut_ir::sym;
use rut_ir::Name;

use super::key::{IfaceKey, TypeKey};
use crate::identity::Spec;

/// The context a label derivation reads: declarations, parameters, boot
/// row labels and the stored labels of local/derived rows.
pub(crate) trait LabelNames {
    fn decl_name(&self, key: &super::key::NodeKey) -> Name;
    fn param_name(&self, owner: &super::key::NodeKey, param: rut_ir::IdentId) -> Name;
    fn boot_label(&self, id: rut_ir::types::TypeId) -> Name;
    fn iface_label(&self, key: &IfaceKey) -> Name;
    fn stored_label(&self, key: &TypeKey) -> Option<Name>;
}

pub(crate) fn label(key: &TypeKey, stored: Option<&Name>, names: &dyn LabelNames) -> Name {
    if let Some(n) = stored {
        return n.clone();
    }
    match key {
        TypeKey::Fixed(id) => names.boot_label(*id),
        TypeKey::Decl { decl, type_args } => {
            let base = names.decl_name(decl);
            if type_args.is_empty() {
                base
            } else {
                let args: Vec<String> = type_args
                    .iter()
                    .map(|a| {
                        label(a, names.stored_label(a).as_ref(), names)
                            .text
                            .to_string()
                    })
                    .collect();
                Name::new(base.id, format!("{}<{}>", base.text, args.join(", ")))
            }
        }
        TypeKey::GenericParam(g) => {
            let p = names.param_name(&g.owner, g.param);
            Name::new(p.id, format!("#{}", p.text))
        }
        TypeKey::Array(elem) => Name::new(
            sym::ARRAY,
            format!(
                "Array<{}>",
                label(elem, names.stored_label(elem).as_ref(), names).text
            ),
        ),
        TypeKey::Opt(elem) => Name::new(
            sym::OPT,
            format!(
                "?{}",
                label(elem, names.stored_label(elem).as_ref(), names).text
            ),
        ),
        TypeKey::Map(k, v) => Name::new(
            sym::MAP,
            format!(
                "map<{}, {}>",
                label(k, names.stored_label(k).as_ref(), names).text,
                label(v, names.stored_label(v).as_ref(), names).text
            ),
        ),
        TypeKey::Tuple(ts) => Name::new(
            sym::TUPLE,
            format!(
                "({})",
                ts.iter()
                    .map(|t| label(t, names.stored_label(t).as_ref(), names)
                        .text
                        .to_string())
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
                    .map(|t| label(t, names.stored_label(t).as_ref(), names)
                        .text
                        .to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
                label(ret, names.stored_label(ret).as_ref(), names).text
            ),
        ),
        TypeKey::Future(elem) => Name::new(
            sym::FUTURE,
            format!(
                "Future<{}>",
                label(elem, names.stored_label(elem).as_ref(), names).text
            ),
        ),
        TypeKey::IfaceObj(iface) => Name::new(
            sym::IFACE_OBJ,
            format!("[interface] {}", names.iface_label(iface).text),
        ),
        TypeKey::CaptureCell { .. } | TypeKey::Derived { .. } => {
            stored.cloned().unwrap_or_else(|| Name::new(sym::CELL, "?"))
        }
        TypeKey::Member { receiver, .. } => {
            label(receiver, names.stored_label(receiver).as_ref(), names)
        }
    }
}

/// The registration string for a host-bound body: package, pure module
/// name segments and the row name plus an optional family suffix.
pub(crate) fn registration_string(
    spec: &Spec,
    module_path: &str,
    row: &str,
    suffix: Option<&str>,
) -> Box<str> {
    let mut s = String::new();
    s.push_str(spec.pkg());
    let name = crate::mods::ModuleEdges::name_of(module_path);
    for seg in name.split('/').filter(|s| !s.is_empty()) {
        s.push_str("::");
        s.push_str(seg);
    }
    s.push_str("::");
    s.push_str(row);
    if let Some(sfx) = suffix {
        s.push_str(sfx);
    }
    s.into()
}
