//! The compile-side label context.

use crate::keyed::{label as type_label, IfaceKey, LabelNames, NodeKey, TypeKey};
use crate::pkg::scope::PkgScope;
use crate::pkg::Compile;
use crate::pkg::CompileInputs;
use rut_ir::types::TypeId;
use rut_ir::Name;

/// The compile-side labels: own scope plus the inputs' transitive data.
pub(crate) struct CompileLabels<'s, 'g> {
    pub(crate) scope: &'g PkgScope<'s>,
    pub(crate) inputs: &'g CompileInputs,
    pub(crate) stored: &'g [(TypeKey, Name)],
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
        Name::new(rut_ir::sym::ERR, "?")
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
        self.stored
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, n)| n.clone())
    }
}

impl Compile<'_> {
    /// The base label of a declared type by its name id, through the one
    /// label law (used by diagnostics that hold only the declaration id).
    pub(crate) fn type_text_of(&self, id: rut_ir::IdentId) -> Option<String> {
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
        let stored = self.types.stored_labels();
        Some(
            type_label(
                &key,
                None,
                &CompileLabels {
                    scope: &self.scope,
                    inputs: &self.inputs,
                    stored: &stored,
                },
            )
            .text
            .to_string(),
        )
    }
}
