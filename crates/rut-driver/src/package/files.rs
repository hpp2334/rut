//! The package file name constants: the manifest's file name and the
//! root module path. One name each, read by every lane.

/// The manifest's file name — ONE name: a directory is one module and
/// its manifest is `rut.jsonc` (JSONC: comments and trailing commas
/// legal).
pub const MANIFEST_NAME: &str = "rut.jsonc";

/// Every package's root module file — under the package's `src/`
/// shell. Children mount beside the root file, so the whole module
/// tree lives under `src/`.
pub const ROOT_MODULE: &str = "src/index.rut";
