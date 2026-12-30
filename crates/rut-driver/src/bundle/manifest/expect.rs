//! The typed-value laws: what a key's value must BE. Type mismatches
//! are PATH-TARGETED — the diagnostic names the key's path (`name`,
//! `entry` + the key, `deps.gen`) instead of a line; only the JSON
//! syntax layer keeps a located `line:col:` prefix.

use super::jsonc::JNode;
use super::ManifestError;

// ---- the typed values: the laws the manifest itself owns. A type
// mismatch names the key's path (the plan's `entry: expected a string
// for 'lib'` shape); the JSON spellings are the parser's business,
// not the laws'. ----

/// A top-level `key = "string"` value — the key IS the path.
pub(super) fn expect_string(path: &str, value: &JNode) -> Result<String, ManifestError> {
    match value.as_str() {
        Some(s) => Ok(s.to_string()),
        None => Err(ManifestError::new(format!(
            "{path}: expected a string, found {}",
            value.raw()
        ))),
    }
}

/// A string field inside a table — the diagnostic names the TABLE's
/// path and the key (`style: expected a string for 'indent'`).
pub(super) fn expect_field_string(
    table: &str,
    key: &str,
    value: &JNode,
) -> Result<String, ManifestError> {
    match value.as_str() {
        Some(s) => Ok(s.to_string()),
        None => Err(ManifestError::new(format!(
            "{table}: expected a string for '{key}'"
        ))),
    }
}
