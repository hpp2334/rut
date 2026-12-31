//! The package model's parsed source representation and module
//! discovery/loader. A module file is parsed ONCE here, into the package's
//! own `Interner`, and stored as a [`ParsedModule`] (path + `Doc`); the
//! compiler borrows those parsed docs through `PackageInput` and parses
//! nothing itself. The specifier arithmetic (`ModuleEdges::{name_of,
//! resolve, probe_rows}`) and the refusal sentences stay in `rut-compiler`;
//! this module owns the loader's staging walk over parsed docs.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use rut_ast::parser::{spec_kind, SpecKind};
use rut_ast::Interner;
use rut_ast::{Ast, Doc, ItemRef, Linkage, Span, Vis};
use rut_compiler::{refusal_msg, ModuleEdges, SpecRefused};

use super::manifest::Manifest;
use rut_compiler::Spec;

/// One parsed module file: its module path (relative to the package's
/// `src/` shell) and the document parsed once into the package's table.
pub struct ParsedModule {
    /// the module path — root-relative under `src/`
    pub module_path: String,
    /// the normalized document (text, tokens, tree)
    pub doc: Doc,
}

/// A raw source module handed to a hand-built package (`Pkg::builder` /
/// `PkgBuilder::children`) or materialized from a package's parsed docs by
/// the source read doors. The package record never stores raw text beside
/// its docs; this is an input/read-view record only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleText {
    /// the file's text
    pub text: String,
    /// the module path — root-relative under `src/`
    pub module_path: String,
}

impl ModuleText {
    /// The root row — module path `index.rut`.
    pub fn root(text: String) -> ModuleText {
        ModuleText {
            text,
            module_path: "index.rut".to_string(),
        }
    }
}

/// One package's parsed module model: the package-owned modules (one parsed
/// `Doc` per file), its name table, its parsed manifest, identity key,
/// provenance and engine marker. This is the single source of truth the
/// compiler's `PackageInput` borrows.
#[derive(Clone)]
pub(crate) struct PackageData {
    pub spec: Spec,
    pub modules: Vec<Arc<ParsedModule>>,
    pub names: Arc<Interner>,
    pub manifest: Manifest,
    pub declared_by: Option<Spec>,
    pub engine_builtin: bool,
}

impl std::fmt::Debug for PackageData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PackageData")
            .field("spec", &self.spec)
            .field("modules", &self.modules.len())
            .field("engine_builtin", &self.engine_builtin)
            .finish()
    }
}

/// The full source text of one parsed document.
pub(crate) fn source_text(doc: &Doc) -> &str {
    doc.text(Span::new(0, doc.len()))
}

/// One parse entry for a module file: parse `src` into `names` once.
pub(crate) fn parse_doc(src: String, names: &mut Interner) -> Doc {
    Doc::parse(src, names)
}

/// Parse a package's module texts once, each into the package's own
/// `Interner`. The caller passes the root first, then children in stable
/// order; the returned docs are in the same order.
pub(crate) fn parse_modules(sources: Vec<(String, String)>) -> (Vec<Arc<ParsedModule>>, Interner) {
    let mut names = Interner::new();
    let modules = sources
        .into_iter()
        .map(|(module_path, text)| {
            Arc::new(ParsedModule {
                module_path,
                doc: parse_doc(text, &mut names),
            })
        })
        .collect();
    (modules, names)
}

impl PackageData {
    /// Build a package from raw source texts (the hand-built compose lane):
    /// root text + child module texts, parsed once here.
    #[allow(clippy::too_many_arguments)] // the constructor's facts are the package's own fields
    pub(crate) fn from_sources(
        spec: Spec,
        manifest: Manifest,
        root_text: String,
        children: BTreeMap<String, ModuleText>,
        declared_by: Option<Spec>,
        engine_builtin: bool,
    ) -> PackageData {
        let mut sources = Vec::with_capacity(1 + children.len());
        sources.push(("index.rut".to_string(), root_text));
        for child in children.into_values() {
            sources.push((child.module_path, child.text));
        }
        let (modules, names) = parse_modules(sources);
        PackageData {
            spec,
            modules,
            names: Arc::new(names),
            manifest,
            declared_by,
            engine_builtin,
        }
    }

