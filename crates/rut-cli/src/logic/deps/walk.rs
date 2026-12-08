//! The ONE closure walk — a project's url-dep rows, manifest order,
//! first-sight url dedupe.
//!
//! One traversal serves every lane: run/pack take a [`UrlDepClosure`]
//! snapshot through [`UrlDepClosure::of`], install drives its per-row resolver
//! as a [`UrlRows`] visitor through [`walk`]. The walk owns
//! canonicalization, the visited/cycle guards, path-dep recursion,
//! manifest order (`[deps]` then `[dev-deps]`), and the url dedupe —
//! no second traversal exists.
//!
//! The identity law: the url is a row's identity, so the FIRST spec in
//! manifest order names it (the lock's `pkg` column — display only).
//! Url deps are leaves; a path row recurses.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::pins;

/// One project's url-dep closure for the run/pack pre-gate: the rows
/// (spec, url — first-sight order, the lock's `pkg` law) plus the root
/// lock's pins (url → [`pins::Pin`]). A malformed lock travels as
/// [`Self::lock_error`] so the gate can refuse with the walk's own
/// message instead of a misleading "not cached".
pub(crate) struct UrlDepClosure {
    /// the closure's url rows in first-sight order — (spec, url)
    pub(crate) rows: Vec<(String, String)>,
    /// the root rut.lock's pins — url → pin row
    pub(crate) pins: BTreeMap<String, pins::Pin>,
    /// the lock could not be parsed (its path-targeted message) —
    /// None when there is no lock or it parses
    pub(crate) lock_error: Option<String>,
}

/// The visitor [`walk`] drives: one call per url row, on its FIRST
/// sight. The visitor's own policy — collect, resolve, refuse.
pub(crate) trait UrlRows {
    fn url_row(&mut self, spec: &str, url: &str) -> Result<(), String>;
}

impl UrlDepClosure {
    /// The url-dep closure pre-gate's snapshot for one project: the
    /// rows, the pins, and the lock's parse state. A walk error (no
    /// manifest, a bad manifest, a cycle) yields EMPTY rows — the
    /// packer diagnoses with its own message; a malformed lock is
    /// captured into `lock_error`.
    pub(crate) fn of(project: &Path) -> UrlDepClosure {
        struct Collect(Vec<(String, String)>);
        impl UrlRows for Collect {
            fn url_row(&mut self, spec: &str, url: &str) -> Result<(), String> {
                self.0.push((spec.to_string(), url.to_string()));
                Ok(())
            }
        }
        let mut collect = Collect(Vec::new());
        let rows = walk(project, &mut collect)
            .map(|()| collect.0)
            .unwrap_or_default();
        let (pins, lock_error) = match pins::read(project) {
            Ok(pins) => (pins, None),
            Err(e) => (BTreeMap::new(), Some(e)),
        };
        UrlDepClosure {
            rows,
            pins,
            lock_error,
        }
    }
}

/// Walk one project's closure: the root manifest + every path-dep
/// manifest's `[deps]`/`[dev-deps]` url rows, url deps are leaves, the
/// recursion depth-first. Each directory is canonicalized once: a hit
/// on the current chain is the loud cycle refusal, a directory already
/// visited (a diamond) is skipped — it visits once. `url_row` is
/// called on the first sight of each url.
pub(crate) fn walk(root: &Path, rows: &mut impl UrlRows) -> Result<(), String> {
    Walker::default().visit(root, rows)
}

#[derive(Default)]
struct Walker {
    /// every directory the walk ever visited — a diamond visits once
    visited: BTreeSet<PathBuf>,
    /// the current depth-first chain — a hit here is a cycle
    stack: Vec<PathBuf>,
    /// every url already handed to the visitor — first sight wins
    seen_urls: BTreeSet<String>,
}

impl Walker {
    fn visit(&mut self, dir: &Path, rows: &mut impl UrlRows) -> Result<(), String> {
        let canonical = dir
            .canonicalize()
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        if self.stack.contains(&canonical) {
            return Err(format!(
                "cyclic use: `{}` is already being scanned for url deps",
                dir.display()
            ));
        }
        if !self.visited.insert(canonical.clone()) {
            return Ok(()); // a diamond: the closure already visited this dir
        }
        self.stack.push(canonical);
        let walked = self.visit_manifest(dir, rows);
        self.stack.pop();
        walked
    }

