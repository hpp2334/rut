//! The compiled data's read half: one package's `PkgCompiledData`,
//! assembled once at the end of the schedule from the compile's local
//! tables.

use crate::graph::CompileInputs;
use crate::host::HostRows;
use crate::keyed::{
    BodyEntry, DeclEntry, DeclSpec, DispatchRows, ExportRow, HostRowRecord, IfaceBase,
    IfaceDescKeys, IfaceEntry, IfaceKey, IfaceMethodKeys, ModuleRow, ModuleSurface,
    PkgCompiledData, PoolConst, Specialization, Template, TypeEntry, TypeKey,
};
use crate::module_tree::ModuleId;
use crate::pkg::build::Build;
use crate::pkg::state::Types;
use crate::session::Pkg;

pub(crate) struct SnapshotInputs<'p, 'g> {
    pub(crate) inputs: &'g CompileInputs<'p>,
    pub(crate) types: &'g Types,
    pub(crate) build: &'g Build<'p>,
    pub(crate) minted: &'g crate::pkg::exports::MintRows,
    pub(crate) bound: &'g crate::pkg::bind::Bound,
    pub(crate) hosts: &'g HostRows,
}

pub(crate) fn snapshot(pkg: &Pkg, args: SnapshotInputs<'_, '_>) -> PkgCompiledData {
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
    for s in &args.minted.surfaces {
        if let Some(slot) = surfaces.get_mut(s.module.0 as usize) {
            *slot = s.clone();
        }
    }
    for exp in &args.bound.exports {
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

    let types_rows: Vec<TypeEntry> = args
        .types
        .table()
        .rows
        .iter()
        .enumerate()
        .map(|(i, row)| {
            let id = rut_ir::types::TypeId::from_bits(i as u32);
            let key = args.types.key_of(id);
            let label = matches!(key, TypeKey::CaptureCell { .. } | TypeKey::Derived { .. })
                .then(|| row.name.clone());
            TypeEntry {
                key,
                kind: row.kind.clone(),
                label,
            }
        })
        .collect();

    let ifaces_rows: Vec<IfaceEntry> = args
        .types
        .ifaces()
        .iter()
        .enumerate()
        .map(|(i, desc)| {
            let key = args
                .types
                .iface_key(i as u32)
                .cloned()
                .unwrap_or_else(|| IfaceKey::Decl {
                    decl: crate::keyed::NodeKey {
                        pkg: spec.clone(),
                        module: ModuleId::ROOT,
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
                    let takes_self =
                        find_iface_method_takes_self(args.build, args.inputs, &key, m.name.id)
                            .unwrap_or(false);
                    IfaceMethodKeys {
                        name: m.name.clone(),
                        takes_self,
                        is_async: m.is_async,
                        params: m.params.iter().map(|t| args.types.key_of(*t)).collect(),
                        ret: args.types.key_of(m.ret),
                    }
                })
                .collect();
            IfaceEntry {
                key,
                desc: IfaceDescKeys {
                    base: IfaceBase::Ident(desc.base),
                    args: desc.args.iter().map(|t| args.types.key_of(*t)).collect(),
                    generics: desc.generics,
                    methods,
                },
            }
        })
        .collect();

    let bodies: Vec<BodyEntry> = args.build.bodies().to_vec();
    let consts: Vec<PoolConst> = args.build.consts().to_vec();
    let specializations: Vec<Specialization> = args.build.specializations().to_vec();
    let templates: Vec<Template> = args.build.templates().to_vec();
    let offers = args.build.offers().to_vec();
    let dispatch: DispatchRows = args.build.dispatch().clone();
    let host_rows: Vec<HostRowRecord> = args.hosts.records().cloned().collect();
    let decls: Vec<DeclEntry> = args.build.decls().to_vec();

    PkgCompiledData {
        spec,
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

fn find_iface_method_takes_self(
    build: &Build<'_>,
    inputs: &CompileInputs<'_>,
    key: &IfaceKey,
    name: rut_ir::IdentId,
) -> Option<bool> {
    let IfaceKey::Decl { decl, .. } = key;
    let entry = build
        .decl(decl)
        .or_else(|| inputs.data(&decl.pkg).and_then(|d| d.decl(decl)))?;
    let DeclSpec::Interface { methods, .. } = &entry.kind else {
        return None;
    };
    for mk in methods {
        let m = build.decl(mk)?;
        if m.name.id == name {
            if let DeclSpec::Method { takes_self, .. } = &m.kind {
                return Some(*takes_self);
            }
        }
    }
    None
}
