//! The ONE closure walk — a project's url and registry dep rows,
//! manifest order, first-sight url dedupe.
//!
//! One traversal serves every lane: run/pack take a `UrlDepClosure`
//! snapshot through `UrlDepClosure::of`, install drives its per-row resolver
//! as a [`UrlRows`] visitor through [`walk`]. The walk owns
//! normalization, the visited/cycle guards, path-dep recursion,
//! manifest order (`[deps]` then `[dev-deps]`), and the url/registry
//! dedupe — no second traversal exists.
//!
//! The graph laws match the driver's: the cycle key is lexical
//! normalization (never symlink descent), the cycle refusal is the
//! `path dependency cycle: a -> b -> a` shape (the names are rendered
//! in backticks), a plain path row whose dep key is already claimed by
//! a different directory is the `package name conflict: ...` refusal,
//! and content-addressed identity directories (a name with its fp16
//! suffix) coexist by content.
//!
//! The identity law: the url is a row's identity, so the FIRST spec in
//! manifest order names it (the lock's `pkg` column — display only),
//! and two dep keys naming one url refuse (one url has one package
//! name).
//! Url and registry deps are leaves; a path row recurses.
//!
//! The walk validates the WHOLE graph into its row list before handing
//! any row to the visitor: a cycle, name conflict, bad manifest, or
//! duplicate-url refusal never lets a resolver fetch or publish a
//! first row on its way to the error.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use rut_driver::VersionRequest;

use super::pins;

/// One project's url-dep closure for the run/pack pre-gate: the rows
/// (spec, url — first-sight order, the lock's `pkg` law) plus the root
/// lock's pins (url → [`pins::Pin`]). A malformed/unreadable lock or a
/// walk refusal is captured so the gate can refuse with the walk's own
/// message instead of a misleading "not cached".
pub(crate) struct UrlDepClosure {
    /// the closure's url rows in first-sight order — (spec, url)
    pub(crate) rows: Vec<(String, String)>,
    /// the root rut.lock's pins — url → pin row
    pub(crate) pins: BTreeMap<String, pins::Pin>,
    /// the lock could not be read or parsed (its path-targeted
    /// message) — None when there is no lock or it parses
    pub(crate) lock_error: Option<String>,
    /// the closure walk refused (manifest error, cycle, name conflict,
    /// duplicate url key) — loud at the gate, before any packer read
    pub(crate) walk_error: Option<String>,
}

/// The visitor [`walk`] drives: one call per dep row, on its FIRST
/// sight. The visitor's own policy — collect, resolve, refuse.
pub trait UrlRows {
    fn url_row(&mut self, spec: &str, url: &str) -> Result<(), String>;
    /// One registry row: the manifest's top-level origin, the package
    /// key, and the parsed requested alias (`x.y.z`/`x.y`/`x`/`latest`).
    fn registry_row(
        &mut self,
        _spec: &str,
        registry: &str,
        request: &VersionRequest,
    ) -> Result<(), String> {
        Err(format!(
            "registry dep `{_spec}` ({registry} version `{request}`) needs the install resolver"
        ))
    }
}

impl UrlDepClosure {
    /// The url-dep closure pre-gate's snapshot for one project: the
    /// rows, the pins, and the lock's/walk's refusal state.
    pub(crate) fn of(project: &Path) -> UrlDepClosure {
        struct Collect {
            urls: Vec<(String, String)>,
            registries: Vec<(String, String, VersionRequest)>,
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
                request: &VersionRequest,
            ) -> Result<(), String> {
                self.registries
                    .push((spec.to_string(), registry.to_string(), *request));
                Ok(())
            }
        }
        let mut collect = Collect {
            urls: Vec::new(),
            registries: Vec::new(),
        };
        let (mut rows, registries, walk_error) = match walk(project, &mut collect) {
            Ok(()) => (collect.urls, collect.registries, None),
            Err(e) => (Vec::new(), Vec::new(), Some(e)),
        };
        let (pins, lock_error) = match pins::read(project) {
            Ok(pins) => (pins, None),
            Err(e) => (BTreeMap::new(), Some(e)),
        };
        // registry rows resolve to their locked pinned URL ONLY (never
        // metadata): the gate asks whether that exact entry is cached.
        // A lock row that matches package/version/origin but names a
        // different `pkg` is kept as its real url so the gate reports
        // the identity mismatch naming both names.
        for (spec, registry, request) in registries {
            let url = match pins::find_registry(&pins, &spec, &registry, &request) {
                Some((url, _pin)) => url,
                None => match pins::find_registry_pkg_mismatch(&pins, &spec, &registry, &request) {
                    Some((url, _pin)) => url,
                    None => {
                        format!(
                            "registry {registry} version `{request}` (no satisfying rut.lock pin)"
                        )
                    }
                },
            };
            if !rows.iter().any(|(_, existing)| existing == &url) {
                rows.push((spec, url));
            }
        }
        UrlDepClosure {
            rows,
            pins,
            lock_error,
            walk_error,
        }
    }
}

