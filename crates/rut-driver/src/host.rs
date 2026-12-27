//! The driver's host binding lane: pre-compile locator demand
//! ([`HostDemand`]), the post-compile `HostKey -> HostBindingId` plan
//! ([`HostPlan`]), and explicit offers ([`HostOffer`]).
//!
//! `HostKey`/`Spec`/`ModuleId` never cross into `rut-vm`: the driver
//! resolves each source locator `(package, module_path, leaf)` against
//! the loaded packages' `ModuleTree`, maps it through the compiler's
//! pure `HostBindings` pass, and hands the VM dense binding ids plus
//! shapes only.

use std::collections::BTreeMap;

use rut_compiler::{HostBindings, HostKey, LoadedPackages, Spec};
use rut_ir::program::HostBindingId;
use rut_ir::types::Shape;
use rut_vm::interp::{BoundHostPkg, HostPkg, HostPkgContext};

/// One source-locator row's pre-compile demand: where it lives and the
/// shape it asks the embedder to bind.
#[derive(Clone, Debug)]
pub struct HostDemandRow {
    pub spec: Spec,
    pub package: Box<str>,
    pub module_path: Box<str>,
    pub leaf: Box<str>,
    pub key: HostKey,
    pub id: HostBindingId,
    pub params: Vec<Shape>,
    pub ret: Shape,
}

/// The pre-compile demand snapshot: every declared `Linkage::Host` row
/// with its source locator, compiler key and shapes.
#[derive(Clone, Debug, Default)]
pub struct HostDemand {
    rows: Vec<HostDemandRow>,
}

impl HostDemand {
    /// Every demanded row.
    pub fn rows(&self) -> &[HostDemandRow] {
        &self.rows
    }

    /// The flat `HostBindingId -> shape` table.
    pub fn expected(&self) -> rut_vm::interp::ExpectedHostFns {
        self.rows
            .iter()
            .map(|r| (r.id, (r.params.clone(), r.ret)))
            .collect()
    }
}

/// One explicit host-body offer, bound to an exact package key.
pub struct HostOffer {
    pub spec: Spec,
    pub pkg: HostPkg,
}

impl HostOffer {
    pub fn new(spec: Spec, pkg: HostPkg) -> HostOffer {
        HostOffer { spec, pkg }
    }
}

/// One bare-name source locator: package, module path, leaf.
type NameLocator = (Box<str>, Box<str>, Box<str>);
/// One keyed source locator: exact package key, module path, leaf.
type SpecLocator = (Spec, Box<str>, Box<str>);

/// The post-compile host plan: the compiler's `HostKey -> HostBindingId`
/// mapping, the declared signatures, and the source-locator index.
#[derive(Clone, Debug, Default)]
pub struct HostPlan {
    bindings: HostBindings,
    declared: BTreeMap<HostBindingId, (Vec<Shape>, Shape)>,
    by_name: BTreeMap<NameLocator, HostBindingId>,
    by_spec: BTreeMap<SpecLocator, HostBindingId>,
    by_pkg: BTreeMap<Spec, Vec<HostBindingId>>,
    specs_by_name: BTreeMap<Box<str>, Vec<Spec>>,
    engine_builtin_spec: Option<Spec>,
    demand: HostDemand,
}

impl HostPlan {
    /// Build the plan from a loaded package view (pre-compile or post-compile).
    pub fn from_packages(packages: &LoadedPackages) -> HostPlan {
        let bindings = packages.host_bindings().clone();
        let mut plan = HostPlan {
            bindings,
            engine_builtin_spec: packages.engine_builtin_spec().cloned(),
            ..HostPlan::default()
        };
        for spec in packages.specs() {
            plan.specs_by_name
                .entry(spec.pkg().into())
                .or_default()
                .push(spec);
        }
        for (spec, rows) in packages.host_rows() {
            for row in rows {
                let key = row.key().clone();
                let id = packages
                    .host_bindings()
                    .id(&key)
                    .expect("HostBindings maps every declared host row");
                let module_path = packages
                    .module_path(&spec, key.module())
                    .unwrap_or("index.rut");
                if plan
                    .specs_by_name
                    .get(spec.pkg())
                    .is_some_and(|specs| specs.len() == 1)
                {
                    plan.by_name.insert(
                        (spec.pkg().into(), module_path.into(), key.name().into()),
                        id,
                    );
                }
                plan.by_spec
                    .insert((spec.clone(), module_path.into(), key.name().into()), id);
                plan.by_pkg.entry(spec.clone()).or_default().push(id);
                plan.declared.insert(id, (row.params().to_vec(), row.ret()));
                plan.demand.rows.push(HostDemandRow {
                    spec: spec.clone(),
                    package: spec.pkg().into(),
                    module_path: module_path.into(),
                    leaf: key.name().into(),
                    key,
                    id,
                    params: row.params().to_vec(),
                    ret: row.ret(),
                });
            }
        }
        plan
    }

