//! The specifier resolver (pure) — and the compile's recording door
//! over it ([`ModuleEdges::stage_children`](super::ModuleEdges::stage_children)).
//! Every edge resolves through a caller-supplied lookup; no fs, no
//! net, no `Path` here.

use std::collections::BTreeMap;
use std::collections::VecDeque;

use rut_ast::parser::{spec_kind, SpecKind};
use rut_ast::Interner;
use rut_ast::{Ast, ItemRef, Span, Vis};

use super::{MidMiss, ModuleSource, SpecLookup, SpecRefused};

/// The normalized stem an own-package specifier names from
/// `from_module_path`. The `@` family starts at the package root; the `./`/
/// `../` family at the importing file's directory, a `..` popping one
/// segment — a pop past the root refuses (Escapes). A bare name is a
/// dependency's barrel, never a file of this package (Bare).
pub(crate) fn resolve(from_module_path: &str, spec: &str) -> Result<String, SpecRefused> {
    let Ok(kind) = spec_kind(spec) else {
        // the grammar refuses a malformed spelling at the literal
        // (P8); the resolver's only caller with an odd text is the
        // completion lane offering a prefix — the escape sentence is
        // the honest fork
        return Err(SpecRefused::Escapes);
    };
    match kind {
        SpecKind::Bare => Err(SpecRefused::Bare),
        SpecKind::Root | SpecKind::FromRoot => {
            let rest = spec.strip_prefix('@').unwrap_or("");
            let rest = rest.strip_prefix('/').unwrap_or(rest);
            join_from("", rest)
        }
        SpecKind::Relative => {
            // the whole specifier from the importing file's directory:
            // `./` stays here, a leading `../` run pops segments (a pop
            // past the root refuses)
            let dir = from_module_path
                .rsplit_once('/')
                .map(|(dir, _)| dir)
                .unwrap_or("");
            join_from(dir, spec)
        }
    }
}

/// the segment walk: `base`'s segments, then `rest`'s — each `..`
/// pops one, a pop past `base`'s own root refuses. Empty segments
/// (`@/`, a trailing `/`) name the directory's own barrel and join
/// nothing.
fn join_from(base: &str, rest: &str) -> Result<String, SpecRefused> {
    let mut parts: Vec<&str> = if base.is_empty() {
        Vec::new()
    } else {
        base.split('/').collect()
    };
    for seg in rest.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            if parts.pop().is_none() {
                return Err(SpecRefused::Escapes);
            }
            continue;
        }
        parts.push(seg);
    }
    Ok(parts.join("/"))
}

/// The module paths an own-package specifier probes from
/// `from_module_path`, in node order — the empty stem (the `@` root)
/// is the root row, `index.rut`, probed alone.
pub(crate) fn probe_rows(from_module_path: &str, spec: &str) -> Result<Vec<String>, SpecRefused> {
    let stem = resolve(from_module_path, spec)?;
    Ok(rows_of_stem(&stem))
}

/// the module paths a stem probes — the root row alone, else
/// file-then-barrel
fn rows_of_stem(stem: &str) -> Vec<String> {
    if stem.is_empty() {
        vec!["index.rut".to_string()]
    } else {
        vec![format!("{stem}.rut"), format!("{stem}/index.rut")]
    }
}

// ---------------------------------------------------------------------
// the reachability walk — and the compile's recording door over it
// ---------------------------------------------------------------------