    /// Build a package from the loader's staged parsed modules (already
    /// parsed once into the package's name table).
    pub(crate) fn from_staged(
        spec: Spec,
        manifest: Manifest,
        staged: StagedModules,
        declared_by: Option<Spec>,
        engine_builtin: bool,
    ) -> PackageData {
        let StagedModules {
            names,
            root,
            children,
        } = staged;
        let mut modules = Vec::with_capacity(1 + children.len());
        modules.push(Arc::new(root));
        modules.extend(children.into_values().map(Arc::new));
        PackageData {
            spec,
            modules,
            names: Arc::new(names),
            manifest,
            declared_by,
            engine_builtin,
        }
    }

    /// The root module's source text (read through its `Doc`, never a
    /// second stored copy).
    pub(crate) fn root_source(&self) -> &str {
        let root = self
            .modules
            .iter()
            .find(|m| m.module_path == "index.rut")
            .or_else(|| self.modules.first())
            .expect("a package carries its root module");
        source_text(&root.doc)
    }

    /// The non-root module texts keyed by module path, materialized from
    /// the parsed docs for the read/compose doors.
    pub(crate) fn child_texts(&self) -> BTreeMap<String, ModuleText> {
        self.modules
            .iter()
            .filter(|m| m.module_path != "index.rut")
            .map(|m| {
                (
                    m.module_path.clone(),
                    ModuleText {
                        text: source_text(&m.doc).to_string(),
                        module_path: m.module_path.clone(),
                    },
                )
            })
            .collect()
    }

    /// Does any clean module file declare a `host function` or
    /// `host async function` row? Read off the parsed root items.
    pub(crate) fn declares_host_rows(&self) -> bool {
        self.modules.iter().any(|m| {
            let ast = m.doc.ast();
            ast.is_clean()
                && ast.root().items(ast).iter().any(|it| match it {
                    ItemRef::Fn(h) => matches!(h.get(ast).linkage(), Linkage::Host),
                    _ => false,
                })
        })
    }
}

/// What the FS/archive lane answers for one import specifier's lookup
/// over the package's rows. The four cases ARE the diagnostics: found
/// (with the file's canonical identity for the visited set and its
/// module path — `{stem}.rut` or `{stem}/index.rut`), both module paths
/// present (the loud ambiguity), a directory without its barrel, and
/// nothing there at all.
pub enum SpecLookup {
    /// a file read; `canon` is its canonical identity (the visited
    /// set's alias-proof key — a symlinked alias repeats it) and
    /// `file` the found module path
    Found {
        text: String,
        canon: String,
        file: String,
    },
    /// both `{stem}.rut` and `{stem}/index.rut` exist — the spelling
    /// is ambiguous, named loudly
    Ambiguous,
    /// the directory exists but carries no `index.rut`
    NoIndexRut,
    /// nothing there under either module path
    Missing,
}

/// One recorded import miss — the row the ledger door receives (the
/// driver's mid-edit payload). The walk's ledger stores it; the doors
/// render it.
pub struct MidMiss {
    /// the specifier that missed
    pub spec: String,
    /// the importing file's module path (`src/index.rut` shape)
    pub declaring: String,
    /// the expectation, in the refusal's own spelling
    pub expected: String,
}

