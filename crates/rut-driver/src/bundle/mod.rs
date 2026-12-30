//! The source-only package format — one artifact: the source tree. This
//! module owns the manifest grammar ([`manifest`]), the entry-key
//! helpers ([`files`]), the content identity ([`mod@identity`]), and the
//! source-zip transport ([`srczip`]). There is no compiled container:
//! deps ride as source trees, never as an IR artifact.
//!
//! **The module never touches the filesystem.** Everything is pure:
//! bytes in, values out. Packing itself (the directory's reads, the dep
//! closure) lives in the pack module ([`mod@crate::pack`], the Packer's
//! own half); this module stays compiler-free and FS-free.

pub mod files;
pub mod identity;
pub mod manifest;
pub mod srczip;

/// The zip mechanics layer — pure zip plumbing over the `zip`
/// crate, no rut knowledge. Private: the source-zip reader and writer
/// ([`srczip`]) are this module's only consumers.
mod zip;

pub use files::{entry_key, MANIFEST_NAME, ROOT_MODULE};
/// the pin law's arithmetic — the crate's one hasher; its public face
/// is [`EntryMeta`](crate::EntryMeta)'s door and reads
pub(crate) use identity::sha256_hex;
pub use identity::{
    fp16_of_tree, identity, is_identity, parse_identity, pkg_fp, pkg_fp_with_providers, BadSpec,
    Spec, DEPS_DIR,
};
pub use manifest::{
    check_pkg_name, parse_manifest, parse_manifest_engine, parse_manifest_named, render_manifest,
    url_origin, valid_pkg_name, valid_registry_origin, valid_version, valid_version_request,
    version_satisfies, Builtin, HostProviders, Manifest, ManifestError, ProviderDecl, ProviderKind,
};
pub use srczip::{read_srczip, rewrite_for_zip, write_srczip, SrcZipError};
