//! The `.rutbundle` container — one module owns the whole format:
//! the container codec ([`container`]), the manifest grammar
//! ([`manifest`]), the entry-key helpers ([`files`]), and the reader
//! (`read`, whose `Layout` is the compiled view — crate internal;
//! `run::Bundle` is the program value the run chain answers).
//!
//! **The module never touches the filesystem.** Everything is pure:
//! bytes in, values out. Packing itself (the directory's reads, the
//! closure compile, the `.rutc` emission) lives in the pack module
//! ([`mod@crate::pack`], the Packer's own half); this module stays
//! compiler-free and FS-free.
//!
//! Format, layout ledger, and load-time checks:
//! `docs/src/reference/bundles.md` (the rut book).

pub mod container;
pub mod files;
pub mod identity;
pub mod manifest;
pub(crate) mod read;
pub mod srczip;

/// The archive mechanics layer — pure zip plumbing over the `zip`
/// crate, no rut knowledge. Private: the public surface of this
/// module stays the format's policy (`write_bundle`/`parse_bundle`).
mod zip;

pub use container::{crc32, parse_bundle, write_bundle, BundleError};
pub use files::{
    bundle_key, cache_ext, entry_rel, read_entry, src_rel, DECL_ROOT_MODULE, MANIFEST_NAME,
    ROOT_MODULE,
};
/// the pin law's arithmetic — the crate's one hasher; its public face
/// is [`EntryMeta`](crate::EntryMeta)'s door and reads
pub(crate) use identity::sha256_hex;
pub use identity::{
    fp16_of, fp16_of_tree, identity, is_identity, mount_name, parse_identity, valid_mount_key,
    DEPS_DIR,
};
pub use manifest::{parse_manifest, valid_spec, Entry, Manifest, ManifestError, PkgType};

pub(crate) use read::{Bundle, GroupKind, Layout};
pub use srczip::{
    read_srczip, rewrite_dev_deps_for_zip, rewrite_for_zip, write_srczip, SrcZipError,
};
