//! The native host half — everything with a filesystem or a wire.
//!
//! The driver (`rut-driver`) is provably pure behind its two seams: no
//! fs, no net, no `std::path`, no env — the project tree reads through
//! the [`Fs`](rut_driver::Fs) seam, the deps through the
//! [`Depot`](rut_driver::Depot) seam. This crate is its counterpart —
//! the host facts and the media:
//!
//! - [`rut_home`] — the env law's one home: `$RUT_HOME`, else
//!   `~/.rut`, else the degenerate `.rut`. The conventional embedder
//!   depot's constructor argument
//!   (`rut_driver::FileDepot::at(&fs, &rut_home())`).
//! - [`Disk`] — the real filesystem, the whole [`Fs`](rut_driver::Fs)
//!   seam's medium (string keys; the UNFOLLOWED listing).
//! - [`MemDepot`] — the closed-world [`Depot`](rut_driver::Depot):
//!   data only, keyed by the lock's own `(name, sha, url)`.
//! - [`DepRemote`] / [`HttpRemote`] — the url-dep bytes policy,
//!   interim (the async pack lanes' fetch; the family dies in Phase 4
//!   with the bytes seam). Cache-first, wire-on-miss, offline flavor
//!   included.
//! - [`dir_pkgs`] — the OFFER lane: a package directory walked for
//!   someone else's program (no dev pass) over the driver's moved
//!   walk. INTERIM until the Packer lands (Phase 4).
//! - [`tree_dir`] / [`tree_pkg`] — one toolchain-tree package
//!   (`rut/<name>`) as a walked pkg; the hosts' offer for the
//!   engine-adjacent surfaces (`calc`, `futures`, …).
//! - [`pack_dir`] and family — the pack lanes: the driver's moved
//!   walk over a primed [`MemDepot`], the dev-table mounts, then the
//!   driver's pure emit. INTERIM until Phase 4.
//! - [`default_out_path`] — the conventional pack output path.
//!
//! The wasm hosts (`rut-wasm`, the demo page) mount in memory and
//! offer pkgs by hand — in production they depend on the driver alone,
//! never here. (This crate is a dev-dependency of `rut-wasm`: its
//! tests pack a bundle host-side.)

mod error;
mod home;
mod mem_depot;
mod pack;
mod remote;
mod source;
mod walk;

pub use error::RemoteError;
pub use home::rut_home;
pub use mem_depot::MemDepot;
pub use pack::{
    default_out_path, pack_dir, pack_dir_fetched, pack_dir_opts, pack_dir_opts_fetched,
    pack_dir_opts_with, pack_dir_zip, pack_dir_zip_fetched, pack_dir_zip_with, PackMode,
};
pub use remote::{DepRemote, HttpRemote};
pub use rut_driver::bundle::cache_ext;
pub use source::Disk;
pub use walk::{dir_pkgs, tree_dir, tree_pkg};
