//! rut.lock — the pin ledger beside a walk root's `rut.jsonc`. One
//! lock per root; the url rows a walk collects are pinned HERE, not in
//! the manifest (the `deps` url rows lost their `sha256` — the key is
//! retired from the descriptor grammar).
//!
//! The file is MACHINE-GENERATED (`rut install`) and byte-
//! deterministic: rows sorted by url, fixed field order
//! (`pkg`[/`version`]/`url`/`sha256`), 2-space indent, the header comment, a
//! trailing newline — the same closure renders the same bytes, so the
//! file diffs cleanly and commits without churn. The url is the fetch
//! key; `pkg` is the package identity — one url has one package name
//! in a closure, and the manifest dep key, the lock row's `pkg`, and
//! the archive name must agree (the walk and install lanes own the
//! identity cross-check; this grammar parses and carries the field).
//!
//! Parsing goes through the manifest's one located JSONC parser
//! (`bundle::manifest::jsonc`) — comments and trailing commas are
//! legal, so hand-edits still load; duplicate object keys in any
//! object are refused at the second key span alongside the value law's
//! duplicate-url refusal. Syntax/duplicate diagnostics carry the file
//! path, 1-based line and 1-based column for the named door
//! (`path:line:col: msg`) and `line:col: msg` for the unnamed in-memory
//! door; the value laws are PATH-TARGETED like the manifest's:
//! `deps[1].sha256: must be 64 hex digits…`, hex stored lowercase
//! (uppercase input normalizes), a duplicate url across rows refused,
//! `format` must be `"rutlock"`, `format_version` must be the exact
//! known version. Unknown keys ride — forward compatibility, the
//! manifest's rule.

use std::collections::BTreeSet;

use crate::bundle::manifest::jsonc::{self, JMember, JNode};

/// The only format spell the grammar knows.
pub const FORMAT: &str = "rutlock";

/// The only format_version the grammar knows — an exact match, the
/// same forward-compat story as every versioned key: a NEW version
/// refuses loudly until this grammar learns it.
pub const FORMAT_VERSION: u64 = 2;

/// A malformed rut.lock — [`ManifestError`]'s twin: a load error,
/// never a runtime trap. It carries one diagnostic: an optional file
/// `path`, optional 1-based `line` and `column` (present for syntax and
/// duplicate-key refusals), and the message; the display is
/// `path:line:col: msg` / `line:col: msg` / `path: msg` / `msg` by the
/// same rule as [`ManifestError`].
///
/// [`ManifestError`]: crate::bundle::manifest::ManifestError
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockError {
    pub path: Option<String>,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub message: String,
}

impl LockError {
    /// Build a path-targeted lock error (no location).
    pub fn new(message: impl Into<String>) -> LockError {
        LockError {
            path: None,
            line: None,
            column: None,
            message: message.into(),
        }
    }

    fn located(path: Option<&str>, text: &str, err: jsonc::JsoncError) -> LockError {
        let (line, column) = jsonc::line_col(text, err.offset);
        LockError {
            path: path.map(str::to_string),
            line: Some(line),
            column: Some(column),
            message: err.message,
        }
    }

    fn with_path(mut self, path: Option<&str>) -> LockError {
        if self.path.is_none() {
            self.path = path.map(str::to_string);
        }
        self
    }
}

impl std::fmt::Display for LockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&jsonc::render_diagnostic(
            self.path.as_deref(),
            self.line,
            self.column,
            &self.message,
        ))
    }
}

impl std::error::Error for LockError {}

/// One lock row: the url is the fetch key, the sha256 is the law at
/// the mount door, and `pkg` is the package identity (the manifest dep
/// key / archive name; the walk and install lanes cross-check it). A
/// registry row carries its resolved exact `version`; a direct url row
/// has none.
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
fn found(value: Option<&JNode>) -> String {
    match value {
        Some(v) => v.raw(),
        None => "nothing".into(),
    }
}

