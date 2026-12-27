//! The compiled data's read half: one package's `PkgCompiledData`,
//! assembled once at the end of the schedule from the compile's local
//! tables.

use crate::keyed::{
    BodyEntry, DeclEntry, DeclSpec, DispatchRows, ExportRow, HostRowRecord, IfaceBase,
    IfaceDescKeys, IfaceEntry, IfaceKey, IfaceMethodKeys, ModuleRow, ModuleSurface,
    PkgCompiledData, PoolConst, Specialization, Template, TypeEntry, TypeKey,
};
use crate::module_tree::ModuleId;
use crate::pkg::Compile;

impl Compile<'_> {
    pub(crate) fn snapshot(&self) -> PkgCompiledData {
        let pkg = self.scope.pkg();
        let spec = pkg.spec.clone();
        let mut modules = Vec::new();
        let mut surfaces = Vec::new();
        for m in pkg.files.modules() {
            modules.push(ModuleRow {
                module_path: pkg.modules.module_path(m).into(),
            });
            surfaces.push(ModuleSurface {
                module: m,
                exports: Vec::new(),
            });
        }
        for s in &self.surfaces {
            if let Some(slot) = surfaces.get_mut(s.module.0 as usize) {
                *slot = s.clone();
            }
        }
        for exp in &self.bound.exports {
            let Some(slot) = surfaces.get_mut(exp.module.0 as usize) else {
                continue;
            };
            if !slot.exports.iter().any(|e| e.name.id == exp.name.id) {
                slot.exports.push(ExportRow {
                    name: exp.name.clone(),
                    vis: exp.vis,
                    target: exp.target.clone(),
                    gated: exp.gated.clone(),
                });
            }
        }

        let types_rows: Vec<TypeEntry> = self
            .types
            .table()
            .rows
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let id = rut_ir::types::TypeId::from_bits(i as u32);
                let key = self.types.key_of(id);
                let label = matches!(key, TypeKey::CaptureCell { .. } | TypeKey::Derived { .. })
                    .then(|| row.name.clone());
                TypeEntry {
                    key,
                    kind: row.kind.clone(),
                    label,
                }
            })
            .collect();

        let ifaces_rows: Vec<IfaceEntry> = self
            .types
            .ifaces()
            .iter()
            .enumerate()
            .map(|(i, desc)| {
                let key =
                    self.types
                        .iface_key(i as u32)
                        .cloned()
                        .unwrap_or_else(|| IfaceKey::Decl {
                            decl: crate::keyed::NodeKey {
                                pkg: spec.clone(),
                                module: ModuleId(0),
                                node: crate::keyed::NodeId {
                                    kind: rut_ast::NodeKindId::Interface,
                                    idx: i as u32,
                                },
                            },
                            type_args: Vec::new(),
                        });
                let methods = desc
                    .methods
                    .iter()
                    .map(|m| {
                        let takes_self = self
                            .iface_method_takes_self(&key, m.name.id)
                            .unwrap_or(false);
                        IfaceMethodKeys {
                            name: m.name.clone(),
                            takes_self,
                            params: m.params.iter().map(|t| self.types.key_of(*t)).collect(),
                            ret: self.types.key_of(m.ret),
                        }
                    })
                    .collect();
                IfaceEntry {
                    key,
                    desc: IfaceDescKeys {
                        base: IfaceBase::Ident(desc.base.clone()),
                        args: desc.args.iter().map(|t| self.types.key_of(*t)).collect(),
                        generics: desc.generics,
                        methods,
                    },
                }
            })
            .collect();

        let bodies: Vec<BodyEntry> = self.build.bodies().to_vec();
        let consts: Vec<PoolConst> = self.build.consts().to_vec();
        let specializations: Vec<Specialization> = self.build.specializations().to_vec();
        let templates: Vec<Template> = self.build.templates().to_vec();
        let offers = self.build.offers().to_vec();
        let dispatch: DispatchRows = self.build.dispatch().clone();
        let host_rows: Vec<HostRowRecord> = self.hosts.records().cloned().collect();
        let decls: Vec<DeclEntry> = self.build.decls().to_vec();

        PkgCompiledData {
            spec,
            engine_builtin: pkg.engine_builtin,
            modules,
            surfaces,
            decls,
            types: types_rows,
            ifaces: ifaces_rows,
            bodies,
            consts,
            specializations,
            templates,
            offers,
            dispatch,
            host_rows,
        }
    }

    fn iface_method_takes_self(&self, key: &IfaceKey, name: rut_ir::IdentId) -> Option<bool> {
        let IfaceKey::Decl { decl, .. } = key;
        let entry = self
            .build
            .decl(decl)
            .or_else(|| self.inputs.data(&decl.pkg).and_then(|d| d.decl(decl)))?;
        let DeclSpec::Interface { methods, .. } = &entry.kind else {
            return None;
        };
        for mk in methods {
            let m = self.build.decl(mk)?;
            if m.name.id == name {
                if let DeclSpec::Method { takes_self, .. } = &m.kind {
                    return Some(*takes_self);
                }
            }
        }
        None
    }
}
