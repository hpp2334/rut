//! Dependency binding: binds surfaces, declarations, types and bodies
//! from already-compiled dependency data into this package's local
//! tables. The binder never reads another package's source or scope.

use crate::pkg::Compile;
use crate::vocab::types::TypeId;
use crate::vocab::Linkage;
use crate::vocab::Name;
use rut_ast::IdentId;
use rut_ast::Vis;

use crate::filed::InFile;
use crate::keyed::{
    BodyKey, DeclEntry, DeclSpec, ExportTarget, GenericParamKey, IfaceKey, ModuleRef, NodeKey,
    TypeKey,
};
use crate::module_tree::ModuleId;
use crate::pkg::scope::GenMethodRow;
use crate::pkg::scope::{DepMod, ForeignFn, ForeignGeneric, ForeignGenericFn, Site};
use crate::pkg::state::TcResult;
use crate::pkg::{ImportLeaf, ImportTarget};
use crate::session::files::ModuleFileSpan;

/// One bound export edge of the current package (re-export/namespace).
#[derive(Clone, Debug)]
pub(crate) struct BoundExport {
    pub(crate) module: ModuleId,
    pub(crate) name: Name,
    pub(crate) vis: Vis,
    pub(crate) target: ExportTarget,
    pub(crate) gated: Option<crate::keyed::CapabilityKey>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Bound {
    pub(crate) exports: Vec<BoundExport>,
    pub(crate) sites: std::collections::HashSet<(ModuleId, IdentId)>,
}

struct FnTarget<'a> {
    entry: &'a DeclEntry,
    name: &'a Name,
}

struct TypeTarget<'a> {
    entry: &'a DeclEntry,
    ty: TypeId,
}

struct StructTarget<'a> {
    entry: &'a DeclEntry,
    site: Site,
    target_name: IdentId,
}

struct NamedTarget<'a> {
    leaf: &'a ImportLeaf,
    file: ModuleId,
    target_name: IdentId,
    leaf_text: &'a str,
    entry: &'a DeclEntry,
    row: Option<&'a crate::keyed::ExportRow>,
}

struct DepModTarget<'a> {
    data: &'a crate::keyed::PkgCompiledData,
    module: ModuleId,
    depth: u32,
}

struct DepModBind<'a> {
    data: &'a crate::keyed::PkgCompiledData,
    module: ModuleId,
    target_name: IdentId,
    leaf_text: &'a str,
    leaf: &'a ImportLeaf,
    file: ModuleId,
    gated: Option<crate::keyed::CapabilityKey>,
}

fn cap_static(key: &crate::keyed::CapabilityKey) -> &'static str {
    crate::manifest::Builtin::ALL_KEYS
        .iter()
        .copied()
        .find(|k| *k == &*key.0)
        .expect("a capability key is one of the manifest's keys")
}

fn path_segments(data: &crate::keyed::PkgCompiledData, module: ModuleId) -> Vec<Box<str>> {
    let name = crate::mods::ModuleEdges::name_of(data.module_path(module));
    name.split('/')
        .filter(|s| !s.is_empty())
        .map(Box::from)
        .collect()
}

fn generic_key(entry: &DeclEntry, generics: &[Name]) -> TypeKey {
    TypeKey::Decl {
        decl: entry.key.clone(),
        type_args: generics
            .iter()
            .map(|g| {
                TypeKey::GenericParam(GenericParamKey {
                    owner: entry.key.clone(),
                    param: g.clone(),
                })
            })
            .collect(),
    }
}

fn iface_key_for(entry: &DeclEntry, generics: &[Name]) -> IfaceKey {
    IfaceKey::Decl {
        decl: entry.key.clone(),
        type_args: if generics.is_empty() {
            Vec::new()
        } else {
            generics
                .iter()
                .map(|g| {
                    TypeKey::GenericParam(GenericParamKey {
                        owner: entry.key.clone(),
                        param: g.clone(),
                    })
                })
                .collect()
        },
    }
}

