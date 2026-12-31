//! The source-only package transport — one artifact: the source tree.
//! This module owns the entry-key helpers ([`entry_key`]), the
//! source-zip transport ([`srczip`]), and the crate-internal load of
//! archive entries into staged package rows (`load`). There is no
//! compiled container: deps ride as source trees, never as an IR
//! artifact. The package contract itself (manifest, lock, identity,
//! file names, provider files) lives in the `package` module and
//! re-exports at the crate root.
//!
//! **The module never touches the filesystem.** Everything is pure:
//! bytes in, values out. Packing itself (the directory's reads, the dep
//! closure) lives in the pack module ([`mod@crate::pack`], the Packer's
//! own half); this module stays compiler-free and FS-free.

pub(crate) mod entry;
pub(crate) mod load;
pub mod srczip;

/// The zip mechanics layer — pure zip plumbing over the `zip`
/// crate, no rut knowledge. Private: the source-zip reader and writer
/// ([`srczip`]) are this module's only consumers.
mod zip;

pub use entry::entry_key;
pub use srczip::{
    read_srczip, rewrite_dev_deps_for_zip, rewrite_for_zip, write_srczip, SrcZipError,
};

// The package model's parsed module model and module-discovery helpers
// are public through this module for the LSP/loader consumers (module path
// arithmetic itself stays in `rut-compiler::ModuleEdges`).
pub use crate::package::module::{
    own_edge_sites, own_edges, resolve_graph, stage_children, MidMiss, ModuleText, ParsedModule,
    SpecEdge, SpecLookup, StagedModules,
};
