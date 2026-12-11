//! The host pkg builders: one scope's binding set ([`HostPkg`]) and the
//! session's declared-row snapshot ([`HostPkgContext`]). A pkg registers
//! rows under UNPREFIXED names — bare (`"connect"`) or scope-relative path
//! qualified (`"net::connect"`, a row living under the pkg's `mod net`
//! tree); the scope comes solely from [`HostPkg::new`] and prefixes ONCE, at
//! the install (`myhost` + `net::connect` → `myhost::net::connect`).

use std::collections::BTreeMap;

use rut_core::types::TypeId;

use crate::host::handler::HostHandler;
use crate::host::registry::{ExpectedHostFns, HostBinding};
use crate::interp::host_abi::Ctx;

/// One host pkg's binding set. Rows register under UNPREFIXED names —
/// bare (`"connect"`) or scope-relative path-qualified
/// (`"net::connect"`, a row living under the pkg's `mod net` tree);
/// the scope comes solely from [`HostPkg::new`] and prefixes ONCE, at
/// the install (`myhost` + `net::connect` → `myhost::net::connect`).
/// A pkg cannot spell another pkg's rows (the anti-cross-injection
/// law). The callable's Rust shape IS the `.d.rut` row, as
/// [`HostRegistry::register`](crate::host::registry::HostRegistry::register).
pub struct HostPkg {
    pub(crate) scope: String,
    /// row name ("map_new", "net::connect", "http_send__start") →
    /// binding
    pub(crate) rows: BTreeMap<String, HostBinding>,
}

impl HostPkg {
    /// Start a builder for the pkg mounted under `scope` — the
    /// registration scope (the package name; there is no override).
    pub fn new(scope: &str) -> HostPkg {
        HostPkg {
            scope: scope.to_string(),
            rows: BTreeMap::new(),
        }
    }

    /// [`register!`](crate::register)'s law, scope-relative: the name
    /// is the bare row name — or the row's scope-relative path
    /// spelling (`"net::connect"`, for a row under the pkg's `mod net`
    /// tree; the pkg scope itself is never part of it) — and the full
    /// registration name is formed once, at the install. Panics on a
    /// duplicate row name within the pkg — the flat registry's silent
    /// last-wins becomes a loud builder bug.
    pub fn register<F, A, R, K>(&mut self, name: &str, f: F)
    where
        F: HostHandler<A, R, K> + 'static,
    {
        if self.rows.contains_key(name) {
            panic!(
                "host pkg `{}` registers `{name}` twice — one row per name",
                self.scope
            );
        }
        let boxed = Box::new(f);
        // the heap pointee is stable for the box's life; the Box handle
        // itself moves into `keep` (the same shape `HostRegistry::register`)
        let ctx = &*boxed as *const F as Ctx;
        self.rows.insert(
            name.to_string(),
            HostBinding {
                code: F::entry,
                ctx,
                sigs: F::SIG,
                keep: Some(boxed),
            },
        );
    }

    /// the chain terminator
    pub fn build(self) -> HostPkg {
        self
    }
}
/// [`register!`](crate::register)'s sugar for the [`HostPkg`] builder —
/// the installer lane's default spelling. The name is the BARE row
/// name, or the row's scope-relative path spelling (`"net::connect"`
/// — a row under the pkg's `mod net` tree); the scope comes solely
/// from [`HostPkg::new`].
///
/// ```ignore
/// let mut pkg = HostPkg::new("mathy");
/// rut_vm::pkg_fn!(pkg, "abs", (f64,) -> f64, |vm, x| x.abs());
/// rut_vm::pkg_fn!(pkg, "net::connect", (str,) -> opaque, |vm, url| ...);
/// hosts.install_host_pkg(&ctx, pkg.build());
/// ```
#[macro_export]
macro_rules! pkg_fn {
    ($pkg:expr, $name:literal, ($($t:ty),* $(,)?) -> $ret:ty, $closure:expr $(,)?) => {
        $pkg.register::<_, ($($t,)*), $ret, _>($name, $closure)
    };
}