/// The member value of an object row by key (duplicates never reach the
/// tree — the located parser refuses them).
fn field<'a>(obj: &'a [JMember], key: &str) -> Option<&'a JNode> {
    obj.iter().find(|m| m.key == key).map(|m| &m.value)
}

/// Parse an in-memory lock: **JSONC** syntax through the one located
/// parser, then the value laws. Syntax errors render `line:col: msg`;
/// the value laws are path-targeted.
pub fn parse_lock(text: &str) -> Result<LockFile, LockError> {
    parse_lock_lane(text, None)
}

/// Parse a lock read from `path`: identical to [`parse_lock`] except
/// every diagnostic prefixes `path:`, and located syntax/duplicate
/// errors carry the file's 1-based line and column
/// (`path:line:col: msg`).
pub fn parse_lock_named(path: &str, text: &str) -> Result<LockFile, LockError> {
    parse_lock_lane(text, Some(path))
}

fn parse_lock_lane(text: &str, path: Option<&str>) -> Result<LockFile, LockError> {
    let tree = jsonc::parse(text, "rut.lock").map_err(|e| LockError::located(path, text, e))?;
    parse_lock_tree(&tree).map_err(|e| e.with_path(path))
}

fn parse_lock_tree(root: &JNode) -> Result<LockFile, LockError> {
    let Some(obj) = root.as_object() else {
        return Err(LockError::new("rut.lock: expected a JSON object"));
    };
    // the format gates: an exact spell and an exact version — the
    // lock is machine-generated, so anything else is a hand-edit or a
    // future file this grammar must refuse loudly, not misread
    match field(obj, "format") {
        Some(v) if v.as_str() == Some(FORMAT) => {}
        other => {
            return Err(LockError::new(format!(
                "format: expected '{FORMAT}', found {}",
                found(other)
            )));
        }
    }
    match field(obj, "format_version").and_then(JNode::as_u64) {
        Some(FORMAT_VERSION) => {}
        Some(other) => {
            return Err(LockError::new(format!(
                "format_version: expected {FORMAT_VERSION}, found {other}"
            )));
        }
        None => {
            return Err(LockError::new(format!(
                "format_version: expected an integer, found {}",
                found(field(obj, "format_version"))
            )));
        }
    }
    let deps_value = field(obj, "deps");
    let Some(rows) = deps_value.and_then(JNode::as_array) else {
        return Err(LockError::new(format!(
            "deps: expected an array, found {}",
            found(deps_value)
        )));
    };
    let mut out = Vec::with_capacity(rows.len());
    let mut seen = BTreeSet::new();
    for (i, row) in rows.iter().enumerate() {
        let path = format!("deps[{i}]");
        let Some(obj) = row.as_object() else {
            return Err(LockError::new(format!(
                "{path}: expected an object, found {}",
                found(Some(row))
            )));
        };
        // the known fields; every other key rides (forward
        // compatibility, the manifest's rule)
        let pkg = field_string(&path, obj, "pkg")?;
        let version = match field(obj, "version") {
            None => None,
            Some(v) => {
                let Some(text) = v.as_str() else {
                    return Err(LockError::new(format!(
                        "{path}: expected a string for 'version'"
                    )));
                };
                if !crate::bundle::manifest::valid_version(text) {
                    return Err(LockError::new(format!(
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
            return Err(LockError::new(format!(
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
fn field_string(path: &str, obj: &[JMember], key: &str) -> Result<String, LockError> {
    let Some(v) = field(obj, key) else {
        return Err(LockError::new(format!("{path}: missing '{key}'")));
    };
    match v.as_str() {
        Some(s) => Ok(s.to_string()),
        None => Err(LockError::new(format!(
            "{path}: expected a string for '{key}'"
        ))),
    }
}

/// The row's pin: exactly 64 hex digits, stored LOWERCASE — the law
/// the mount door compares the fetched bytes' hash against
/// (byte-exact, so the parse normalizes first).
fn pin(path: &str, obj: &[JMember]) -> Result<String, LockError> {
    let v = field_string(path, obj, "sha256")?;
    if v.len() != 64 || !v.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(LockError::new(format!(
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
