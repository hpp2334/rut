//! The label doors (a row's label by id — the label law): one
//! lookup each over the scope's tables and the type rows beside them
//! ([`Types`], passed in — labels join both worlds).

use rut_ir::IdentId;

use super::PkgScope;
use crate::pkg::state::Types;

impl<'a> PkgScope<'a> {
    /// A free fn's label: the declared row, or the imported row that
    /// bound the name (the compiler's own labels, never a reverse read).
    pub(crate) fn fn_label(&self, id: IdentId) -> Option<rut_ir::Name> {
        self.fn_nodes
            .iter()
            .find(|(n, _)| n.id == id)
            .map(|(n, _)| n.clone())
            .or_else(|| {
                self.foreign_generic_fns
                    .values()
                    .find(|g| g.name.id == id)
                    .map(|g| g.name.clone())
            })
            .or_else(|| {
                self.foreign_fns
                    .values()
                    .find(|f| f.name.id == id)
                    .map(|f| f.name.clone())
            })
    }

    /// A declared type's label (the base spelling): the struct/enum
    /// table, the generic template row, or any loaded row naming it.
    pub(crate) fn type_label(&self, id: IdentId, types: &Types) -> Option<rut_ir::Name> {
        self.datas
            .iter()
            .find(|(n, _)| *n == id)
            .map(|(_, d)| d.name.clone())
            .or_else(|| {
                self.enums
                    .iter()
                    .find(|(n, _)| *n == id)
                    .map(|(_, d)| d.name.clone())
            })
            .or_else(|| {
                self.foreign_generics_of()
                    .get(&id)
                    .map(|g| types.table().type_at(g.template).name.clone())
            })
            .or_else(|| {
                types.table().blocks.iter().flatten().find_map(|b| {
                    b.rows
                        .iter()
                        .find(|r| r.name.id == id)
                        .map(|r| r.name.clone())
                })
            })
    }

    /// A method's label on its data type: the declared body member, or
    /// a carried inherent/interface row.
    pub(crate) fn method_label(
        &self,
        types: &Types,
        data: IdentId,
        name: IdentId,
    ) -> Option<rut_ir::Name> {
        self.find_data(data)
            .and_then(|d| {
                d.methods
                    .iter()
                    .find(|(n, _)| n.id == name)
                    .map(|(n, _)| n.clone())
            })
            .or_else(|| {
                types.foreign_inherents().iter().find_map(|ih| {
                    ih.methods
                        .iter()
                        .find(|m| m.name.id == name)
                        .map(|m| m.name.clone())
                })
            })
            .or_else(|| {
                types.ifaces().iter().find_map(|f| {
                    f.methods
                        .iter()
                        .find(|m| m.name.id == name)
                        .map(|m| m.name.clone())
                })
            })
    }

    /// A free fn's display text (its row label).
    pub(crate) fn fn_text(&self, id: IdentId) -> String {
        self.fn_label(id)
            .map(|n| n.text.to_string())
            .unwrap_or_default()
    }

    /// A declared type's display text (its row label).
    pub(crate) fn type_text(&self, id: IdentId, types: &Types) -> String {
        self.type_label(id, types)
            .map(|n| n.text.to_string())
            .unwrap_or_default()
    }

    /// A method's display text (its member row label).
    pub(crate) fn method_text(&self, types: &Types, data: IdentId, name: IdentId) -> String {
        self.method_label(types, data, name)
            .map(|n| n.text.to_string())
            .unwrap_or_default()
    }

    /// Any declared row's label by id, in table order: fn, type, host
    /// thunk, interface, alias, module const, or a method anywhere.
    pub(crate) fn any_label(&self, types: &Types, id: IdentId) -> rut_ir::Name {
        if let Some(n) = self.fn_label(id) {
            return n;
        }
        if let Some(n) = self.type_label(id, types) {
            return n;
        }
        if let Some((_, info)) = self.iface_decls.iter().find(|(n, _)| *n == id) {
            return info.name.clone();
        }
        if let Some(a) = self.aliases.iter().find(|a| a.name.id == id) {
            return a.name.clone();
        }
        if let Some((n, _, _, _)) = self.module_consts.iter().find(|(n, _, _, _)| n.id == id) {
            return n.clone();
        }
        if let Some(f) = types
            .ifaces()
            .iter()
            .find(|f| f.base == id || f.name.id == id)
        {
            return f.name.clone();
        }
        if let Some((_, d)) = self
            .datas
            .iter()
            .find(|(_, d)| d.methods.iter().any(|(m, _)| m.id == id))
        {
            if let Some((m, _)) = d.methods.iter().find(|(m, _)| m.id == id) {
                return m.clone();
            }
        }
        rut_ir::Name::new(id, "")
    }

    /// [`Self::any_label`]'s text.
    pub(crate) fn any_text(&self, types: &Types, id: IdentId) -> String {
        self.any_label(types, id).text.to_string()
    }
}