/// One edge the reachability walk sees. `Seed` is the INPUT: one
/// own-package edge of a parsed file (the specifier text beside its
/// kind — `reexport` is the `export … from` keyword, `Vis::Self_` is
/// the private `import`). `Found`/`Refused`/`Cycle` are the walk's
/// REPORT: a resolved file, the caller lookup's refusal, and a file
/// import cycle's closing edge (G7 — a re-export back edge never
/// reports one).
pub enum SpecEdge {
    Seed {
        spec: String,
        reexport: bool,
    },
    Found {
        file: String,
        text: String,
        canon: String,
        depth: usize,
    },
    Refused {
        spec: String,
        file: String,
        why: SpecRefused,
        depth: usize,
    },
    Cycle {
        file: String,
        depth: usize,
    },
}

/// The pure reachability walk: depth-first from the root file's own
/// edges, every edge resolved through `read`, each file visited once
/// (the visited set answers a diamond). An `import` edge whose target
/// is on the CURRENT PATH is the G7 back edge — `visit` reports it and
/// the walk carries on (the doors apply the policy: the loader refuses,
/// the editor hints and keeps discovering); a re-export back edge is
/// just a file already on the walk. The only `Err` is a failing `read`.
pub fn resolve_graph(
    root_specs: Vec<SpecEdge>,
    read: &mut dyn FnMut(&str, &str) -> Result<SpecLookup, String>,
    visit: &mut dyn FnMut(SpecEdge) -> (Vec<SpecEdge>, bool),
) -> Result<(), String> {
    // the root is on the path for the whole walk: a file importing `@`
    // (or `./index`) back onto it is a back edge
    let mut done: VecDeque<String> = VecDeque::from(["index.rut".to_string()]);
    let mut path: VecDeque<String> = VecDeque::from(["index.rut".to_string()]);
    walk(
        "index.rut",
        root_specs,
        0,
        read,
        visit,
        &mut done,
        &mut path,
    )
}

/// one descent level: resolve `specs` — the `from` file's own edges —
/// and recurse into what `visit` answers. `done` carries the module
/// paths already visited (each file once); `path` is the DFS chain in
/// progress (the back-edge check).
fn walk(
    from: &str,
    specs: Vec<SpecEdge>,
    depth: usize,
    read: &mut dyn FnMut(&str, &str) -> Result<SpecLookup, String>,
    visit: &mut dyn FnMut(SpecEdge) -> (Vec<SpecEdge>, bool),
    done: &mut VecDeque<String>,
    path: &mut VecDeque<String>,
) -> Result<(), String> {
    for seed in specs {
        let SpecEdge::Seed { spec, reexport } = seed else {
            continue; // the visitor answers seeds only
        };
        // the stem resolves first — a bare name (a dependency) or an
        // escaping `..` refuses without a read
        let stem = match ModuleEdges::resolve(from, &spec) {
            Ok(stem) => stem,
            Err(why) => {
                let (_, keep) = visit(SpecEdge::Refused {
                    spec: spec.clone(),
                    file: from.to_string(),
                    why,
                    depth,
                });
                if !keep {
                    return Ok(()); // the visitor stopped the walk
                }
                continue;
            }
        };
        if stem.is_empty() {
            // the root row: an import back onto the open path is G7;
            // a re-export back edge is just the root already visited
            if path.iter().any(|f| f == "index.rut") {
                if !reexport {
                    let (_, keep) = visit(SpecEdge::Cycle {
                        file: "index.rut".to_string(),
                        depth,
                    });
                    if !keep {
                        return Ok(());
                    }
                }
                continue;
            }
        }
        match read(from, &spec)? {
            SpecLookup::Found { text, canon, file } => {
                if path.iter().any(|f| f == &file) {
                    // a back edge: only a private `import` is G7 — a
                    // re-export edge closing a file cycle stays G5's
                    if !reexport {
                        let (_, keep) = visit(SpecEdge::Cycle {
                            file: file.clone(),
                            depth,
                        });
                        if !keep {
                            return Ok(());
                        }
                    }
                    continue;
                }
                if done.iter().any(|f| f == &file) {
                    continue; // a diamond: each file visited once
                }
                done.push_back(file.clone());
                path.push_back(file.clone());
                let (next, keep) = visit(SpecEdge::Found {
                    file: file.clone(),
                    text,
                    canon,
                    depth,
                });
                if !keep {
                    return Ok(()); // the visitor stopped the walk
                }
                walk(&file, next, depth + 1, read, visit, done, path)?;
                path.pop_back();
            }
            SpecLookup::Ambiguous => {
                let (_, keep) = visit(SpecEdge::Refused {
                    spec: spec.clone(),
                    file: from.to_string(),
                    why: SpecRefused::Ambiguous,
                    depth,
                });
                if !keep {
                    return Ok(());
                }
            }
            SpecLookup::NoIndexRut => {
                let (_, keep) = visit(SpecEdge::Refused {
                    spec: spec.clone(),
                    file: from.to_string(),
                    why: SpecRefused::NoIndexRut,
                    depth,
                });
                if !keep {
                    return Ok(());
                }
            }
            SpecLookup::Missing => {
                let (_, keep) = visit(SpecEdge::Refused {
                    spec: spec.clone(),
                    file: from.to_string(),
                    why: SpecRefused::Missing,
                    depth,
                });
                if !keep {
                    return Ok(());
                }
            }
        }
    }
    Ok(())
}

