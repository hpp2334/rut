//! rut.lock — the pin ledger beside a walk root's `rut.jsonc`. One
//! lock per root; the url rows a walk collects are pinned HERE, not in
//! the manifest (the `deps` url rows lost their `sha256` — the key is
//! retired from the descriptor grammar).
//!
//! The file is MACHINE-GENERATED (`rut install`) and byte-
//! deterministic: rows sorted by url, fixed field order
//! (`pkg`[/`version`]/`url`/`sha256`), 2-space indent, the header comment, a
//! trailing newline — the same closure renders the same bytes, so the
//! file diffs cleanly and commits without churn. The url is the
//! identity (the fetch key); `pkg` is display-only (the first spec in
//! collect order that named the url): the same name under two urls is
//! two rows, the same url under two names is one.
//!
//! Parsing goes through the manifest's JSONC front stage
//! (`jsonc::strip`, the position law lives there) — comments and
//! trailing commas are legal, so hand-edits still load — then
//! `serde_json`, then the value laws, PATH-TARGETED like the
//! manifest's: `deps[1].sha256: must be 64 hex digits…`, hex stored
//! lowercase (uppercase input normalizes), a duplicate url across rows
//! refused, `format` must be `"rutlock"`, `format_version` must be the
//! exact known version. Unknown keys ride — forward compatibility, the
//! manifest's rule.

use std::collections::BTreeSet;

use serde_json::Value;
use thiserror::Error;

use crate::bundle::manifest::jsonc::strip;
use crate::bundle::manifest::walk::syntax_error;

/// The only format spell the grammar knows.
pub const FORMAT: &str = "rutlock";

/// The only format_version the grammar knows — an exact match, the
/// same forward-compat story as every versioned key: a NEW version
/// refuses loudly until this grammar learns it.
pub const FORMAT_VERSION: u64 = 2;

/// A malformed rut.lock — [`ManifestError`]'s twin: a load error,
/// never a runtime trap; one line, path-targeted.
///
/// [`ManifestError`]: crate::bundle::manifest::ManifestError
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct LockError(pub String);

/// One lock row: the url is the identity, the sha256 is the law at
/// the mount door, and `pkg` is display-only (the first spec in
/// collect order that named the url — never the fetch key). A registry
/// row carries its resolved exact `version`; a direct url row has none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockRow {
    pub pkg: String,
    pub version: Option<String>,
    pub url: String,
    pub sha256: String,
}

/// A parsed rut.lock — the rows exactly as the file lists them
/// ([`render_lock`] is what sorts by url).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LockFile {
    deps: Vec<LockRow>,
}

impl LockFile {
    /// Assemble a lock from collected rows — the `rut install` side
    /// (the walk's closure, deduped by url). Rendering sorts by url;
    /// the rows' order here is not load-bearing.
    pub fn from_rows(rows: Vec<LockRow>) -> Self {
        Self { deps: rows }
    }

    /// The rows, in file order.
    pub fn deps(&self) -> &[LockRow] {
        &self.deps
    }
}

/// The "found X" text of the value refusals: the value as JSON spells
/// it, or `nothing` when the key is absent.
fn found(value: Option<&Value>) -> String {
    match value {
        Some(v) => v.to_string(),
        None => "nothing".into(),
    }
}

/// Parse the lock: **JSONC** syntax (comments + trailing commas,
/// stripped before the parser sees them — the positions never move),
/// then standard JSON (`serde_json`), then the value laws. Syntax
/// errors keep the `line N:` prefix (the ORIGINAL file's line); the
/// value laws are path-targeted.
pub fn parse_lock(text: &str) -> Result<LockFile, LockError> {
    let plain = strip(text);
    let root: Value =
        serde_json::from_str(&plain).map_err(|e| LockError(syntax_error(&e).to_string()))?;
    let Some(root) = root.as_object() else {
        return Err(LockError("rut.lock: expected a JSON object".into()));
    };
    // the format gates: an exact spell and an exact version — the
    // lock is machine-generated, so anything else is a hand-edit or a
    // future file this grammar must refuse loudly, not misread
    match root.get("format") {
        Some(Value::String(s)) if s == FORMAT => {}
        other => {
            return Err(LockError(format!(
                "format: expected '{FORMAT}', found {}",
                found(other)
            )));
        }
    }
    match root.get("format_version").and_then(Value::as_u64) {
        Some(FORMAT_VERSION) => {}
        Some(other) => {
            return Err(LockError(format!(
                "format_version: expected {FORMAT_VERSION}, found {other}"
            )));
        }
        None => {
            return Err(LockError(format!(
                "format_version: expected an integer, found {}",
                found(root.get("format_version"))
            )));
        }
    }
    let Some(rows) = root.get("deps").and_then(Value::as_array) else {
        return Err(LockError(format!(
            "deps: expected an array, found {}",
            found(root.get("deps"))
        )));
    };
    let mut out = Vec::with_capacity(rows.len());
    let mut seen = BTreeSet::new();
    for (i, row) in rows.iter().enumerate() {
        let path = format!("deps[{i}]");
        let Some(obj) = row.as_object() else {
            return Err(LockError(format!(
                "{path}: expected an object, found {}",
                found(Some(row))
            )));
        };
        // the known fields; every other key rides (forward
        // compatibility, the manifest's rule)
        let pkg = field_string(&path, obj, "pkg")?;
        let version = match obj.get("version") {
            None => None,
            Some(v) => {
                let Some(text) = v.as_str() else {
                    return Err(LockError(format!(
                        "{path}: expected a string for 'version'"
                    )));
                };
                if !crate::bundle::manifest::valid_version(text) {
                    return Err(LockError(format!(
                        "{path}: version '{text}' is not a canonical x.y.z release version — three non-negative integers in 0..=4294967295, no leading zeros"
                    )));
                }
                Some(text.to_string())
            }
        };
        let url = field_string(&path, obj, "url")?;
        // the url is the identity: one url, one row — a duplicate is
        // a corrupt or hand-mangled lock, refused at parse
        if !seen.insert(url.clone()) {
            return Err(LockError(format!(
                "{path}: url '{url}' appears twice — the url is the identity: one url, one row"
            )));
        }
        let sha256 = pin(&path, obj)?;
        out.push(LockRow {
            pkg,
            version,
            url,
            sha256,
        });
    }
    Ok(LockFile { deps: out })
}

