//! The compile-side label context.

use crate::graph::CompileInputs;
use crate::keyed::{label as type_label, IfaceKey, LabelNames, NodeKey, TypeKey};
use crate::pkg::scope::PkgScope;
use rut_ir::types::TypeId;
use rut_ir::Name;

/// The compile-side labels: own scope plus the inputs' transitive data.
pub(crate) struct CompileLabels<'s, 'i, 'g> {
    pub(crate) scope: &'g PkgScope<'s>,
    pub(crate) inputs: &'g CompileInputs<'i>,
    pub(crate) stored: &'g [(TypeKey, Name)],
}

impl LabelNames for CompileLabels<'_, '_, '_> {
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

    fn param_name(&self, owner: &NodeKey, param: rut_ir::IdentId) -> Name {
        if let Some(n) = self.scope.param_name_for_key(owner, param) {
            return n;
        }
        if let Some(d) = self.inputs.data(&owner.pkg) {
            if let Some(e) = d.decl(owner) {
                let generics = match &e.kind {
                    crate::keyed::DeclSpec::Struct { generics, .. }
                    | crate::keyed::DeclSpec::Enum { generics, .. }
                    | crate::keyed::DeclSpec::Interface { generics, .. }
                    | crate::keyed::DeclSpec::Method { generics, .. }
                    | crate::keyed::DeclSpec::Function { generics, .. } => generics.as_slice(),
                    _ => &[],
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
        self.stored
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, n)| n.clone())
    }
}

/// The one label door for a type row id in a compile context (K18).
pub(crate) fn ty_name_of(
    scope: &PkgScope<'_>,
    inputs: &CompileInputs<'_>,
    types: &crate::pkg::state::Types,
    ty: TypeId,
) -> String {
    let key = types.key_of(ty);
    let stored = types.stored_labels();
    type_label(
        &key,
        types.stored_label(ty),
        &CompileLabels {
            scope,
            inputs,
            stored: &stored,
        },
    )
    .text
    .into_string()
}

/// The base label of a declared type by its name id, through the one
/// label law (used by diagnostics that hold only the declaration id).
pub(crate) fn type_text_of(
    scope: &PkgScope<'_>,
    inputs: &CompileInputs<'_>,
    build: &crate::pkg::build::Build<'_>,
    types: &crate::pkg::state::Types,
    id: rut_ir::IdentId,
) -> Option<String> {
    let entry = build.decls().iter().find(|d| {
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
    if let Some(ty) = types.lookup_key(&key) {
        return Some(ty_name_of(scope, inputs, types, ty));
    }
    let stored = types.stored_labels();
    Some(
        type_label(
            &key,
            None,
            &CompileLabels {
                scope,
                inputs,
                stored: &stored,
            },
        )
        .text
        .to_string(),
    )
}