/// Walk one project's closure: the root manifest + every path-dep
/// manifest's `[deps]`/`[dev-deps]` url rows, url deps are leaves, the
/// recursion depth-first. Each directory is normalized lexically once:
/// a hit on the current chain is the loud cycle refusal, a directory
/// already visited (a diamond) is skipped — it visits once. `url_row` is
/// called on the first sight of each url, after the whole graph
/// validates.
pub fn walk(root: &Path, rows: &mut impl UrlRows) -> Result<(), String> {
    let mut actions = Vec::new();
    Walker::default().visit_root(root, &mut actions)?;
    for action in actions {
        match action {
            Action::Url { spec, url } => rows.url_row(&spec, &url)?,
            Action::Registry {
                spec,
                registry,
                request,
            } => rows.registry_row(&spec, &registry, &request)?,
        }
    }
    Ok(())
}

enum Action {
    Url {
        spec: String,
        url: String,
    },
    Registry {
        spec: String,
        registry: String,
        request: VersionRequest,
    },
}

struct Frame {
    key: PathBuf,
    name: String,
}

struct Claim {
    claimant: String,
    dir: PathBuf,
}

#[derive(Default)]
struct Walker {
    /// every directory the walk ever visited — a diamond visits once
    visited: BTreeSet<PathBuf>,
    /// the current depth-first chain — a hit here is a cycle
    stack: Vec<Frame>,
    /// name claims (dep key/package name → claimant + normalized dir)
    claims: BTreeMap<String, Claim>,
    /// every url already collected — first sight wins; a second dep key
    /// naming the same url is refused
    seen_urls: BTreeMap<String, String>,
    /// every (spec, registry, request) registry row already collected —
    /// first sight wins
    seen_registry: BTreeSet<(String, String, VersionRequest)>,
}

