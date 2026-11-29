//! The native host half — everything with a filesystem or a wire.
//!
//! The driver (`rut-driver`) is provably pure: no fs, no net, no walk,
//! no `std::path`, no env. This crate is its counterpart — the host
//! facts and the world:
//!
//! - [`rut_home`] — the env law's one home: `$RUT_HOME`, else
//!   `~/.rut`, else the degenerate `.rut`. The conventional embedder
//!   depot's constructor argument
//!   (`rut_driver::FileDepot::at(&fs, &rut_home())`).
//! - [`Source`] — the one filesystem door, STRING keys: the key math
//!   (joins, roots, canonicalization) is the impl's, never the walk's.
//!   [`FsSource`] is the real filesystem — rooted for the walk
//!   ([`FsSource::at`]), ROOTLESS for the driver's [`Fs`] seam
//!   ([`FsSource::new`]); a `Path` crosses nothing.
//! - [`DepRemote`] / [`HttpRemote`] — the url-dep policy: how bytes
//!   arrive and how they cache. Cache-first, wire-on-miss, offline
//!   flavor included.
//! - [`load_dir`] / [`load_dir_with`] — the directory walk with all
//!   its laws: `[deps]` recursion, the rut.lock pin verified at the
//!   mount door, the root-only `[dev-deps]` pass, url
//!   prefetch. The yield is [`rut_driver::Walk`] — mount its pkgs to
//!   a run with [`rut_driver::RutRun::mount`]. [`load_dir_resolved`] is
//!   the pins-injected flavor (install's validation lane).
//! - [`url_dep_rows`] — the closure's url dep rows (spec, url): what
//!   `rut install` walks before it can pin anything.
//! - [`dir_pkgs`] / [`dir_pkgs_with`] — the OFFER lane: a package
//!   directory walked for someone else's program (no dev pass).
//! - [`tree_pkg`] — one toolchain-tree package (`rut/<name>`) as
//!   walked pkgs; the hosts' offer for the engine-adjacent surfaces
//!   (`calc`, `futures`, …).
//! - [`pack_dir`] and family — the pack lanes: walk + dev tables,
//!   then the driver's pure emit.
//! - [`default_out_path`] — the conventional pack output path.
//!
//! The wasm hosts (`rut-wasm`, the demo page) mount in memory and
//! offer pkgs by hand — in production they depend on the driver alone,
//! never here. (This crate is a dev-dependency of `rut-wasm`: its
//! tests pack a bundle host-side.)

mod error;
mod home;
mod pack;
mod remote;
mod source;
mod walk;

pub use error::{LoadError, RemoteError};
pub use home::rut_home;
pub use pack::{
    default_out_path, pack_dir, pack_dir_fetched, pack_dir_opts, pack_dir_opts_fetched,
    pack_dir_opts_with, pack_dir_zip, pack_dir_zip_fetched, pack_dir_zip_with, PackMode,
};
pub use remote::{DepRemote, HttpRemote};
pub use rut_driver::bundle::cache_ext;
pub use source::{FsSource, Source};
pub use walk::{
    dir_pkgs, dir_pkgs_with, load_bundle_session, load_dir, load_dir_fetched, load_dir_resolved,
    load_dir_with, load_module_source, load_path_session, load_path_session_with, prefetch_urls,
    tree_pkg, url_dep_rows, Archive,
};
