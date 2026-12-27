//! The package's export-surface mint: the own declaration rows, dense
//! in module order. Re-export and namespace rows ride `Bound` and are
//! merged by `data::snapshot`.

use rut_ast::Vis;
use rut_ir::Interner;

use crate::graph::CompileInputs;
use crate::host::HostRows;
use crate::keyed::{DeclSpec, ExportRow, ExportTarget, ModuleSurface};
use crate::module_tree::ModuleId;
use crate::pkg::build::Build;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::Types;
use crate::session::Pkg;

pub(crate) struct MintRows {
    pub(crate) surfaces: Vec<ModuleSurface>,
}

pub(crate) fn mint_rows(
    pkg: &Pkg,
    _names: &mut Interner,
    _inputs: &CompileInputs<'_>,
    scope: &PkgScope<'_>,
    _types: &mut Types,
    build: &mut Build<'_>,
    hosts: &mut HostRows,
) -> MintRows {
    let mut surfaces: Vec<ModuleSurface> = pkg
        .files
        .modules()
        .map(|m| ModuleSurface {
            module: m,
            exports: Vec::new(),
        })
        .collect();
    for entry in build.decls() {
        if matches!(entry.kind, DeclSpec::Method { .. }) {
            continue;
        }
        if matches!(
            entry.kind,
            DeclSpec::Function {
                linkage: rut_ir::program::Linkage::Host,
                ..
            }
        ) {
            continue;
        }
        if entry.vis == Vis::Self_ {
            continue;
        }
        let Some(surface) = surfaces.get_mut(entry.key.module.0 as usize) else {
            continue;
        };
        surface.exports.push(ExportRow {
            name: entry.name.clone(),
            vis: entry.vis,
            target: ExportTarget::Decl(entry.key.clone()),
            gated: entry.gated.clone().or_else(|| {
                scope
                    .capability(entry.key.module)
                    .filter(|_| scope.engine_builtin())
                    .map(|k| crate::keyed::CapabilityKey(k.into()))
            }),
        });
    }
    for entry in hosts.entries() {
        if !entry.row.is_pub {
            continue;
        }
        let Some(surface) = surfaces.get_mut(entry.module.0 as usize) else {
            continue;
        };
        let name = rut_ir::Name::new(entry.leaf, entry.row.name.clone());
        if surface.exports.iter().any(|e| e.name.id == name.id) {
            continue;
        }
        let gated = build.decl(&entry.record.decl).and_then(|d| d.gated.clone());
        surface.exports.push(ExportRow {
            name,
            vis: Vis::Pub,
            target: ExportTarget::Decl(entry.record.decl.clone()),
            gated,
        });
    }
    let _ = ModuleId::ROOT;
    MintRows { surfaces }
}