impl Walker {
    fn visit_root(&mut self, dir: &Path, actions: &mut Vec<Action>) -> Result<(), String> {
        let manifest = read_manifest(dir)?;
        let key = normalize_key(dir);
        let name = manifest
            .name
            .clone()
            .or_else(|| key.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_default();
        self.claims.insert(
            name.clone(),
            Claim {
                claimant: name.clone(),
                dir: key.clone(),
            },
        );
        self.visited.insert(key.clone());
        self.stack.push(Frame { key, name });
        let result = self.visit_manifest(dir, &manifest, actions);
        self.stack.pop();
        result
    }

    fn visit_dep(
        &mut self,
        parent_dir: &Path,
        parent_name: &str,
        spec: &str,
        rel: &str,
        actions: &mut Vec<Action>,
    ) -> Result<(), String> {
        let dep_dir = parent_dir.join(rel);
        let dep_key = normalize_key(&dep_dir);
        // the active-stack check runs BEFORE the claim skip: a self
        // path row (`path: "."`) is a cycle first, never a name skip.
        if let Some(pos) = self.stack.iter().position(|frame| frame.key == dep_key) {
            return Err(cycle_message(&self.stack[pos..], spec));
        }
        let base = dep_key
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let identity_dir = rut_driver::is_identity(&base);
        if !identity_dir {
            if let Some(claim) = self.claims.get(spec) {
                if claim.dir != dep_key {
                    return Err(conflict_message(
                        spec,
                        &claim.claimant,
                        &claim.dir.display().to_string(),
                        parent_name,
                        &dep_key.display().to_string(),
                    ));
                }
                return Ok(());
            }
        }
        if !self.visited.insert(dep_key.clone()) {
            return Ok(()); // a diamond: the closure already visited this dir
        }
        let manifest = read_manifest(&dep_dir)?;
        let frame_name = manifest.name.clone().unwrap_or_else(|| spec.to_string());
        if !identity_dir {
            self.claims.insert(
                spec.to_string(),
                Claim {
                    claimant: parent_name.to_string(),
                    dir: dep_key.clone(),
                },
            );
        }
        self.stack.push(Frame {
            key: dep_key,
            name: frame_name,
        });
        let result = self.visit_manifest(&dep_dir, &manifest, actions);
        self.stack.pop();
        result
    }

    fn visit_manifest(
        &mut self,
        dir: &Path,
        manifest: &rut_driver::Manifest,
        actions: &mut Vec<Action>,
    ) -> Result<(), String> {
        let parent_name = self
            .stack
            .last()
            .map(|frame| frame.name.clone())
            .unwrap_or_default();
        for table in [&manifest.deps, &manifest.dev_deps] {
            for (spec, desc) in table {
                if let Some(url) = desc.url() {
                    if let Some(existing) = self.seen_urls.get(url) {
                        if existing != spec {
                            return Err(format!(
                                "url `{url}` is named by two dep keys `{existing}` and `{spec}` — one url has one package name"
                            ));
                        }
                    } else {
                        self.seen_urls.insert(url.to_string(), spec.clone());
                        actions.push(Action::Url {
                            spec: spec.clone(),
                            url: url.to_string(),
                        });
                    }
                } else if let Some(request) = desc.version() {
                    let registry = manifest.registry.as_deref().unwrap_or("");
                    let key = (spec.clone(), registry.to_string(), *request);
                    if self.seen_registry.insert(key) {
                        actions.push(Action::Registry {
                            spec: spec.clone(),
                            registry: registry.to_string(),
                            request: *request,
                        });
                    }
                } else if let Some(rel) = desc.path() {
                    self.visit_dep(dir, &parent_name, spec, rel, actions)?;
                }
            }
        }
        Ok(())
    }
}

/// Lexical path normalization (`.` and `..` collapsed, never following
/// symlinks) — the cycle/claim identity, matching the driver's
/// `normalize` key law.
fn normalize_key(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// The shared cycle-message shape: chain names from the matched active
/// frame, closing on the dep key.
fn cycle_message(chain: &[Frame], closing_name: &str) -> String {
    let mut names: Vec<&str> = chain.iter().map(|frame| frame.name.as_str()).collect();
    names.push(closing_name);
    let chain_text = names
        .iter()
        .map(|name| format!("`{name}`"))
        .collect::<Vec<_>>()
        .join(" -> ");
    format!("path dependency cycle: {chain_text}")
}

/// The shared plain-path name-conflict refusal, byte-identical to the
/// driver's.
fn conflict_message(
    name: &str,
    existing_claimant: &str,
    existing_path: &str,
    new_claimant: &str,
    new_path: &str,
) -> String {
    format!(
        "package name conflict: `{name}` is claimed by `{existing_claimant}` (path {existing_path}) and `{new_claimant}` (path {new_path}) — one program has one package per name; use distinct dep keys or content-addressed identity dirs"
    )
}

/// Read a directory's `rut.jsonc` — the one grammar (the walk's own
/// texts, spelled host-side: the CLI's keys are real paths), with the
/// located parser so syntax/duplicate failures carry `<path>:line:column`.
pub(crate) fn read_manifest(dir: &Path) -> Result<rut_driver::Manifest, String> {
    let key = dir.join(rut_driver::MANIFEST_NAME);
    let shown = key.display().to_string();
    let bytes = std::fs::read(&key).map_err(|missing| format!("cannot read {shown}: {missing}"))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| format!("cannot read {shown}: stream did not contain valid UTF-8"))?;
    rut_driver::parse_manifest_named(&shown, &text).map_err(|e| e.to_string())
}
