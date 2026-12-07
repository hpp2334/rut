//! The source-only package format — one artifact: the source tree. This
//! module owns the manifest grammar ([`manifest`]), the entry-key
//! helpers ([`files`]), the content identity ([`identity`]), and the
//! source-zip transport ([`srczip`]). There is no compiled container:
//! deps ride as source trees, never as an IR artifact.
//!
//! **The module never touches the filesystem.** Everything is pure:
//! bytes in, values out. Packing itself (the directory's reads, the dep
//! closure) lives in the pack module ([`mod@crate::pack`], the Packer's
//! own half); this module stays compiler-free and FS-free.
//!
//! The format, the layout law, and the load-time checks live in
//! `docs/src/reference/bundles.md` (the rut book).

pub mod files;
pub mod identity;
pub mod manifest;
pub mod srczip;

/// The archive mechanics layer — pure zip plumbing over the `zip`
/// crate, no rut knowledge. Private: the source-zip reader and writer
/// ([`srczip`]) are this module's only consumers.
mod zip;

pub use files::{entry_key, src_rel, DECL_ROOT_MODULE, MANIFEST_NAME, ROOT_MODULE};
/// the pin law's arithmetic — the crate's one hasher; its public face
/// is [`EntryMeta`](crate::EntryMeta)'s door and reads
pub(crate) use identity::sha256_hex;
pub use identity::{
    fp16_of_tree, identity, is_identity, mount_name, parse_identity, valid_mount_key, DEPS_DIR,
};
pub use manifest::{parse_manifest, valid_spec, Entry, Manifest, ManifestError, PkgType};
pub use srczip::{read_srczip, rewrite_for_zip, write_srczip, SrcZipError};
