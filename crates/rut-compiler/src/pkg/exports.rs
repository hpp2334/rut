//! The package's export-surface mint: the own declaration rows, dense
//! in module order. Re-export and namespace rows ride `Bound` and are
//! merged by `Compile::snapshot`.

use rut_ast::Vis;

use crate::keyed::{DeclSpec, ExportRow, ExportTarget, ModuleSurface};
use crate::pkg::Compile;

impl Compile<'_> {
    pub(crate) fn mint_rows(&mut self) {
        let pkg = self.scope.pkg();
        let mut surfaces: Vec<ModuleSurface> = pkg
            .files
            .modules()
            .map(|m| ModuleSurface {
                module: m,
                exports: Vec::new(),
            })
            .collect();
        for entry in self.build.decls() {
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
                    self.scope
                        .capability(entry.key.module)
                        .filter(|_| self.scope.engine_builtin())
                        .map(|k| crate::keyed::CapabilityKey(k.into()))
                }),
            });
        }
        for entry in self.hosts.entries() {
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
            let gated = self
                .build
                .decl(&entry.record.decl)
                .and_then(|d| d.gated.clone());
            surface.exports.push(ExportRow {
                name,
                vis: Vis::Pub,
                target: ExportTarget::Decl(entry.record.decl.clone()),
                gated,
            });
        }
        self.surfaces = surfaces;
    }
}
