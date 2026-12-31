//! The pack lane's source diagnostics: before the tree gates, every
//! `src/**/*.rut` parses through the recovering parser, doubled module
//! spellings are refused, and every own-package specifier resolves
//! through the shared probe law (with file import cycles reported at
//! the closing specifier's span). Only a clean source tree reaches the
//! tree gates; these diagnostics are rendered through the one shared
//! Doc renderer and surface as [`PackError::Source`] (exit 1).

use std::collections::{BTreeMap, BTreeSet};

use rut_ast::lexer::diag::{render_diags_grouped, Diag};
use rut_ast::lexer::span::Span;
use rut_ast::Interner;
use rut_compiler::{refusal_msg, ModuleEdges, SpecEdge, SpecRefused};

use crate::fs::{join, normalize, Fs};
use crate::pack::PackError;

/// One parsed source file's specifier records.
struct ParsedFile {
    label: String,
    clean: bool,
    /// `(specifier, span, reexport)` in source order.
    edges: Vec<(String, Span, bool)>,
}

/// Check one package directory's source tree for diagnostics — parse
/// errors first-class (all of them), doubled module spellings, own-
/// package specifier refusals at the import span, and file import
/// cycles. Returns `PackError::Source(rendered)` when any diagnostic
/// exists.
pub(crate) fn check_sources(
    fs: &dyn Fs,
    dir: &str,
    src_files: &[(String, Vec<u8>)],
) -> Result<(), PackError> {
    // module_path -> (label, text) for every `.rut` under `src/`
    let mut files: BTreeMap<String, ParsedFile> = BTreeMap::new();
    let mut texts: BTreeMap<String, String> = BTreeMap::new();
    let mut diags: Vec<Diag> = Vec::new();
    let mut names = Interner::new();

    let mut rut_files: Vec<(String, String, Vec<u8>)> = Vec::new();
    for (rel, bytes) in src_files {
        let Some(module_path) = rel.strip_prefix("src/") else {
            continue;
        };
        if !module_path.ends_with(".rut") {
            continue;
        }
        let key = join(dir, rel);
        let label = normalize(&key);
        rut_files.push((module_path.to_string(), label, bytes.clone()));
    }

    for (module_path, label, bytes) in &rut_files {
        let text = match String::from_utf8(bytes.clone()) {
            Ok(text) => text,
            Err(_) => {
                return Err(PackError::law(format!("pack: {label}: not UTF-8")));
            }
        };
        // spans index the CANONICAL text (leading BOM stripped, CRLF
        // folded by the lexer); render against that same text so later
        // lines keep their true line/column
        let canonical_text = rut_ast::lexer::lexer::canonical(&text).into_owned();
        texts.insert(label.clone(), canonical_text);
        let doc = rut_ast::Doc::parse(text, &mut names);
        let mut clean = doc.ast().is_clean();
        if !clean {
            for d in doc.ast().errors() {
                let mut d = d.clone();
                d.file = Some(label.clone());
                diags.push(d);
            }
        }
        let sites = ModuleEdges::own_edge_sites(doc.ast());
        let seeds = if clean {
            ModuleEdges::own_edges(doc.ast())
        } else {
            Vec::new()
        };
        let mut edges = Vec::with_capacity(sites.len());
        if clean {
            for ((spec, span), seed) in sites.into_iter().zip(seeds) {
                let reexport = match seed {
                    SpecEdge::Seed { reexport, .. } => reexport,
                    _ => false,
                };
                edges.push((spec, span, reexport));
            }
        } else {
            // a broken file's recovered edges are not spec-walked
            clean = false;
        }
        files.insert(
            module_path.clone(),
            ParsedFile {
                label: label.clone(),
                clean,
                edges,
            },
        );
    }

    // doubled module spellings: `a.rut` and `a/index.rut` share one
    // module name — the message names both module paths
    let mut by_name: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for module_path in files.keys() {
        let name = ModuleEdges::name_of(module_path);
        by_name.entry(name).or_default().push(module_path.clone());
    }
    for (name, paths) in &by_name {
        if paths.len() < 2 {
            continue;
        }
        let first = &paths[0];
        let second = &paths[1];
        let label = files
            .get(second)
            .map(|f| f.label.clone())
            .unwrap_or_else(|| second.clone());
        diags.push(
            Diag::new(
                Span::new(0, 0),
                format!("both `{first}` and `{second}` spell the module `{name}` — keep one"),
            )
            .in_file(label),
        );
    }

    // resolve every own-package specifier through the shared probe law;
    // clean files contribute edges for the cycle walk
    let present: BTreeSet<String> = files.keys().cloned().collect();
    let mut cycle_edges: BTreeMap<String, Vec<(String, Span)>> = BTreeMap::new();
    for (module_path, file) in &files {
        if !file.clean {
            continue;
        }
        for (spec, span, reexport) in &file.edges {
            match resolve_site(fs, dir, module_path, spec, &present) {
                Ok(target) => {
                    if !*reexport {
                        cycle_edges
                            .entry(module_path.clone())
                            .or_default()
                            .push((target, *span));
                    }
                }
                Err((stem, why)) => {
                    diags.push(
                        Diag::new(*span, refusal_msg(spec, &stem, why)).in_file(file.label.clone()),
                    );
                }
            }
        }
    }

    // the first private import cycle, reported at the closing
    // specifier's span (the shared G7 wording)
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut path: Vec<String> = Vec::new();
    'outer: for module_path in files.keys() {
        if let Some(diag) = cycle_dfs(module_path, &cycle_edges, &files, &mut path, &mut seen) {
            diags.push(diag);
            break 'outer;
        }
    }

    if diags.is_empty() {
        return Ok(());
    }
    let sources: BTreeMap<String, &str> = texts
        .iter()
        .map(|(label, text)| (label.clone(), text.as_str()))
        .collect();
    let rendered = render_diags_grouped(&diags, &sources, None);
    Err(PackError::source(rendered))
}

