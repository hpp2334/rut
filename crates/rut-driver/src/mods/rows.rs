//! The `rut.mods` rows codec — the bundle envelope's additive
//! section: a package's module set as path-keyed source rows, written
//! at pack and mounted (declaration-driven) at load.

use std::collections::BTreeMap;

use rut_ast::parser::Mode;
use rut_ast::Vis;

use super::edges::{mount_mod_children, ChildLookup, MidMiss};

/// The bundle entry that carries a package's module rows — the
/// additive envelope section (`<pkg>/rut.mods` for a dep group).
pub(crate) const ROWS_NAME: &str = "rut.mods";

/// One mounted file module (a `mod` child). The root file never rides
/// here — it is the pkg's body text; this map holds the tree's
/// children keyed by mod path (`"layout"`, `"layout/grid"`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModSource {
    /// mod path relative to the pkg root — bare `[a-zA-Z0-9_]+`
    /// segments joined with `/`, never empty (the root is the body)
    pub path: String,
    /// the declaring edge's visibility (`mod` vs `pub mod`) — carried
    /// faithfully; the crossing gate itself is phase 3
    pub vis: Vis,
    /// the file's text
    pub text: String,
    /// the file's ROOT-RELATIVE path — the record the lane lays down
    /// where it mounts the file: the file lane from the found file's
    /// path relative to the root file's directory (`imp.rut`,
    /// `m/a/b.rut`, `imp/mod.rut`), the zip
    /// lane by stripping the source prefix; the rows/bundle/in-memory
    /// lanes keep the directory form (`<path>/mod.rut`). The display
    /// law ([`rut_lir::check::display`]) answers it verbatim.
    pub file: String,
}

// ---------------------------------------------------------------------
// the `rut.mods` rows codec (the additive envelope section)
// ---------------------------------------------------------------------

/// Serialize a package's module rows: one JSON object, mod path →
/// source text, `""` = the pkg's own source (the assembled root).
/// Key order is sorted (serde's BTreeMap-backed object) — same tree ⇒
/// same bytes, the pack determinism law.
pub(crate) fn rows_json(root_text: &str, mods: &BTreeMap<String, ModSource>) -> String {
    let mut map = serde_json::Map::new();
    map.insert(
        String::new(),
        serde_json::Value::String(root_text.to_string()),
    );
    for (path, m) in mods {
        map.insert(path.clone(), serde_json::Value::String(m.text.clone()));
    }
    serde_json::Value::Object(map).to_string()
}

/// Parse a rows entry: the root text (`""`) plus the child rows keyed
/// by mod path. Malformed keys and shapes are loud, naming the entry.
/// Parse a `rut.mods` rows payload — the grammar IS the record
/// constructor: the root row plus one MOUNTED child per row (the
/// declaration-driven mount over the payload itself — the vis read off
/// its own declaring edge, the directory-form record), ready for
/// [`crate::program::PkgBuilder::children`]. A carried row no
/// declaration declares refuses here, naming the fix. The lib body
/// tree's flavor (`mod.rut`); the Decl flavor rides the walk's own
/// internals.
pub fn parse_rows(text: &str) -> Result<(String, BTreeMap<String, ModSource>), String> {
    let (root, rows) = parse_rows_text(text)?;
    // the codec's wire door: no ledger rides it (the sealed wire has
    // no ledger section) — a declared-but-missing row mounts childless
    // and the compile's use-site miss is the loud half
    let mounted = mount_rows(&root, &rows, Mode::Impl, "mod.rut", &mut |_| {})?;
    Ok((root, mounted))
}

/// The rows codec's raw face — the grammar checks only (crate
/// internal: the two-flavor mount lanes stage their own flavor over
/// these rows).
pub(crate) fn parse_rows_text(text: &str) -> Result<(String, BTreeMap<String, String>), String> {
    let bad = |msg: String| format!("{ROWS_NAME}: {msg}");
    let value: serde_json::Value = serde_json::from_str(text).map_err(|e| bad(e.to_string()))?;
    let obj = value
        .as_object()
        .ok_or_else(|| bad("expected a JSON object of module rows — `\"\": \"<root source>\"` plus one row per child".to_string()))?;
    let mut root = None;
    let mut rows = BTreeMap::new();
    for (k, v) in obj {
        let text = v
            .as_str()
            .ok_or_else(|| bad(format!("`{k}` — expected the module's source text")))?;
        if k.is_empty() {
            root = Some(text.to_string());
            continue;
        }
        if !valid_mod_path(k) {
            return Err(bad(format!(
                "`{k}` is not a module path — bare `[a-zA-Z0-9_]+` segments joined with `/`"
            )));
        }
        rows.insert(k.clone(), text.to_string());
    }
    let root = root.ok_or_else(|| {
        bad(
            "no `\"\"` row — the root module's source is missing (re-pack the directory)"
                .to_string(),
        )
    })?;
    Ok((root, rows))
}

/// A mod path: bare `[a-zA-Z0-9_]+` segments joined with `/` — the
/// same charset package names speak, per segment.
fn valid_mod_path(path: &str) -> bool {
    !path.is_empty() && path.split('/').all(crate::bundle::valid_spec)
}

/// Mount the mod tree a rows set carries: the same declaration-driven
/// core the FS lane runs, over the row keys (a missing row is the
/// recorded mid-edit miss; rows cannot alias, so the cycle guard keys
/// on the path itself). The flavor rides the caller — a lib body tree
/// speaks Impl and names `mod.rut`, a host surface tree speaks Decl
/// and names `mod.d.rut`. A row NOTHING declares is refused —
/// declarations are the graph, even inside a bundle.
pub(crate) fn mount_rows(
    root_text: &str,
    rows: &BTreeMap<String, String>,
    mode: Mode,
    child_file: &str,
    miss: &mut dyn FnMut(MidMiss),
) -> Result<BTreeMap<String, ModSource>, String> {
    let mut read = |parent: &str, name: &str| -> Result<ChildLookup, String> {
        let child = if parent.is_empty() {
            name.to_string()
        } else {
            format!("{parent}/{name}")
        };
        match rows.get(&child) {
            // rows are keyed by LOGICAL mod path — the physical path is
            // unknowable here, so the directory form's record stands in
            // (bundles are directory-form)
            Some(text) => Ok(ChildLookup::Found {
                text: text.clone(),
                canon: child.clone(),
                file: format!("{child}/{child_file}"),
            }),
            None => Ok(ChildLookup::Missing),
        }
    };
    let mounted = mount_mod_children(
        root_text,
        "\u{0}rows-root",
        mode,
        child_file,
        &mut read,
        miss,
    )?;
    if mounted.len() != rows.len() {
        for path in rows.keys() {
            if !mounted.contains_key(path) {
                let (parent, name) = match path.rsplit_once('/') {
                    Some((p, n)) => (p.to_string(), n.to_string()),
                    None => (String::new(), path.clone()),
                };
                let mounted = mounted.get(&parent).map(|m| m.file.as_str());
                let parent_file = mounted.or(if parent.is_empty() {
                    Some(child_file)
                } else {
                    None
                });
                return Err(format!(
                    "{ROWS_NAME}: `{path}/{child_file}` is carried but no `mod {name};` declares it — \
                     declarations are the graph: spell `mod {name};` in {} (re-pack the directory)",
                    rut_lir::check::display(&parent, parent_file),
                ));
            }
        }
    }
    Ok(mounted)
}