    /// The compiler host binding table.
    pub fn host_bindings(&self) -> &HostBindings {
        &self.bindings
    }

    /// The pre-compile demand rows this plan was built from.
    pub fn demand(&self) -> &HostDemand {
        &self.demand
    }

    /// The declared binding context (`HostBindingId -> shapes`).
    pub fn context(&self) -> HostPkgContext {
        let mut ctx = HostPkgContext::default();
        for (&id, (params, ret)) in &self.declared {
            ctx.declare(id, params.clone(), *ret);
        }
        ctx
    }

    /// The flat expected table (the raw `verify_against` lane).
    pub fn expected(&self) -> rut_vm::interp::ExpectedHostFns {
        self.context().flatten()
    }

    /// The binding id of one locator under the unique package of that name.
    pub fn binding_id(
        &self,
        package: &str,
        module_path: &str,
        leaf: &str,
    ) -> Option<HostBindingId> {
        self.by_name
            .get(&(package.into(), module_path.into(), leaf.into()))
            .copied()
    }

    /// The binding id of one locator within an exact package key.
    pub fn binding_id_in(
        &self,
        spec: &Spec,
        module_path: &str,
        leaf: &str,
    ) -> Option<HostBindingId> {
        self.by_spec
            .get(&(spec.clone(), module_path.into(), leaf.into()))
            .copied()
    }

    /// The binding id of a compiler host key.
    pub fn binding_id_for_key(&self, key: &HostKey) -> Option<HostBindingId> {
        self.bindings.id(key)
    }

    /// Bind a direct `HostPkg` offer: the package name must name exactly
    /// one loaded package (zero → all rows inert; several → panic).
    pub fn bind_pkg(&self, pkg: HostPkg) -> BoundHostPkg {
        let package = pkg.package().to_string();
        match self.specs_by_name.get(package.as_str()).map(Vec::as_slice) {
            Some([spec]) => self.bind_pkg_in(spec, pkg),
            Some(specs) => panic!(
                "host pkg `{package}` is ambiguous — {} loaded packages are named `{package}`; bind it with SessionBuilder::host_for",
                specs.len()
            ),
            None => pkg.bind(|_, _, _| None),
        }
    }

    /// Bind a `HostPkg` against one exact package key.
    pub fn bind_pkg_in(&self, spec: &Spec, pkg: HostPkg) -> BoundHostPkg {
        let mut bound = pkg.bind(|pkg_name, module_path, leaf| {
            if pkg_name != spec.pkg() {
                return None;
            }
            self.by_spec
                .get(&(spec.clone(), module_path.into(), leaf.into()))
                .copied()
        });
        if let Some(ids) = self.by_pkg.get(spec) {
            bound.expect_all(ids.iter().copied());
        }
        bound
    }

    /// Bind and install one package host pkg into a registry against
    /// this plan's declared context.
    pub fn install_pkg(
        &self,
        hosts: &mut rut_vm::interp::HostRegistry,
        ctx: &HostPkgContext,
        pkg: HostPkg,
    ) {
        let bound = self.bind_pkg(pkg);
        hosts.install_host_pkg(ctx, bound);
    }

    /// Does the loaded world contain this exact package key?
    pub fn has_spec(&self, spec: &Spec) -> bool {
        self.specs_by_name
            .get(spec.pkg())
            .is_some_and(|specs| specs.iter().any(|s| s == spec))
    }

    /// Install the engine's own `builtin` rows into a registry under
    /// the binding ids this plan assigned.
    pub fn install_engine(&self, hosts: &mut rut_vm::interp::HostRegistry) {
        if let Some(spec) = self.engine_builtin_spec.clone() {
            let bindings = self.bindings.clone();
            hosts.install_engine(|leaf| bindings.id(&HostKey::builtin(&spec, leaf)));
        }
    }
}

/// Ensure a staged package list carries the toolchain's auto-offered
/// `builtin` tree (unless the world already offers a package of that
/// name) so the pre-compile host binding ids match the compile's world.
pub(crate) fn with_auto_builtin(
    pkgs: Vec<rut_compiler::StagedPkg>,
) -> Vec<rut_compiler::StagedPkg> {
    if pkgs
        .iter()
        .any(|p| p.spec.pkg() == crate::builtin::BUILTIN_PKG)
    {
        pkgs
    } else {
        let mut pkgs = pkgs;
        pkgs.push(crate::builtin::builtin_pkg());
        pkgs
    }
}
