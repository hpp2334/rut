//! The compile-side label context.

use std::collections::HashMap;

use crate::keyed::{label as type_label, IfaceKey, LabelMemo, LabelNames, NodeKey, TypeKey};
use crate::pkg::scope::PkgScope;
use crate::pkg::Compile;
use crate::pkg::CompileInputs;
use crate::vocab::types::TypeId;
use crate::vocab::Name;

/// The compile-side labels: own scope plus the inputs' transitive data,
/// with the compile's stored-label map (cell/derived rows only).
pub(crate) struct CompileLabels<'s, 'g> {
    pub(crate) scope: &'g PkgScope<'s>,
    pub(crate) inputs: &'g CompileInputs,
    pub(crate) stored: &'g HashMap<TypeKey, Name>,
}

impl LabelNames for CompileLabels<'_, '_> {
    fn decl_name(&self, key: &NodeKey) -> Name {
        if let Some(n) = self.scope.declared_label_for_key(key) {
            return n;
        }
        if let Some(d) = self.inputs.data(&key.pkg) {
            if let Some(e) = d.decl(key) {
                return e.name.clone();
            }
        }
        Name::new(rut_ast::sym::ERR, "?")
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
        self.stored.get(key)
    }

    fn iface_label(&self, key: &IfaceKey, memo: &mut LabelMemo) -> Name {
        crate::keyed::label::iface_label(key, self, memo)
    }
}

impl Compile<'_> {
    /// The base label of a declared type by its name id, through the one
    /// label law (used by diagnostics that hold only the declaration id).
    pub(crate) fn type_text_of(&self, id: rut_ast::IdentId) -> Option<String> {
        let entry = self.build.decls().iter().find(|d| {
            d.name.id == id
                && matches!(
                    d.kind,
                    crate::keyed::DeclSpec::Struct { .. }
                        | crate::keyed::DeclSpec::Enum { .. }
                        | crate::keyed::DeclSpec::Interface { .. }
                        | crate::keyed::DeclSpec::Alias { .. }
                )
        })?;
        let key = TypeKey::Decl {
            decl: entry.key.clone(),
            type_args: Vec::new(),
        };
        if let Some(ty) = self.types.lookup_key(&key) {
            return Some(self.ty_name(ty).text.to_string());
        }
        let labels = CompileLabels {
            scope: &self.scope,
            inputs: &self.inputs,
            stored: self.types.stored_labels(),
        };
        let mut memo = self.types.label_memo();
        Some(type_label(&key, &labels, &mut memo).text.to_string())
    }
}