/// [`register_async!`](crate::register_async)'s sugar for the
/// [`HostPkg`] builder: one row spelling → the five-row family
/// (`<name>` trap, `__start`, `__yield`, `__take`, `__cancel`), all
/// registered under bare row names — or the scope-relative path
/// spelling (`"net::connect"` → `net::connect__start` et al); the
/// scope prefixes at the merge. As with `register_async!`, the start
/// closure's FIRST parameter is the future's
/// [`Completer`](crate::Completer) — minted by the row through
/// `Vm::host_wakes` (the machine's ONE wake cell) and handed in; the
/// body never mints.
#[macro_export]
macro_rules! pkg_async_fn {
    ($pkg:expr, $name:literal, ($($t:ty),* $(,)?) -> $ret:ty, $start:expr $(,)?) => {
        $crate::pkg_async_fn!($pkg, $name, ($($t,)*) -> $ret, $start,
            move |_c: $crate::Completer<$ret>| {})
    };
    ($pkg:expr, $name:literal, ($($t:ty),* $(,)?) -> $ret:ty, $start:expr, $abort:expr $(,)?) => {
        $crate::__register_async_rows!($pkg, $name, ($($t,)*), $ret, $start, $abort)
    };
}
/// The mounted host pkgs' declared rows, partitioned by registration
/// scope — the session's answer to "what does each host pkg expect".
/// Built ONCE by the driver (`Session::host_pkg_context`), shared by
/// every install call. Opaque on purpose: `rows_of`/`is_mounted`/
/// `scopes`/`flatten` are the API.
///
/// Why a context object at all: `Session` lives in rut-driver while
/// the installer lane is rut-vm (rut-std sits on rut-vm only) — this
/// is the minimal vm-side value the driver distills its mount
/// knowledge into. Not the compiled `Program` (the registry is built
/// before/independently of any program; async family thunks are minted
/// at consumer call sites, so the program under-reports them). Not the
/// flat [`ExpectedHostFns`] (can't distinguish mounted-with-zero-rows
/// from not-mounted; slicing would need prefix matching). Snapshot
/// semantics: built once per boot lane; rebuild if mounts change after.
#[derive(Clone, Debug, Default)]
pub struct HostPkgContext {
    /// scope ("ink_host", "demo_host", "mathy") → row name → sig;
    /// async rows pre-expanded into their family
    scopes: BTreeMap<String, BTreeMap<String, (Vec<TypeId>, TypeId)>>,
}

impl HostPkgContext {
    /// Declare one row of the pkg mounted under `scope` — the
    /// driver's build-side API (the read side is `rows_of` et al.).
    /// `name` is the scope-relative spelling: the bare row name, or
    /// the row's mod-path qualification (`"net::connect"`). Async rows
    /// are declared pre-expanded by the caller (the family rides the
    /// same qualified name).
    pub fn declare(&mut self, scope: &str, name: &str, params: Vec<TypeId>, ret: TypeId) {
        self.scopes
            .entry(scope.to_string())
            .or_default()
            .insert(name.to_string(), (params, ret));
    }

    /// The declared rows of the pkg mounted under `scope` — `None`
    /// when the scope is not mounted (an install over it merges inert).
    pub fn rows_of(&self, scope: &str) -> Option<&BTreeMap<String, (Vec<TypeId>, TypeId)>> {
        self.scopes.get(scope)
    }

    /// Is the scope mounted at all? (the probe's per-iteration gate —
    /// optional, never correctness)
    pub fn is_mounted(&self, scope: &str) -> bool {
        self.scopes.contains_key(scope)
    }

    /// The mounted scopes, in name order.
    pub fn scopes(&self) -> impl Iterator<Item = &str> {
        self.scopes.keys().map(String::as_str)
    }

    /// The flat full-name table — the raw lane's `verify_against`
    /// input.
    pub fn flatten(&self) -> ExpectedHostFns {
        let mut out = BTreeMap::new();
        for (scope, rows) in &self.scopes {
            for (name, sig) in rows {
                out.insert(format!("{scope}::{name}"), sig.clone());
            }
        }
        out
    }
}