/// One parsed file's own-package edge sites, source order: the
/// specifier text beside its own specifier span (`import` and
/// `export … from` alike; the dep lane's bare specifiers stay out:
/// they resolve against the package table, never the rows). The ONE
/// door every lane reads — no per-crate copy.
pub fn own_edge_sites(ast: &Ast) -> Vec<(String, Span)> {
    let mut out = Vec::new();
    for it in ast.root().items(ast) {
        let ItemRef::Import(h) = it else {
            continue;
        };
        let d = h.get(ast);
        if matches!(spec_kind(&d.spec.text), Ok(SpecKind::Bare) | Err(_)) {
            continue;
        }
        out.push((d.spec.text.clone(), d.spec.span));
    }
    out
}

/// one parsed file's own-package edges, source order — the walk's
/// seeds. Derived from [`own_edge_sites`] (the span beside each
/// specifier) with the edge's re-export flag from the import's
/// visibility.
pub fn own_edges(ast: &Ast) -> Vec<SpecEdge> {
    let mut flags = Vec::new();
    for it in ast.root().items(ast) {
        let ItemRef::Import(h) = it else {
            continue;
        };
        let d = h.get(ast);
        if matches!(spec_kind(&d.spec.text), Ok(SpecKind::Bare) | Err(_)) {
            continue;
        }
        flags.push(d.vis() != Vis::Self_);
    }
    own_edge_sites(ast)
        .into_iter()
        .zip(flags)
        .map(|((spec, _), reexport)| SpecEdge::Seed { spec, reexport })
        .collect()
}

/// The parsed yield of the loader's discovery walk: the package's own name
/// table plus its root and reached child modules, each parsed once.
pub struct StagedModules {
    pub names: Interner,
    pub root: ParsedModule,
    pub children: BTreeMap<String, ParsedModule>,
}

