//! Entry-key helpers over in-memory values: normalizing source-zip and
//! depot entry names, and the manifest's file name. Same input ⇒ same
//! bytes; the collectors only ever read manifest-named paths, never
//! list directories. The file-reading half (a directory's `rut.jsonc`,
//! a package's source file set, the output-path suggestion) lives in
//! rut-native — the native host's crate. `src_rel` — the `entry.type`
//! path normalizer — is one home lower (the pure compiler's manifest
//! data; the staged rows' entry reads it), re-exported here so the
//! crate's `bundle::src_rel` spelling holds.

/// The manifest's file name — ONE name, no fallback lane: a directory
/// is one module and its manifest is `rut.jsonc` (JSONC: comments and
/// trailing commas legal). A directory still holding the retired
/// `rut.json` gets the pointed refusal (rut-native's reader).
pub const MANIFEST_NAME: &str = "rut.jsonc";

/// The lib pkg's root module file — under the package's `src/` shell.
/// Children mount beside the root file, so the whole module tree lives
/// under `src/`.
pub const ROOT_MODULE: &str = "src/mod.rut";

/// The host pkg's default root surface file — the lib root d-flavored
/// (`mod.d.rut` remains the child file name and the archive's
/// canonical root name).
pub const DECL_ROOT_MODULE: &str = "src/mod.d.rut";

pub use rut_compiler::manifest::src_rel;

/// Entry-key normalization: `./x.rut` → `x.rut`; anything reaching
/// outside the source-zip root is refused (entries are zip-relative).
/// The one door for source-zip and depot tree keys.
pub fn entry_key(rel: &str) -> Result<String, String> {
    let key = rel.strip_prefix("./").unwrap_or(rel);
    if key.starts_with('/') || key.split('/').any(|p| p == "..") {
        return Err(format!(
            "source-zip entry `{rel}` escapes the source-zip root"
        ));
    }
    Ok(key.to_string())
}