/// Resolve one own-package specifier from `module_path` through the
/// shared probe law over the package's present source files. `Err`
/// carries the refusal sentence's stem and kind.
fn resolve_site(
    fs: &dyn Fs,
    dir: &str,
    module_path: &str,
    spec: &str,
    present: &BTreeSet<String>,
) -> Result<String, (String, SpecRefused)> {
    let stem = ModuleEdges::resolve(module_path, spec).unwrap_or_default();
    let rows = match ModuleEdges::probe_rows(module_path, spec) {
        Ok(rows) => rows,
        Err(why) => return Err((stem, why)),
    };
    match rows.as_slice() {
        [only] if only == "index.rut" => {
            if present.contains(only) {
                Ok(only.clone())
            } else {
                Err((stem, SpecRefused::Missing))
            }
        }
        [file_rec, barrel_rec] => {
            let has_file = present.contains(file_rec);
            let has_barrel = present.contains(barrel_rec);
            if has_file && has_barrel {
                return Err((stem, SpecRefused::Ambiguous));
            }
            if has_file {
                return Ok(file_rec.clone());
            }
            if has_barrel {
                return Ok(barrel_rec.clone());
            }
            let barrel_dir = barrel_rec
                .strip_suffix("/index.rut")
                .unwrap_or(barrel_rec.as_str());
            let key = join(&join(dir, "src"), barrel_dir);
            let (parent, name) = match key.rsplit_once('/') {
                Some((parent, name)) => (parent, name),
                None => ("", key.as_str()),
            };
            let dir_present = fs
                .list(parent)
                .map(|stats| stats.iter().any(|st| st.name() == name && st.is_dir()))
                .unwrap_or(false);
            if dir_present {
                Err((stem, SpecRefused::NoIndexRut))
            } else {
                Err((stem, SpecRefused::Missing))
            }
        }
        _ => Err((stem, SpecRefused::Missing)),
    }
}

/// Depth-first cycle walk over private import edges; the first closing
/// edge yields the shared `cyclic import` diagnostic at its span.
fn cycle_dfs(
    at: &str,
    edges: &BTreeMap<String, Vec<(String, Span)>>,
    files: &BTreeMap<String, ParsedFile>,
    path: &mut Vec<String>,
    seen: &mut BTreeSet<String>,
) -> Option<Diag> {
    if !seen.insert(at.to_string()) {
        return None;
    }
    path.push(at.to_string());
    for (target, span) in edges.get(at).into_iter().flatten() {
        if path.iter().any(|p| p == target) {
            let label = files.get(at).map(|f| f.label.clone())?;
            path.pop();
            return Some(
                Diag::new(
                    *span,
                    format!("cyclic import: `{target}` is already being resolved"),
                )
                .in_file(label),
            );
        }
        if let Some(diag) = cycle_dfs(target, edges, files, path, seen) {
            path.pop();
            return Some(diag);
        }
    }
    path.pop();
    None
}