fn body_key(decl: &NodeKey) -> BodyKey {
    BodyKey::Node {
        node: decl.clone(),
        type_args: Vec::new(),
    }
}

impl Compile<'_> {
    fn bind_placed_structs(&mut self) {
        // Every foreign struct a bound signature or field placed gets its
        // inherent surface (and crossed conformance) laid here, not only
        // the structs the package spelled by name. A method's return type
        // may place a new foreign struct, so repeat until no fresh row
        // appears (the surface is one transitive closure).
        let mut done: Vec<TypeId> = Vec::new();
        loop {
            let mut foreign_structs: Vec<(TypeId, NodeKey)> = self
                .types
                .key_rows()
                .filter_map(|(ty, key)| match key {
                    TypeKey::Decl { decl, .. }
                        if decl.pkg != *self.scope.own_spec() && !done.contains(&ty) =>
                    {
                        Some((ty, decl.clone()))
                    }
                    _ => None,
                })
                .collect();
            foreign_structs.sort_by_key(|(ty, decl)| {
                (
                    ty.as_bits(),
                    decl.pkg.to_string(),
                    decl.module.0,
                    decl.node.idx,
                )
            });
            foreign_structs.dedup_by(|a, b| a.0 == b.0);
            if foreign_structs.is_empty() {
                break;
            }
            for (ty, decl) in foreign_structs {
                if done.contains(&ty) {
                    continue;
                }
                done.push(ty);
                let Some(entry) = self
                    .inputs
                    .data(&decl.pkg)
                    .and_then(|data| data.decl(&decl))
                    .cloned()
                else {
                    continue;
                };
                if !matches!(&entry.kind, DeclSpec::Struct { .. }) {
                    continue;
                }
                self.scope
                    .record_foreign_origin(entry.name.id, entry.key.pkg.clone());
                self.scope
                    .record_decl_owner(entry.name.id, entry.key.pkg.clone());
                let _ = self.bind_impls(TypeTarget { entry: &entry, ty }, None);
                let _ = self.bind_struct_members(TypeTarget { entry: &entry, ty });
            }
        }
    }

    /// Bind every imported dependency surface/declaration/type/body into
    /// this package's local tables, and record the bound-leaf ledger.
    pub(crate) fn bind_deps(&mut self) -> TcResult<()> {
        self.bound = Bound::default();
        let mut refused = false;
        for (prim, n, i) in crate::vocab::primitives::prim_methods() {
            self.scope.add_builtin_impl(n, prim, i);
        }
        let leaves: Vec<ImportLeaf> = self.inputs.imports.source_leaves().cloned().collect();
        for leaf in &leaves {
            let ImportTarget::Dep {
                pkg,
                module,
                decl,
                namespace,
                alias,
            } = &leaf.target
            else {
                // own-package re-export rows become surfaces
                if leaf.is_reexport(self.scope.files()) {
                    match &leaf.target {
                        ImportTarget::Own {
                            target,
                            decl: d,
                            alias,
                        } => {
                            let name = leaf.name(self.scope.files());
                            let vis = leaf.node.get(self.scope.files()).vis();
                            if let Some(node_id) = d {
                                let key = NodeKey {
                                    pkg: self.scope.own_spec().clone(),
                                    module: *target,
                                    node: *node_id,
                                };
                                self.bound.exports.push(BoundExport {
                                    module: leaf.file,
                                    name: Name::new(
                                        *alias,
                                        self.scope
                                            .files()
                                            .text(InFile::new(leaf.file, name.span))
                                            .to_string(),
                                    ),
                                    vis,
                                    target: ExportTarget::Decl(key),
                                    gated: self
                                        .scope
                                        .capability(*target)
                                        .map(|k| crate::keyed::CapabilityKey(k.into())),
                                });
                            }
                        }
                        ImportTarget::OwnNamespace { target, alias } => {
                            let name = leaf.name(self.scope.files());
                            let vis = leaf.node.get(self.scope.files()).vis();
                            self.bound.exports.push(BoundExport {
                                module: leaf.file,
                                name: Name::new(
                                    *alias,
                                    self.scope
                                        .files()
                                        .text(InFile::new(leaf.file, name.span))
                                        .to_string(),
                                ),
                                vis,
                                target: ExportTarget::Namespace(ModuleRef {
                                    pkg: self.scope.own_spec().clone(),
                                    module: *target,
                                }),
                                gated: self
                                    .scope
                                    .capability(*target)
                                    .map(|k| crate::keyed::CapabilityKey(k.into())),
                            });
                        }
                        ImportTarget::Dep { .. } => {}
                    }
                }
                continue;
            };
            let Some(data) = self
                .inputs
                .deps
                .iter()
                .chain(self.inputs.closure.iter())
                .find(|d| &d.pkg == pkg)
                .map(|d| d.data.clone())
            else {
                continue;
            };
            let file = leaf.file;
            let leaf_name = leaf.name(self.scope.files());
            let leaf_text = self
                .scope
                .files()
                .text(crate::filed::InFile::new(file, leaf_name.span))
                .to_string();
            let target_name = *alias;
            if *namespace {
                if let Some(g) = &leaf.gated {
                    if !self.scope.pkg_declares(&g.0) {
                        self.build.err(leaf.span, crate::pkg::scope::gate_msg(&g.0));
                        refused = true;
                        continue;
                    }
                }
                self.bind_dep_mod(DepModBind {
                    data: &data,
                    module: *module,
                    target_name,
                    leaf_text: &leaf_text,
                    leaf,
                    file,
                    gated: leaf.gated.clone(),
                })?;
                continue;
            }
            let Some(node_id) = decl else {
                continue;
            };
            let key = NodeKey {
                pkg: pkg.clone(),
                module: *module,
                node: *node_id,
            };
            let Some(entry) = data.decl(&key).cloned() else {
                continue;
            };
            let module_ref = crate::keyed::ModuleRef {
                pkg: pkg.clone(),
                module: *module,
            };
            let row = self
                .inputs
                .resolve_export(&module_ref, entry.name.id)
                .filter(|e| e.target == ExportTarget::Decl(key.clone()))
                .cloned()
                .or_else(|| {
                    self.inputs
                        .surface(&module_ref)?
                        .iter()
                        .find(|e| e.target == ExportTarget::Decl(key.clone()))
                        .cloned()
                });
            if let Some(r) = &row {
                if r.vis != Vis::Pub {
                    continue;
                }
                if let Some(gated) = &r.gated {
                    if !self.scope.pkg_declares(&gated.0) {
                        self.build
                            .err(leaf.span, crate::pkg::scope::gate_msg(&gated.0));
                        refused = true;
                        continue;
                    }
                }
            }
            // Generic templates can be referenced transitively without a
            // direct name binding; register every exported generic struct
            // below in a second pass.
            self.bind_named_decl(NamedTarget {
                leaf,
                file,
                target_name,
                leaf_text: &leaf_text,
                entry: &entry,
                row: row.as_ref(),
            })?;
        }
        // Generic struct templates cross implicitly through signatures.
        let dep_work: Vec<(crate::session::DepKind, Vec<DeclEntry>, Vec<IdentId>)> = self
        .inputs
        .deps
        .iter()
        .chain(self.inputs.closure.iter())
        .map(|d| {
            let data = &d.data;
            let mut entries: Vec<DeclEntry> = Vec::new();
            for s in &data.surfaces {
                for e in &s.exports {
                    if let ExportTarget::Decl(k) = &e.target {
                        if let Some(entry) = data.decl(k) {
                            if matches!(&entry.kind, DeclSpec::Struct { generics, .. } if !generics.is_empty())
                                && !entries.iter().any(|x| x.key == *k)
                            {
                                entries.push(entry.clone());
                            }
                        }
                    }
                }
            }
            let mut pubs: Vec<IdentId> = Vec::new();
            if d.kind == crate::session::DepKind::Prelude {
                for row in data.surface(ModuleId(0)) {
                    if row.vis == Vis::Pub {
                        pubs.push(row.name.id);
                    }
                }
            }
            (d.kind, entries, pubs)
        })
        .collect();
        for (kind, entries, pubs) in dep_work {
            for entry in entries {
                let DeclSpec::Struct { generics, .. } = &entry.kind else {
                    continue;
                };
                // The prelude's intrinsic generic templates (e.g. `Weak`,
                // `Future`) bind only through an explicit `import` (the
                // import-gated ambient law); the closure scan below brings
                // ordinary source generics across implicitly. Registering
                // a prelude intrinsic generic here would shadow a user
                // struct with the same spelling.
                if kind == crate::session::DepKind::Prelude
                    && matches!(
                        &entry.kind,
                        DeclSpec::Struct {
                            linkage: Linkage::Intrinsic,
                            ..
                        }
                    )
                {
                    continue;
                }
                let key = generic_key(&entry, generics);
                let Ok(tpl) = self.place_dep_key(&key) else {
                    continue;
                };
                if match &entry.kind {
                    DeclSpec::Struct { linkage, .. } => *linkage == Linkage::Intrinsic,
                    _ => false,
                } {
                    self.types.record_intrinsic(tpl);
                }
                let ident = entry.name.id;
                if !self.scope.foreign_generics_of().contains_key(&ident) {
                    self.scope.record_foreign_generic(
                        ident,
                        entry.key.pkg.clone(),
                        generics.clone(),
                        tpl,
                        entry.key.clone(),
                    );
                    self.scope.record_foreign_template(ident, tpl);
                    self.scope
                        .record_foreign_generic_impl_params(ident, generics.clone());
                    self.scope.record_decl_owner(ident, entry.key.pkg.clone());
                    let _ = self.bind_impls(
                        TypeTarget {
                            entry: &entry,
                            ty: tpl,
                        },
                        Some(ident),
                    );
                    let _ = self.bind_struct_members(TypeTarget {
                        entry: &entry,
                        ty: tpl,
                    });
                }
            }
            // prelude names for the hint set
            for ident in pubs {
                self.scope.record_pub_prelude(ident);
            }
        }
        if refused {
            return Err(());
        }
        self.bind_placed_structs();
        Ok(())
    }

    fn bind_dep_mod(&mut self, target: DepModBind<'_>) -> TcResult<()> {
        let DepModBind {
            data,
            module,
            target_name,
            leaf_text,
            leaf,
            file,
            gated,
        } = target;
        let tree = self.build_dep_mod(DepModTarget {
            data,
            module,
            depth: 0,
        })?;
        if let Some(key) = tree.gated {
            self.build.err(leaf.span, crate::pkg::scope::gate_msg(key));
            return Err(());
        }
        self.scope
            .record_foreign_mod(Site::Module(file), target_name, tree);
        self.bound.sites.insert((file, target_name));
        self.scope
            .record_foreign_origin(target_name, data.spec.clone());
        if leaf.is_reexport(self.scope.files()) {
            let vis = leaf.node.get(self.scope.files()).vis();
            if vis != Vis::Self_ {
                self.bound.exports.push(BoundExport {
                    module: file,
                    name: Name::new(target_name, leaf_text),
                    vis,
                    target: ExportTarget::Namespace(ModuleRef {
                        pkg: data.spec.clone(),
                        module,
                    }),
                    gated,
                });
            }
        }
        Ok(())
    }

    fn build_dep_mod(&mut self, target: DepModTarget<'_>) -> TcResult<DepMod> {
        let DepModTarget {
            data,
            module,
            depth,
        } = target;
        let mut tree = DepMod {
            module_path: Some(data.module_path(module).into()),
            ..DepMod::default()
        };
        if depth > 32 {
            return Ok(tree);
        }
        let module_ref = crate::keyed::ModuleRef {
            pkg: data.spec.clone(),
            module,
        };
        let rows = self.inputs.surface(&module_ref).unwrap_or(&[]).to_vec();
        let mut surface_gate: Option<crate::keyed::CapabilityKey> = None;
        for row in rows {
            if row.vis != Vis::Pub {
                continue;
            }
            if let Some(g) = &row.gated {
                if !self.scope.pkg_declares(&g.0) {
                    if matches!(&row.target, ExportTarget::Namespace(_)) {
                        tree.children.insert(
                            row.name.id,
                            DepMod {
                                gated: Some(cap_static(g)),
                                ..DepMod::default()
                            },
                        );
                    } else {
                        surface_gate = Some(g.clone());
                    }
                    continue;
                }
            }
            if let ExportTarget::Decl(key) = &row.target {
                tree.decls.insert(row.name.id, key.clone());
            }
            match &row.target {
                ExportTarget::Namespace(m) => {
                    if let Some(child_data) = self.inputs.data(&m.pkg).cloned() {
                        let child = self.build_dep_mod(DepModTarget {
                            data: &child_data,
                            module: m.module,
                            depth: depth + 1,
                        })?;
                        tree.children.insert(row.name.id, child);
                    }
                }
                ExportTarget::Decl(key) => {
                    let Some(entry) = self
                        .inputs
                        .data(&key.pkg)
                        .and_then(|d| d.decl(key))
                        .cloned()
                    else {
                        continue;
                    };
                    match &entry.kind {
                        DeclSpec::Function {
                            generics, linkage, ..
                        } => {
                            // Linkage beats genericity: a host row is a
                            // single-body leaf row (empty type_args), never
                            // a generic template row.
                            if *linkage == Linkage::Host || generics.is_empty() {
                                tree.fns.insert(
                                    row.name.id,
                                    self.make_fn(FnTarget {
                                        entry: &entry,
                                        name: &row.name,
                                    })?,
                                );
                            } else {
                                tree.generic_fns.insert(
                                    row.name.id,
                                    self.make_generic_fn(FnTarget {
                                        entry: &entry,
                                        name: &row.name,
                                    })?,
                                );
                            }
                        }
                        DeclSpec::Struct { generics, .. } => {
                            if generics.is_empty() {
                                let key = TypeKey::Decl {
                                    decl: entry.key.clone(),
                                    type_args: Vec::new(),
                                };
                                let ty = self.place_dep_key(&key)?;
                                tree.types.insert(row.name.id, ty);
                            } else {
                                let key = generic_key(&entry, generics);
                                let t = self.place_dep_key(&key)?;
                                tree.generic_types.insert(
                                    row.name.id,
                                    ForeignGeneric {
                                        owner: entry.key.pkg.clone(),
                                        params: generics.clone(),
                                        template: t,
                                        decl: entry.key.clone(),
                                    },
                                );
                            }
                        }
                        DeclSpec::Enum { .. } | DeclSpec::Alias { .. } => {
                            let key = TypeKey::Decl {
                                decl: entry.key.clone(),
                                type_args: Vec::new(),
                            };
                            let ty = self.place_dep_key(&key)?;
                            tree.types.insert(row.name.id, ty);
                        }
                        _ => {}
                    }
                }
            }
        }
        if let Some(g) = surface_gate {
            return Ok(DepMod {
                gated: Some(cap_static(&g)),
                ..DepMod::default()
            });
        }
        Ok(tree)
    }

    fn bind_named_decl(&mut self, target: NamedTarget<'_>) -> TcResult<()> {
        let NamedTarget {
            leaf,
            file,
            target_name,
            leaf_text,
            entry,
            row,
        } = target;
        let site = Site::Module(file);
        let name = Name::new(target_name, leaf_text);
        self.scope
            .record_foreign_origin(target_name, entry.key.pkg.clone());
        self.scope
            .record_decl_owner(target_name, entry.key.pkg.clone());
        match &entry.kind {
            DeclSpec::Function {
                generics, linkage, ..
            } => {
                // Linkage beats genericity: host rows (generic or not) bind
                // as single-body leaf rows carrying their host key.
                if *linkage == Linkage::Host || generics.is_empty() {
                    let f = self.make_fn(FnTarget { entry, name: &name })?;
                    self.scope.record_foreign_fn(
                        site,
                        name,
                        f.func,
                        f.params,
                        f.ret,
                        f.host_key,
                        f.type_params,
                        f.is_intrinsic,
                        f.decl,
                    );
                } else {
                    let gf = self.make_generic_fn(FnTarget { entry, name: &name })?;
                    self.scope.record_foreign_generic_fn(
                        site,
                        gf.name,
                        gf.owner,
                        gf.decl_module,
                        gf.params,
                        gf.args,
                        gf.ret,
                        gf.is_intrinsic,
                        gf.decl,
                    );
                }
            }
            DeclSpec::Interface { generics, .. } => {
                let key = iface_key_for(entry, generics);
                let id = self.place_dep_iface(&key)?;
                self.scope
                    .record_foreign_iface_decl(Some(target_name), id, generics.len(), key);
            }
            DeclSpec::Struct { .. } => {
                self.bind_struct(StructTarget {
                    entry,
                    site,
                    target_name,
                })?;
            }
            DeclSpec::Enum { members, .. } => {
                let key = TypeKey::Decl {
                    decl: entry.key.clone(),
                    type_args: Vec::new(),
                };
                let ty = self.place_dep_key(&key)?;
                self.scope.record_foreign_type(site, target_name, ty);
                self.scope
                    .record_foreign_enum(site, target_name, ty, members.clone());
            }
            DeclSpec::Alias { target } => {
                let target_key = match target {
                    crate::keyed::AliasTarget::Type(t) => t.clone(),
                    crate::keyed::AliasTarget::Union(_) => {
                        TypeKey::Fixed(crate::vocab::types::TY_ERR)
                    }
                };
                let ty = self.place_dep_key(&target_key)?;
                self.scope.record_foreign_type(site, target_name, ty);
            }
            _ => {}
        }
        self.bound.sites.insert((file, target_name));
        if leaf.is_reexport(self.scope.files()) {
            let vis = leaf.node.get(self.scope.files()).vis();
            if vis != Vis::Self_ {
                self.bound.exports.push(BoundExport {
                    module: file,
                    name: Name::new(target_name, leaf_text),
                    vis,
                    target: ExportTarget::Decl(entry.key.clone()),
                    gated: row
                        .and_then(|r| r.gated.clone())
                        .or_else(|| entry.gated.clone()),
                });
            }
        }
        Ok(())
    }

    fn bind_struct(&mut self, target: StructTarget<'_>) -> TcResult<()> {
        let StructTarget {
            entry,
            site,
            target_name,
        } = target;
        let DeclSpec::Struct {
            generics, linkage, ..
        } = &entry.kind
        else {
            return Ok(());
        };
        let intrinsic = *linkage == Linkage::Intrinsic;
        if generics.is_empty() {
            let key = TypeKey::Decl {
                decl: entry.key.clone(),
                type_args: Vec::new(),
            };
            let ty = self.place_dep_key(&key)?;
            if intrinsic {
                self.types.record_intrinsic(ty);
            }
            self.scope.record_foreign_type(site, target_name, ty);
            self.bind_impls(TypeTarget { entry, ty }, None)?;
            self.bind_struct_members(TypeTarget { entry, ty })?;
            // enums reach the member-path registry from their own arm; a
            // struct's impl rows are placed by place_decl itself.
        } else {
            let key = generic_key(entry, generics);
            let tpl = self.place_dep_key(&key)?;
            if intrinsic {
                self.types.record_intrinsic(tpl);
            }
            self.scope.record_foreign_type(site, target_name, tpl);
            self.scope.record_foreign_generic(
                target_name,
                entry.key.pkg.clone(),
                generics.clone(),
                tpl,
                entry.key.clone(),
            );
            self.scope.record_foreign_template(target_name, tpl);
            self.scope
                .record_foreign_generic_impl_params(target_name, generics.clone());
            self.scope
                .record_decl_owner(target_name, entry.key.pkg.clone());
            self.bind_impls(TypeTarget { entry, ty: tpl }, Some(target_name))?;
            self.bind_struct_members(TypeTarget { entry, ty: tpl })?;
        }
        Ok(())
    }

    fn bind_impls(&mut self, target: TypeTarget<'_>, name: Option<IdentId>) -> TcResult<()> {
        let TypeTarget { entry, ty } = target;
        let DeclSpec::Struct {
            generics,
            crossable_impls,
            ..
        } = &entry.kind
        else {
            return Ok(());
        };
        let mut ids = Vec::new();
        let mut rows = Vec::new();
        for ik in crossable_impls {
            if let Ok(id) = self.place_dep_iface(ik) {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            let obj_key = TypeKey::IfaceObj(ik.clone());
            if let Ok(obj_ty) = self.place_dep_key(&obj_key) {
                if !rows.contains(&obj_ty) {
                    rows.push(obj_ty);
                }
            }
        }
        self.scope.record_foreign_impls(ty, ids);
        if !generics.is_empty() {
            if let Some(name) = name {
                self.scope
                    .record_foreign_generic_impl_params(name, generics.clone());
                self.scope.record_foreign_generic_impls(name, rows.clone());
            }
            self.scope
                .record_foreign_generic_impl_params(entry.name.id, generics.clone());
            self.scope.record_foreign_generic_impls(entry.name.id, rows);
        }
        Ok(())
    }

    fn bind_struct_members(&mut self, target: TypeTarget<'_>) -> TcResult<()> {
        let TypeTarget { entry, ty } = target;
        let DeclSpec::Struct {
            methods, linkage, ..
        } = &entry.kind
        else {
            return Ok(());
        };
        let mut rows = Vec::new();
        let mut keys = Vec::new();
        for mkey in methods {
            let Some(m) = self
                .inputs
                .data(&mkey.pkg)
                .and_then(|d| d.decl(mkey))
                .cloned()
            else {
                continue;
            };
            let DeclSpec::Method {
                params,
                ret,
                generics: mgen,
                marker,
                vis,
                ..
            } = &m.kind
            else {
                continue;
            };
            let mut ptys = Vec::new();
            let mut ok = true;
            for p in params {
                match self.place_dep_key(p) {
                    Ok(t) => ptys.push(t),
                    Err(()) => ok = false,
                }
            }
            let rty = match self.place_dep_key(ret) {
                Ok(t) => t,
                Err(()) => continue,
            };
            if !ok {
                continue;
            }
            // Foreign method bodies resolve through their declaration's key
            // at the call site; binding must not reserve an eager body slot.
            let fid = 0;
            rows.push(GenMethodRow {
                name: m.name.clone(),
                params: ptys,
                ret: rty,
                fid,
                generics: mgen.clone(),
                marker: if marker.as_ref().map(|n| n.id) == Some(rut_ast::sym::DISPOSAL_MARKER) {
                    1
                } else {
                    0
                },
                vis: *vis,
            });
            keys.push(Some(mkey.clone()));
        }
        if !rows.is_empty() {
            let methods = rows;
            if !self
                .scope
                .foreign_inherents()
                .iter()
                .any(|r| r.target == ty && r.owner.as_ref() == Some(&entry.key))
            {
                self.scope.record_members(
                    ty,
                    methods,
                    *linkage == Linkage::Intrinsic,
                    Some(entry.key.clone()),
                    keys,
                );
            }
        }
        Ok(())
    }

    fn make_generic_fn(&mut self, target: FnTarget<'_>) -> TcResult<ForeignGenericFn> {
        let FnTarget { entry, name } = target;
        let DeclSpec::Function {
            generics,
            params,
            ret,
            linkage,
            ..
        } = &entry.kind
        else {
            return Err(());
        };
        // Host rows are single-body leaf rows: binding routes them through
        // `make_fn` (the host-key/type_params lane), never this template lane.
        debug_assert!(
            *linkage != Linkage::Host,
            "host rows bind through make_fn, never make_generic_fn"
        );
        let mut args = Vec::new();
        for p in params {
            args.push(self.place_dep_key(p)?);
        }
        let ret_id = self.place_dep_key(ret)?;
        let data = self.inputs.data(&entry.key.pkg).ok_or(())?;
        Ok(ForeignGenericFn {
            name: name.clone(),
            owner: entry.key.pkg.clone(),
            decl_module: path_segments(data, entry.key.module),
            params: generics.clone(),
            args,
            ret: ret_id,
            is_intrinsic: *linkage == Linkage::Intrinsic,
            decl: Some(entry.key.clone()),
        })
    }

    fn make_fn(&mut self, target: FnTarget<'_>) -> TcResult<ForeignFn> {
        let FnTarget { entry, name } = target;
        let DeclSpec::Function {
            generics,
            params,
            ret,
            linkage,
            ..
        } = &entry.kind
        else {
            return Err(());
        };
        let mut ptys = Vec::new();
        for p in params {
            ptys.push(self.place_dep_key(p)?);
        }
        let rty = self.place_dep_key(ret)?;
        let key = body_key(&entry.key);
        // Intrinsic free rows lower inline from the compiler table and have
        // no compiled body slot; every other linked function reserves its
        // keyed slot here.
        let slot = if *linkage == Linkage::Intrinsic {
            0
        } else {
            self.build.body_slot(key.clone()).0
        };
        let host_key = if *linkage == Linkage::Host {
            let engine_builtin = self
                .inputs
                .data(&entry.key.pkg)
                .is_some_and(|d| d.engine_builtin);
            Some(crate::session::HostKey::for_decl(
                &entry.key.pkg,
                entry.key.module,
                &entry.name.text,
                engine_builtin,
            ))
        } else {
            None
        };
        Ok(ForeignFn {
            name: name.clone(),
            func: slot,
            params: ptys,
            ret: rty,
            host_key,
            type_params: generics.len() as u32,
            is_intrinsic: *linkage == Linkage::Intrinsic,
            decl: Some(entry.key.clone()),
        })
    }

    fn place_dep_iface(&mut self, key: &IfaceKey) -> TcResult<u32> {
        match self.place_iface(key, ModuleFileSpan::NONE) {
            Ok(id) => Ok(id),
            Err(e) => {
                let _ = e.record(self, ModuleFileSpan::NONE);
                Err(())
            }
        }
    }

    fn place_dep_key(&mut self, key: &TypeKey) -> TcResult<TypeId> {
        let open = key.mentions_generic_param();
        let result = if open {
            self.intern_open_key(key)
        } else {
            self.place(key, ModuleFileSpan::NONE)
        };
        match result {
            Ok(t) => Ok(t),
            Err(e) => {
                let _ = e.record(self, ModuleFileSpan::NONE);
                Err(())
            }
        }
    }
}
impl Compile<'_> {
    pub(crate) fn check_bound(&mut self) -> TcResult<()> {
        let mut ambient: std::collections::HashSet<IdentId> =
            crate::vocab::primitives::prim_methods()
                .into_iter()
                .map(|(_, n, _)| n)
                .collect();
        for dep in self.scope.foreign_iface_decls_iter() {
            ambient.insert(dep);
        }
        let mut reported = std::collections::HashSet::new();
        let files = self.scope.files();
        let mut unbound = false;
        for b in self.scope.import_index().bindings() {
            let leaf = b.name(files).ident;
            if self.bound.sites.contains(&(b.file, leaf)) || ambient.contains(&leaf) {
                continue;
            }
            if !reported.insert((b.file, leaf)) {
                continue;
            }
            let leaf_name = b.text(files).to_string();
            let dep = b.node.get(files).spec.text.clone();
            let msg = format!("`{leaf_name}` is not exported by `{dep}` — mark it `export` there");
            self.build.err(b.span, msg);
            unbound = true;
        }
        if unbound {
            Err(())
        } else {
            Ok(())
        }
    }
}