/// one edge the reachability walk sees. `Seed` is the INPUT: one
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
pub(crate) fn resolve_graph(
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
        let stem = match resolve(from, &spec) {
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
pub(crate) fn own_edge_sites_of(ast: &Ast) -> Vec<(String, Span)> {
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
/// seeds. Derived from [`own_edge_sites_of`] (the span beside each
/// specifier) with the edge's re-export flag from the import's
/// visibility.
pub(crate) fn own_edges_of(ast: &Ast) -> Vec<SpecEdge> {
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
    own_edge_sites_of(ast)
        .into_iter()
        .zip(flags)
        .map(|((spec, _), reexport)| SpecEdge::Seed { spec, reexport })
        .collect()
}

/// Resolve a package's file set: parse `root_text`, walk every
/// own-package specifier against `read(from_module_path, spec)` — the
/// compile's RECORDING DOOR over the pure core
/// [`ModuleEdges::resolve_graph`](super::ModuleEdges::resolve_graph):
/// a lookup miss is recorded through `miss`, naming the importing file
/// and the expectation in the refusal's own words. Each file is visited
/// once (the visited set answers a diamond); a private-import back edge
/// is the G7 refusal — the walk reports the first one and this door
/// answers its sentence as the loader's `Err`. A repeated edge stages
/// once. The root's own identity (`root_canon`) opens the visited set.
///
/// A file that fails to PARSE stages with no children: the syntax
/// error is the compile's loud half, and spec-walking a broken file
/// would guess. A specifier the lookup cannot resolve RECORDS a
/// [`MidMiss`] through `miss` and stages childless the same way —
/// the walk continues, and the doors apply the policy (the run lane
/// compiles and the unresolved head is the loud half; the editor reads
/// it as a hint). The only remaining `Err` is a failing read.
pub(crate) fn stage_children(
    root_text: &str,
    root_canon: &str,
    read: &mut dyn FnMut(&str, &str) -> Result<SpecLookup, String>,
    miss: &mut dyn FnMut(MidMiss),
) -> Result<BTreeMap<String, ModuleSource>, String> {
    // the discovery walk parses throwaway trees; its scratch table is
    // local and dies with the walk (N8)
    let mut names = Interner::new();
    let p = parse_doc(root_text, &mut names);
    if !p.ast().is_clean() {
        return Ok(BTreeMap::new()); // the compile reports the syntax, loudly
    }
    let mut out: BTreeMap<String, ModuleSource> = BTreeMap::new();
    // the FIRST import cycle's closing edge — the loader's Err after
    // the walk (the walk keeps discovering so the report names the
    // first back edge in walk order)
    let mut cycle: Option<String> = None;
    // the importing file's module path, by module path — the miss rows name it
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
                if canon == root_canon || out.contains_key(&file) {
                    return (Vec::new(), true);
                }
                // the child parses to its OWN module root — its edges
                // are the next seeds; a broken parse stages
                // childless (the compile reports the syntax, loudly).
                // The parse interns into the scratch table (N8);
                // nothing is ever compared.
                let cp = parse_doc(&text, &mut names);
                let next = if cp.ast().is_clean() {
                    own_edges_of(cp.ast())
                } else {
                    Vec::new()
                };
                let module_path = file.clone();
                out.insert(module_path.clone(), ModuleSource { text, module_path });
                (next, true)
            }
            SpecEdge::Refused {
                spec,
                file,
                why,
                depth: _,
            } => {
                // THE LEDGER LAW: a lookup miss is a ledger row, not an
                // Err — the walk continues past it exactly as it
                // continues past a broken parse (the doors apply the
                // policy; the compile's unresolved head is the loud
                // half). `expected` keeps the refusal's own spelling.
                let stem = resolve(&file, &spec).unwrap_or_default();
                miss(MidMiss {
                    spec: spec.clone(),
                    declaring: file.clone(),
                    expected: super::refusal_msg(&spec, &stem, why),
                });
                (Vec::new(), true)
            }
            SpecEdge::Cycle { file, depth: _ } => {
                // G7's loader half: one sentence, at the first closing
                // edge; the walk finishes so a later hard failure does
                // not hide it
                if cycle.is_none() {
                    cycle = Some(format!("cyclic import: `{file}` is already being resolved"));
                }
                (Vec::new(), true)
            }
            SpecEdge::Seed { .. } => (Vec::new(), true),
        }
    };
    let root_specs = own_edges_of(p.ast());
    resolve_graph(root_specs, read, &mut visit)?;
    if let Some(msg) = cycle {
        return Err(msg);
    }
    Ok(out)
}

/// one parse entry of the staging lane — the edge discovery's
/// sanctioned parse (the parsed-once law's second door; the load's
/// own parse is `Doc::parse` in session/files.rs)
fn parse_doc(src: &str, names: &mut Interner) -> rut_ast::Doc {
    rut_ast::parser::parse_with_recover(src.to_string(), names)
}
