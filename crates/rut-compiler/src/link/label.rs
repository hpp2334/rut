//! The Linker's label context: compiled data reads, never source.

use rut_ir::types::TypeId;
use rut_ir::Name;

use crate::graph::ProgramGraph;
use crate::keyed::{label as type_label, IfaceKey, LabelNames, NodeKey, TypeKey};

/// The Linker-side label context: labels derive from the compiled graph.
pub(crate) struct GraphLabels<'a> {
    pub(crate) graph: &'a ProgramGraph<'a>,
}

impl LabelNames for GraphLabels<'_> {
    fn decl_name(&self, key: &NodeKey) -> Name {
        for i in 0..self.graph.node_count() {
            let Some(d) = self.graph.data_at(i) else {
                continue;
            };
            if let Some(entry) = d.decl(key) {
                return entry.name.clone();
            }
        }
        Name::new(rut_ir::sym::ERR, "?")
    }

    fn param_name(&self, owner: &NodeKey, param: rut_ir::IdentId) -> Name {
        for i in 0..self.graph.node_count() {
            let Some(d) = self.graph.data_at(i) else {
                continue;
            };
            if let Some(entry) = d.decl(owner) {
                let generics = match &entry.kind {
                    crate::keyed::DeclSpec::Struct { generics, .. }
                    | crate::keyed::DeclSpec::Enum { generics, .. }
                    | crate::keyed::DeclSpec::Interface { generics, .. }
                    | crate::keyed::DeclSpec::Method { generics, .. }
                    | crate::keyed::DeclSpec::Function { generics, .. } => generics,
                    _ => return Name::new(param, "?"),
                };
                if let Some(n) = generics.iter().find(|n| n.id == param) {
                    return n.clone();
                }
            }
        }
        Name::new(param, "?")
    }

    fn boot_label(&self, id: TypeId) -> Name {
        rut_ir::types::TypeTable::boot().type_at(id).name.clone()
    }

    fn iface_label(&self, key: &IfaceKey) -> Name {
        let IfaceKey::Decl { decl, type_args } = key;
        let base = self.decl_name(decl);
        if type_args.is_empty() {
            base
        } else {
            let args: Vec<String> = type_args
                .iter()
                .map(|a| {
                    type_label(a, self.stored_label(a).as_ref(), self)
                        .text
                        .to_string()
                })
                .collect();
            Name::new(base.id, format!("{}<{}>", base.text, args.join(", ")))
        }
    }

    fn stored_label(&self, key: &TypeKey) -> Option<Name> {
        for i in 0..self.graph.node_count() {
            if let Some(d) = self.graph.data_at(i) {
                if let Some(entry) = d.type_entry(key) {
                    if let Some(label) = &entry.label {
                        return Some(label.clone());
                    }
                }
            }
        }
        None
    }
}