/// Resolve a package's file set: parse `root_text` once into a fresh
/// package table, walk every own-package specifier against
/// `read(from_module_path, spec)` — the loader's RECORDING DOOR over the
/// pure core [`resolve_graph`]: a lookup miss is recorded through `miss`,
/// naming the importing file and the expectation in the refusal's own
/// words. Each file is visited once (the visited set answers a diamond); a
/// private-import back edge is the G7 refusal — the walk reports the first
/// one and this door answers its sentence as the loader's `Err`. A repeated
/// edge stages once. The root's own identity (`root_canon`) opens the
/// visited set.
///
/// Every staged module is parsed ONCE, into the package's own table, from
/// the same read that discovered it. A file that fails to PARSE stages with
/// no children: the syntax error is the compile's loud half, and
/// spec-walking a broken file would guess. A specifier the lookup cannot
/// resolve RECORDS a [`MidMiss`] through `miss` and stages childless the
/// same way — the walk continues, and the doors apply the policy. The only
/// remaining `Err` is a failing read or the G7 cycle.
pub fn stage_children(
    root_text: &str,
    root_canon: &str,
    read: &mut dyn FnMut(&str, &str) -> Result<SpecLookup, String>,
    miss: &mut dyn FnMut(MidMiss),
) -> Result<StagedModules, String> {
    let mut names = Interner::new();
    let root = ParsedModule {
        module_path: "index.rut".to_string(),
        doc: parse_doc(root_text.to_string(), &mut names),
    };
    let mut children: BTreeMap<String, ParsedModule> = BTreeMap::new();
    if !root.doc.ast().is_clean() {
        return Ok(StagedModules {
            names,
            root,
            children,
        }); // the compile reports the syntax, loudly
    }
    let mut cycle: Option<String> = None;
    let mut visit = |e: SpecEdge| -> (Vec<SpecEdge>, bool) {
        match e {
            SpecEdge::Found {
                file,
                text,
                canon,
                depth: _,
            } => {
                // a canonical alias of a visited file is the same file —
                // stage once (first row wins); the walk moves on
                if canon == root_canon || children.contains_key(&file) {
                    return (Vec::new(), true);
                }
                // the child parses ONCE into the package table — its edges
                // are the next seeds; a broken parse stages childless.
                let doc = parse_doc(text, &mut names);
                let next = if doc.ast().is_clean() {
                    own_edges(doc.ast())
                } else {
                    Vec::new()
                };
                let module_path = file.clone();
                children.insert(module_path.clone(), ParsedModule { module_path, doc });
                (next, true)
            }
            SpecEdge::Refused {
                spec,
                file,
                why,
                depth: _,
            } => {
                // THE LEDGER LAW: a lookup miss is a ledger row, not an
                // Err — the walk continues past it exactly as it continues
                // past a broken parse. `expected` keeps the refusal's own
                // spelling.
                let stem = ModuleEdges::resolve(&file, &spec).unwrap_or_default();
                miss(MidMiss {
                    spec: spec.clone(),
                    declaring: file.clone(),
                    expected: refusal_msg(&spec, &stem, why),
                });
                (Vec::new(), true)
            }
            SpecEdge::Cycle { file, depth: _ } => {
                // G7's loader half: one sentence, at the first closing
                // edge; the walk finishes so a later hard failure does not
                // hide it
                if cycle.is_none() {
                    cycle = Some(format!("cyclic import: `{file}` is already being resolved"));
                }
                (Vec::new(), true)
            }
            SpecEdge::Seed { .. } => (Vec::new(), true),
        }
    };
    let root_specs = own_edges(root.doc.ast());
    resolve_graph(root_specs, read, &mut visit)?;
    if let Some(msg) = cycle {
        return Err(msg);
    }
    Ok(StagedModules {
        names,
        root,
        children,
    })
}

impl rut_compiler::PackageInput for PackageData {
    fn spec(&self) -> &Spec {
        &self.spec
    }

    fn modules(&self) -> impl Iterator<Item = (&str, &Doc)> + '_ {
        self.modules
            .iter()
            .map(|m| (m.module_path.as_str(), &m.doc))
    }

    fn names(&self) -> &Interner {
        &self.names
    }

    fn deps(&self) -> impl Iterator<Item = &str> + '_ {
        self.manifest.deps.keys().map(String::as_str)
    }

    fn dev_deps(&self) -> impl Iterator<Item = &str> + '_ {
        self.manifest.dev_deps.keys().map(String::as_str)
    }

    fn capabilities(&self) -> impl Iterator<Item = &str> + '_ {
        self.manifest.builtin.declared_keys().into_iter()
    }

    fn declared_by(&self) -> Option<&Spec> {
        self.declared_by.as_ref()
    }

    fn engine_builtin(&self) -> bool {
        self.engine_builtin
    }
}
