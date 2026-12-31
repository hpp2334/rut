//! The Linker's label context: compiled data reads, never source.

use std::collections::HashMap;

use crate::vocab::types::TypeId;
use crate::vocab::Name;

use crate::graph::ProgramGraph;
use crate::keyed::{IfaceKey, LabelMemo, LabelNames, NodeKey, TypeKey};

/// The Linker-side label context: labels derive from the compiled graph,
/// through decl and stored-label maps built once per link run (never a
/// per-call package/row scan).
pub(crate) struct GraphLabels<'a> {
    decls: HashMap<&'a NodeKey, &'a Name>,
    stored: HashMap<&'a TypeKey, Option<&'a Name>>,
}

impl<'a> GraphLabels<'a> {
    pub(crate) fn new(graph: &'a ProgramGraph<'a>) -> GraphLabels<'a> {
        let mut decls = HashMap::new();
        let mut stored = HashMap::new();
        for (_, data) in graph.compiled() {
            for entry in &data.decls {
                decls.entry(&entry.key).or_insert(&entry.name);
            }
            for entry in &data.types {
                stored.entry(&entry.key).or_insert(entry.label.as_ref());
            }
        }
        GraphLabels { decls, stored }
    }
}

impl LabelNames for GraphLabels<'_> {
    fn decl_name(&self, key: &NodeKey) -> Name {
        self.decls
            .get(&key)
            .map(|name| (*name).clone())
            .unwrap_or_else(|| Name::new(rut_ast::sym::ERR, "?"))
    }

    fn boot_label(&self, id: TypeId) -> Name {
        crate::vocab::types::TypeTable::boot()
            .type_at(id)
            .name
            .clone()
    }

    fn stored_label(&self, key: &TypeKey) -> Option<&Name> {
        if !matches!(key, TypeKey::CaptureCell { .. } | TypeKey::Derived { .. }) {
            return None;
        }
        self.stored.get(&key).copied().flatten()
    }

    fn iface_label(&self, key: &IfaceKey, memo: &mut LabelMemo) -> Name {
        crate::keyed::label::iface_label(key, self, memo)
    }
}
