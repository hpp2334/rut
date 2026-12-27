//! The host pkg builders: one package's locator-keyed binding set
//! ([`HostPkg`]), its driver-bound form ([`BoundHostPkg`]), and the
//! session's declared-row snapshot ([`HostPkgContext`]). A package host
//! builder registers rows under STRUCTURED source locators
//! `(module_path, leaf)` — exact module paths (`index.rut`,
//! `net/index.rut`) — never concatenated `::` strings. The driver binds
//! the locators against the mounted package's `Spec` and `ModuleTree`
//! and hands the VM only dense `HostBindingId`s plus shapes.

use std::collections::BTreeMap;

use rut_ir::program::HostBindingId;
use rut_ir::types::Shape;

use crate::engine::Ctx;
use crate::host::handler::HostHandler;
use crate::host::registry::{ExpectedHostFns, HostBinding};

/// A source locator inside one package: the exact module path (the
/// file's path under `src/`) and the host row's leaf name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HostLocator {
    pub module_path: Box<str>,
    pub leaf: Box<str>,
}

impl HostLocator {
    pub fn new(module_path: &str, leaf: &str) -> HostLocator {
        HostLocator {
            module_path: module_path.into(),
            leaf: leaf.into(),
        }
    }
}

impl From<(&str, &str)> for HostLocator {
    fn from((module_path, leaf): (&str, &str)) -> HostLocator {
        HostLocator::new(module_path, leaf)
    }
}

/// One package's binding set, keyed by structured `(module_path, leaf)`
/// source locators. A caller may also bind a row directly by its dense
/// `HostBindingId` through the explicit raw API (`register_at`).
pub struct HostPkg {
    pub(crate) package: String,
    pub(crate) rows: BTreeMap<HostLocator, HostBinding>,
    pub(crate) bound: BTreeMap<HostBindingId, HostBinding>,
}

impl HostPkg {
    /// Start a builder for the package named `package`.
    pub fn new(package: &str) -> HostPkg {
        HostPkg {
            package: package.to_string(),
            rows: BTreeMap::new(),
            bound: BTreeMap::new(),
        }
    }

    fn binding<F, A, R, K>(f: F) -> HostBinding
    where
        F: HostHandler<A, R, K> + 'static,
    {
        let boxed = Box::new(f);
        // the heap pointee is stable for the box's life; the Box handle
        // itself moves into `keep` (the same shape `HostRegistry::register`)
        let ctx = &*boxed as *const F as Ctx;
        HostBinding {
            code: F::entry,
            ctx,
            sigs: F::SIG,
            keep: Some(boxed),
        }
    }

    /// Register a row at its structured source locator `(module_path, leaf)`.
    /// Panics on a duplicate locator within the package.
    pub fn register<F, A, R, K>(&mut self, locator: impl Into<HostLocator>, f: F)
    where
        F: HostHandler<A, R, K> + 'static,
    {
        let locator = locator.into();
        if self.rows.contains_key(&locator) {
            panic!(
                "host pkg `{}` registers `{}` twice — one row per name",
                self.package, locator.leaf
            );
        }
        self.rows.insert(locator, Self::binding(f));
    }

    /// The async twin of [`Self::register`]: one row whose handler
    /// answers a Rust future (`pkg_async_fn!` is the sugar).
    pub fn register_async<F, A, R, K>(&mut self, locator: impl Into<HostLocator>, f: F)
    where
        F: HostHandler<A, R, K> + 'static,
    {
        self.register::<F, A, R, K>(locator, f);
    }

    /// The explicit binding-id raw API: register a row directly under
    /// the dense runtime binding id the driver's host plan assigned.
    pub fn register_at<F, A, R, K>(&mut self, id: HostBindingId, f: F)
    where
        F: HostHandler<A, R, K> + 'static,
    {
        if self.bound.contains_key(&id) {
            panic!(
                "host pkg `{}` registers binding #{id} twice — one row per binding",
                self.package
            );
        }
        self.bound.insert(id, Self::binding(f));
    }

    /// The async twin of [`Self::register_at`].
    pub fn register_async_at<F, A, R, K>(&mut self, id: HostBindingId, f: F)
    where
        F: HostHandler<A, R, K> + 'static,
    {
        self.register_at::<F, A, R, K>(id, f);
    }

    /// Bind every locator row against the mounted package, calling
    /// `resolve(package, module_path, leaf)` for each. Rows the resolver
    /// does not answer (unmounted package, undeclared locator) ride
    /// inert.
    pub fn bind(
        self,
        mut resolve: impl FnMut(&str, &str, &str) -> Option<HostBindingId>,
    ) -> BoundHostPkg {
        let HostPkg {
            package,
            rows,
            bound,
        } = self;
        let mut out_rows = bound;
        let mut inert = Vec::new();
        for (loc, b) in rows {
            match resolve(&package, &loc.module_path, &loc.leaf) {
                Some(id) => {
                    if out_rows.insert(id, b).is_some() {
                        panic!(
                            "host pkg `{package}` binds binding #{id} twice — one row per binding"
                        );
                    }
                }
                None => inert.push(b),
            }
        }
        BoundHostPkg {
            package,
            rows: out_rows,
            expected: Vec::new(),
            inert,
        }
    }

