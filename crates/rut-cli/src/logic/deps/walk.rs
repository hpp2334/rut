//! The ONE closure walk — a project's url and registry dep rows,
//! manifest order, first-sight url dedupe.
//!
//! One traversal serves every lane: run/pack take a `UrlDepClosure`
//! snapshot through `UrlDepClosure::of`, install drives its per-row resolver
//! as a [`UrlRows`] visitor through [`walk`]. The walk owns
//! canonicalization, the visited/cycle guards, path-dep recursion,
//! manifest order (`[deps]` then `[dev-deps]`), and the url/registry
//! dedupe — no second traversal exists.
//!
//! The identity law: the url is a row's identity, so the FIRST spec in
//! manifest order names it (the lock's `pkg` column — display only).
//! Url and registry deps are leaves; a path row recurses.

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

/// The visitor [`walk`] drives: one call per dep row, on its FIRST
/// sight. The visitor's own policy — collect, resolve, refuse.
pub trait UrlRows {
    fn url_row(&mut self, spec: &str, url: &str) -> Result<(), String>;
    /// One registry row: the manifest's top-level origin, the package
    /// key, and the requested alias (`x.y.z`/`x.y`/`x`/`latest`).
    fn registry_row(&mut self, _spec: &str, registry: &str, request: &str) -> Result<(), String> {
        Err(format!(
            "registry dep `{_spec}` ({registry} version `{request}`) needs the install resolver"
        ))
    }
}

impl UrlDepClosure {
    /// The url-dep closure pre-gate's snapshot for one project: the
    /// rows, the pins, and the lock's parse state. A walk error (no
    /// manifest, a bad manifest, a cycle) yields EMPTY rows — the
    /// packer diagnoses with its own message; a malformed lock is
    /// captured into `lock_error`.
    pub(crate) fn of(project: &Path) -> UrlDepClosure {
        struct Collect {
            urls: Vec<(String, String)>,
            registries: Vec<(String, String, String)>,
        }
        impl UrlRows for Collect {
            fn url_row(&mut self, spec: &str, url: &str) -> Result<(), String> {
                self.urls.push((spec.to_string(), url.to_string()));
                Ok(())
            }
            fn registry_row(
                &mut self,
                spec: &str,
                registry: &str,
                request: &str,
            ) -> Result<(), String> {
                self.registries
                    .push((spec.to_string(), registry.to_string(), request.to_string()));
                Ok(())
            }
        }
        let mut collect = Collect {
            urls: Vec::new(),
            registries: Vec::new(),
        };
        let walked = walk(project, &mut collect);
        let (mut rows, mut registries) = match walked {
            Ok(()) => (collect.urls, collect.registries),
            Err(_) => (Vec::new(), Vec::new()),
        };
        let (pins, lock_error) = match pins::read(project) {
            Ok(pins) => (pins, None),
            Err(e) => (BTreeMap::new(), Some(e)),
        };
        // registry rows resolve to their locked pinned URL ONLY (never
        // metadata): the gate asks whether that exact entry is cached.
        for (spec, registry, request) in registries.drain(..) {
            let url = match pins::find_registry(&pins, &spec, &registry, &request) {
                Some((url, _pin)) => url,
                None => {
                    format!("registry {registry} version `{request}` (no satisfying rut.lock pin)")
                }
            };
            if !rows.iter().any(|(_, existing)| existing == &url) {
                rows.push((spec, url));
            }
        }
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
pub fn walk(root: &Path, rows: &mut impl UrlRows) -> Result<(), String> {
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
    /// every (spec, registry, request) registry row already handed to
    /// the visitor — first sight wins
    seen_registry: BTreeSet<(String, String, String)>,
}

impl Walker {
    fn visit(&mut self, dir: &Path, rows: &mut impl UrlRows) -> Result<(), String> {
        let canonical = dir
            .canonicalize()
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        if self.stack.contains(&canonical) {
            return Err(format!(
                "cyclic import: `{}` is already being scanned for url deps",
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
                } else if let Some(request) = desc.get("version") {
                    let registry = manifest.registry.as_deref().unwrap_or("");
                    let key = (spec.clone(), registry.to_string(), request.clone());
                    if self.seen_registry.insert(key) {
                        rows.registry_row(spec, registry, request)?;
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
