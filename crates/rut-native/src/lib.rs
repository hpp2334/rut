//! The native host half — the real filesystem, the wire, and the env
//! law's one home.
//!
//! The driver (`rut-driver`) is provably pure behind its two seams:
//! no fs, no paths, no net, no env — the project tree reads through
//! the [`Fs`](rut_driver::Fs) seam, the deps through the
//! [`Depot`](rut_driver::Depot) seam, and a directory becomes a
//! program through the packer's one door
//! (`rut_driver::Packer::builder(&fs, &depot)..build()..pack(&root)`,
//! parsed back with `rut_driver::Bundle::parse`). This crate is its
//! counterpart — the host facts and the media:
//!
//! - [`rut_home`] — the env law's one home: `$RUT_HOME`, else
//!   `~/.rut`, else the degenerate `.rut`; [`rut_home_key`] resolves it
//!   once to a rooted [`rut_driver::Key`] for
//!   `rut_driver::FileDepot::at(&mut fs, &home)`.
//! - [`resolve_cwd`] — the OS path → rooted [`rut_driver::Key`]
//!   boundary (`Packer::pack` takes a `&Key`).
//! - [`Disk`] — the real filesystem, the whole [`Fs`](rut_driver::Fs)
//!   seam's medium (rooted keys; the UNFOLLOWED listing).
//! - [`MemDepot`] — the closed-world [`Depot`](rut_driver::Depot):
//!   data only, keyed by the lock's own `(name, sha, url)`. There is
//!   no bytes seam — the closed world is a primed depot.
//! - [`HttpRemote`] — the wire (`get_bytes`), install's fetcher:
//!   hard timeouts, redirects, the size cap; it caches nothing (the
//!   store's publish is install's verify-then-rename through the
//!   depot). The `http` feature (default on) arms it.
//! - [`pack_dir`] — a package directory's SOURCE ZIP bytes (the one
//!   packer over the real filesystem; what a package crate embeds and
//!   `rut publish` uploads).
//! - [`embed_zip`] — a BUILD script's door: `pack_dir` written to
//!   `$OUT_DIR/<name>.zip` with `rerun-if-changed` armed (the lane a
//!   package crate's `build.rs` and a filesystem-less host's build
//!   script ride)
//! - [`dir_pkgs`] — a package directory — and, recursively, its
//!   `[deps]` — walked as pkgs (the offer lane: a mount-only yield —
//!   source and host bodies, no compile, no emission — exactly the
//!   shape a hand-mounted world composes against; the root's
//!   `[dev-deps]` mounts too). [`dir_pkgs`] rides the
//!   driver's Packer — the source pack stages the closure
//!   without compiling over an empty closed-world [`MemDepot`], and
//!   `rut_driver::Bundle::parse` answers the program value.
//! - [`default_out_path`] — the conventional pack output path.
//!
//! The wasm hosts (`rut-wasm`, the demo page) mount in memory and
//! offer pkgs by hand — in production they depend on the driver alone,
//! never here. (This crate is a dev-dependency of `rut-wasm` — its
//! tests pack a bundle host-side — and a BUILD dependency of the hosts
//! that embed pure-rut packages: `rut-wasm`, the bench probe, `rgh`;
//! a build script runs on the host and links nothing into the wasm.)

mod error;
mod home;
mod mem_depot;
mod pack;
mod remote;
mod source;
mod walk;

pub use error::RemoteError;
pub use home::{rut_home, rut_home_key};
pub use mem_depot::MemDepot;
pub use pack::default_out_path;
pub use remote::{HttpRemote, HttpReply};
pub use source::{resolve_cwd, Disk};
pub use walk::{dir_pkgs, embed_zip, pack_dir};