    /// the chain terminator
    pub fn build(self) -> HostPkg {
        self
    }
}

/// A [`HostPkg`] after the driver resolved its locator rows into dense
/// binding ids. The inert rows are kept beside the bound rows and never
/// consulted by boot or `verify_against`.
pub struct BoundHostPkg {
    pub(crate) package: String,
    pub(crate) rows: BTreeMap<HostBindingId, HostBinding>,
    pub(crate) expected: Vec<HostBindingId>,
    pub(crate) inert: Vec<HostBinding>,
}

impl BoundHostPkg {
    /// Record one declared binding id this installer must cover.
    pub fn expect(&mut self, id: HostBindingId) {
        if !self.expected.contains(&id) {
            self.expected.push(id);
        }
    }

    /// Record every declared binding id this installer must cover.
    pub fn expect_all(&mut self, ids: impl IntoIterator<Item = HostBindingId>) {
        for id in ids {
            self.expect(id);
        }
    }

    /// The package name this installer was built for.
    pub fn package(&self) -> &str {
        &self.package
    }
}

impl HostPkg {
    /// The package name this builder was created for.
    pub fn package(&self) -> &str {
        &self.package
    }
}

/// [`register!`](crate::register)'s sugar for the [`HostPkg`] builder.
/// The locator is the structured `(module_path, leaf)` pair with the
/// exact module path (`index.rut`, `net/index.rut`).
///
/// ```ignore
/// let mut pkg = HostPkg::new("mathy");
/// rut_vm::pkg_fn!(pkg, ("index.rut", "abs"), (f64,) -> f64, |vm, x| x.abs());
/// rut_vm::pkg_fn!(pkg, ("net/index.rut", "connect"), (str,) -> opaque, |vm, url| ...);
/// hosts.install_host_pkg(&ctx, plan.bind_pkg(pkg.build()));
/// ```
#[macro_export]
macro_rules! pkg_fn {
    ($pkg:expr, ($module:literal, $leaf:literal), ($($t:ty),* $(,)?) -> $ret:ty, $closure:expr $(,)?) => {
        $pkg.register::<_, ($($t,)*), $ret, _>(($module, $leaf), $closure)
    };
}

/// [`register_async!`](crate::register_async)'s sugar for the
/// [`HostPkg`] builder: one row at its structured `(module_path, leaf)`
/// locator. The handler answers a Rust `Future<Output = Result<T, Trap>>`.
#[macro_export]
macro_rules! pkg_async_fn {
    ($pkg:expr, ($module:literal, $leaf:literal), ($($t:ty),* $(,)?) -> $ret:ty, $handler:expr $(,)?) => {
        $pkg.register_async::<_, ($($t,)*), $ret, _>(($module, $leaf), $handler)
    };
}

/// The explicit binding-id twin of [`pkg_fn!`].
#[macro_export]
macro_rules! pkg_fn_at {
    ($pkg:expr, $id:expr, ($($t:ty),* $(,)?) -> $ret:ty, $closure:expr $(,)?) => {
        $pkg.register_at::<_, ($($t,)*), $ret, _>($id, $closure)
    };
}

/// The explicit binding-id twin of [`pkg_async_fn!`].
#[macro_export]
macro_rules! pkg_async_fn_at {
    ($pkg:expr, $id:expr, ($($t:ty),* $(,)?) -> $ret:ty, $handler:expr $(,)?) => {
        $pkg.register_async_at::<_, ($($t,)*), $ret, _>($id, $handler)
    };
}

/// The mounted host pkgs' declared rows, keyed by dense `HostBindingId`
/// — the session's answer to "what does each host row expect". Opaque
/// on purpose: `declare`/`rows_of`/`is_declared`/`flatten` are the API.
/// The VM never sees a `Spec`, a `ModuleId` or a `HostKey`.
#[derive(Clone, Debug, Default)]
pub struct HostPkgContext {
    /// binding id → `(params, ret)` shapes
    rows: BTreeMap<HostBindingId, (Vec<Shape>, Shape)>,
}

impl HostPkgContext {
    /// Declare one row under its dense binding id.
    pub fn declare(&mut self, id: HostBindingId, params: Vec<Shape>, ret: Shape) {
        self.rows.insert(id, (params, ret));
    }

    /// The declared signature of one binding id.
    pub fn rows_of(&self, id: HostBindingId) -> Option<&(Vec<Shape>, Shape)> {
        self.rows.get(&id)
    }

    /// Is this binding id declared by a mounted package?
    pub fn is_declared(&self, id: HostBindingId) -> bool {
        self.rows.contains_key(&id)
    }

    /// The flat binding-id table — the raw lane's `verify_against` input.
    pub fn flatten(&self) -> ExpectedHostFns {
        self.rows.clone()
    }
}
