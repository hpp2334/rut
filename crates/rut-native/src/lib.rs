//! The native host half — the real filesystem, the wire, and the env
//! law's one home.
//!
//! The driver (`rut-driver`) is provably pure behind its two seams:
//! no fs, no paths, no net, no env — the project tree reads through
//! the [`Fs`](rut_driver::Fs) seam, the deps through the
//! [`Depot`](rut_driver::Depot) seam, and a directory becomes a
//! program through the packer's one door
//! (`rut_driver::Packer::builder(&fs, &depot)..build()..pack(dir)`,
//! parsed back with `rut_driver::Bundle::parse`). This crate is its
//! counterpart — the host facts and the media:
//!
//! - [`rut_home`] — the env law's one home: `$RUT_HOME`, else
//!   `~/.rut`, else the degenerate `.rut`. The conventional embedder
//!   depot's constructor argument
//!   (`rut_driver::FileDepot::at(&fs, &rut_home())`).
//! - [`Disk`] — the real filesystem, the whole [`Fs`](rut_driver::Fs)
//!   seam's medium (string keys; the UNFOLLOWED listing).
//! - [`MemDepot`] — the closed-world [`Depot`](rut_driver::Depot):
//!   data only, keyed by the lock's own `(name, sha, url)`. There is
//!   no bytes seam — the closed world is a primed depot.
//! - [`HttpRemote`] — the wire (`get_bytes`), install's fetcher:
//!   hard timeouts, redirects, the size cap; it caches nothing (the
//!   store's publish is install's verify-then-rename through the
//!   depot). The `http` feature (default on) arms it.
//! - [`dir_pkgs`] / [`tree_pkg`] / [`tree_dir`] — the toolchain-tree
//!   lane: a package directory — and, recursively, its `[deps]` —
//!   walked as pkgs over an empty closed-world [`MemDepot`] (the
//!   offer lane: the driver's interim walk doors, `read_lock` /
//!   `World::new` / `walk_dir` / `into_loaded` — mount-only, no
//!   compile, no emission; the root's `[dev-deps]` mounts too). The
//!   doors are INTERIM: they seal when this lane's riders (the ~60
//!   fixture/tree sites across the workspace tests) switch to the
//!   Packer (`rut_driver::Packer::builder(&fs, &depot)` packed and
//!   parsed back with `Bundle::parse`), as the sibling examples
//!   already spell.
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
pub use pack::default_out_path;
pub use remote::HttpRemote;
pub use rut_driver::bundle::cache_ext;
pub use source::Disk;
pub use walk::{dir_pkgs, tree_dir, tree_pkg};