    fn visit_manifest(&mut self, dir: &Path, rows: &mut impl UrlRows) -> Result<(), String> {
        let manifest = read_manifest(dir)?;
        for table in [&manifest.deps, &manifest.dev_deps] {
            for (spec, desc) in table {
                if let Some(url) = desc.get("url") {
                    if self.seen_urls.insert(url.clone()) {
                        rows.url_row(spec, url)?;
                    }
                } else if let Some(rel) = desc.get("path") {
                    self.visit(&dir.join(rel), rows)?;
                }
            }
        }
        Ok(())
    }
}

/// Read a directory's `rut.jsonc` — the one grammar, the retired-name
/// refusal riding the read (the walk's own texts, spelled host-side:
/// the CLI's keys are real paths).
pub(crate) fn read_manifest(dir: &Path) -> Result<rut_driver::bundle::Manifest, String> {
    let key = dir.join(rut_driver::bundle::MANIFEST_NAME);
    let bytes = match std::fs::read(&key) {
        Ok(bytes) => bytes,
        Err(missing) => {
            let retired = dir.join("rut.json");
            if retired.is_file() {
                return Err(format!(
                    "{} found — the manifest is `{}` (JSONC: comments and \
                     trailing commas legal) since wire 9; re-name the file or re-pack the directory",
                    retired.display(),
                    rut_driver::bundle::MANIFEST_NAME,
                ));
            }
            return Err(format!("cannot read {}: {missing}", key.display()));
        }
    };
    let text = String::from_utf8(bytes).map_err(|_| {
        format!(
            "cannot read {}: stream did not contain valid UTF-8",
            key.display()
        )
    })?;
    rut_driver::bundle::parse_manifest(&text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{scratch, write};

    /// A collecting visitor — the walk's observable output.
    struct Specs(Vec<(String, String)>);

    impl UrlRows for Specs {
        fn url_row(&mut self, spec: &str, url: &str) -> Result<(), String> {
            self.0.push((spec.to_string(), url.to_string()));
            Ok(())
        }
    }

    fn specs(root: &Path) -> Result<Vec<(String, String)>, String> {
        let mut specs = Specs(Vec::new());
        walk(root, &mut specs).map(|()| specs.0)
    }

    /// A cyclic path-dep graph is ONE loud refusal naming the directory
    /// being rescanned — the install lane included (it no longer stops
    /// silently at the visited set).
    #[test]
    fn a_cyclic_path_graph_refuses_loudly() {
        let root = scratch("walk-cycle");
        let app = root.join("app");
        let b = root.join("b");
        write(
            &app,
            "rut.jsonc",
            r#"{"name": "app", "deps": {"b": {"path": "../b"}}}"#,
        );
        write(
            &b,
            "rut.jsonc",
            r#"{"name": "b", "deps": {"app": {"path": "../app"}}}"#,
        );

        let err = specs(&app).expect_err("a cycle refuses");
        assert!(err.starts_with("cyclic use: `"), "{err}");
        assert!(
            err.contains("is already being scanned for url deps"),
            "{err}"
        );
    }

    /// A diamond (two path rows reaching ONE shared dep) visits the
    /// shared directory once: one row, first-sight order, no cycle
    /// false-positive.
    #[test]
    fn a_diamond_visits_the_shared_dep_once() {
        let root = scratch("walk-diamond");
        let app = root.join("app");
        let b = root.join("b");
        let c = root.join("c");
        let shared = root.join("shared");
        write(
            &app,
            "rut.jsonc",
            r#"{"name": "app", "deps": {"b": {"path": "../b"}, "c": {"path": "../c"}, "z": {"url": "https://x/z.zip"}}}"#,
        );
        write(
            &b,
            "rut.jsonc",
            r#"{"name": "b", "deps": {"shared": {"path": "../shared"}}}"#,
        );
        write(
            &c,
            "rut.jsonc",
            r#"{"name": "c", "deps": {"shared": {"path": "../shared"}}}"#,
        );
        write(
            &shared,
            "rut.jsonc",
            r#"{"name": "shared", "deps": {"util": {"url": "https://x/util.zip"}}}"#,
        );

        let rows = specs(&app).expect("a diamond resolves");
        assert_eq!(
            rows,
            vec![
                ("util".to_string(), "https://x/util.zip".to_string()),
                ("z".to_string(), "https://x/z.zip".to_string()),
            ],
            "the shared dep answers once, in first-sight (manifest) order"
        );
    }
}