/// A row's string field — the diagnostic names the row's path and the
/// key (`deps[1]: expected a string for 'pkg'`), the manifest's
/// `expect_field_string` shape.
fn field_string(
    path: &str,
    obj: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<String, LockError> {
    let Some(v) = obj.get(key) else {
        return Err(LockError(format!("{path}: missing '{key}'")));
    };
    match v.as_str() {
        Some(s) => Ok(s.to_string()),
        None => Err(LockError(format!("{path}: expected a string for '{key}'"))),
    }
}

/// The row's pin: exactly 64 hex digits, stored LOWERCASE — the law
/// the mount door compares the fetched bytes' hash against
/// (byte-exact, so the parse normalizes first).
fn pin(path: &str, obj: &serde_json::Map<String, Value>) -> Result<String, LockError> {
    let v = field_string(path, obj, "sha256")?;
    if v.len() != 64 || !v.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(LockError(format!(
            "{path}.sha256: must be 64 hex digits, found '{v}'"
        )));
    }
    Ok(v.to_ascii_lowercase())
}

/// Render the lock: the header comment, the format gates, the rows
/// sorted by url — each row one line, fields in the fixed order
/// `pkg`/`version`/`url`/`sha256` for registry rows and
/// `pkg`/`url`/`sha256` for direct rows, the pkg and url columns aligned,
/// 2-space indent, trailing newline. Deterministic: the same closure
/// renders byte-identical text.
pub fn render_lock(lock: &LockFile) -> String {
    let mut rows: Vec<&LockRow> = lock.deps.iter().collect();
    rows.sort_by(|a, b| a.url.cmp(&b.url));
    // the aligned columns: each token is quoted and comma-carrying, so
    // a column's pad is the widest content plus the quotes and comma
    let pkg_w = rows.iter().map(|r| r.pkg.len() + 3).max().unwrap_or(0);
    let url_w = rows.iter().map(|r| r.url.len() + 3).max().unwrap_or(0);
    let ver_w = rows
        .iter()
        .filter_map(|r| r.version.as_deref())
        .map(|v| v.len() + 3)
        .max()
        .unwrap_or(0);
    let mut out = String::from(
        "// rut.lock — generated by `rut install`; commit it. Rows sorted by url;\n\
         // the sha256 is law at the mount door on every load.\n\
         {\n\
         \x20 \"format\": \"rutlock\",\n\
         \x20 \"format_version\": 2,\n",
    );
    if rows.is_empty() {
        out.push_str("  \"deps\": []\n");
    } else {
        out.push_str("  \"deps\": [\n");
        let last = rows.len() - 1;
        for (i, row) in rows.iter().enumerate() {
            let comma = if i == last { "" } else { "," };
            match &row.version {
                Some(version) => out.push_str(&format!(
                    "    {{ \"pkg\": {:<pw$} \"version\": {:<vw$} \"url\": {:<uw$} \"sha256\": \"{}\" }}{comma}\n",
                    format!("\"{}\",", row.pkg),
                    format!("\"{}\",", version),
                    format!("\"{}\",", row.url),
                    row.sha256,
                    comma = comma,
                    pw = pkg_w,
                    vw = ver_w,
                    uw = url_w,
                )),
                None => out.push_str(&format!(
                    "    {{ \"pkg\": {:<pw$} \"url\": {:<uw$} \"sha256\": \"{}\" }}{comma}\n",
                    format!("\"{}\",", row.pkg),
                    format!("\"{}\",", row.url),
                    row.sha256,
                    comma = comma,
                    pw = pkg_w,
                    uw = url_w,
                )),
            }
        }
        out.push_str("  ]\n");
    }
    out.push('}');
    out.push('\n');
    out
}
