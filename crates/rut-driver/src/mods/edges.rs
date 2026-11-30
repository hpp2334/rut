//! The mount core (pure) — and the compile's recording door over it
//! ([`mount_mod_children`]). Every edge resolves through a
//! caller-supplied child lookup; no fs, no net, no `Path` here.

use std::collections::BTreeMap;

use rut_ast::parser::{parse_with_recover, Mode};
use rut_ast::{Ast, ItemRef, Vis};

use super::rows::ModSource;

/// What the FS/archive lane answers for one `mod` declaration's child
/// lookup. The four cases ARE the diagnostics: found (with the file's
/// canonical identity for the cycle guard and its root-relative
/// display record for the diagnostics — `imp/mod.rut` for a
/// directory-form child, `imp.rut`/`m/a/b.rut` for a single-file one),
/// both spellings present
/// (the loud ambiguity), a directory without its module file, and
/// nothing there at all. The directory form's spelling is the
/// caller's flavor (`mod.rut` for a lib body tree, `mod.d.rut` for a
/// host surface tree); the single-file form is always `NAME.rut`.
pub enum ChildLookup {
    /// a child file read; `canon` is its canonical identity (the
    /// cycle guard's key — a symlinked alias repeats it) and `file`
    /// the file's root-relative display record
    Found {
        text: String,
        canon: String,
        file: String,
    },
    /// both spellings exist — `NAME/<child file>` AND `NAME.rut`;
    /// which mounts is ambiguous, named loudly
    Ambiguous,
    /// the directory exists but carries no module file (and no
    /// `NAME.rut` beside it)
    NoModRut,
    /// nothing there under either spelling
    Missing,
}

/// The directory a `mod NAME;` declaration mounts its child in — the
/// parent FILE's directory, never a directory named after the parent's
/// mod path. `mod b;` in `m/a.rut` probes beside `a.rut` (`m/`), so the
/// child is `m/b.rut` / `m/b/mod.rut`; the root file (`mod.rut`,
/// `mod.d.rut`, a spelled surface) mounts at the package root (`""`).
///
/// THE ONE HOME of the rule: every lane that holds a parent's
/// root-relative record derives its probe base here — the source-zip
/// read and the FS walk alike — and the pack gate reads the record the
/// mount laid down. A lane that joins the parent's MOD PATH as a
/// directory is the mirror this law deleted.
pub fn child_dir(parent_file: &str) -> &str {
    parent_file
        .rsplit_once('/')
        .map(|(dir, _)| dir)
        .unwrap_or("")
}

/// The two root-relative spellings a `mod NAME;` in `parent_file`
/// probes: the directory form beside the declaring file
/// (`<dir>/NAME/<child_file>`) and the single-file form
/// (`<dir>/NAME.rut`). `child_file` is the caller's flavor (`mod.rut`
/// for a lib body tree, `mod.d.rut` for a host surface tree).
pub(crate) fn child_probes(parent_file: &str, name: &str, child_file: &str) -> (String, String) {
    let dir = child_dir(parent_file);
    let stem = if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    };
    (format!("{stem}/{child_file}"), format!("{stem}.rut"))
}

// ---------------------------------------------------------------------
// the mount core (pure) — and the compile's strict door over it
// ---------------------------------------------------------------------

/// one declared `mod NAME;` edge the mount core resolved through the caller's lookup
pub enum Edge<'a> {
    Found {
        path: &'a str,
        vis: Vis,
        text: String,
        canon: String,
        file: String,
        depth: usize,
    },
    Refused {
        path: &'a str,
        name: &'a str,
        why: Refusal,
        depth: usize,
    },
}

pub enum Refusal {
    Ambiguous,
    NoModRut,
    Missing,
}

/// what the visitor did with a found child
pub enum Child {
    Declares(Vec<(String, Vis)>),
    Childless,
}

/// One recorded child-mount miss — the row the ledger door receives
/// ([`crate::MissWhy::MidEdit`]'s payload, spelled here so the mount
/// core stays program-free). The walk's ledger stores it; the doors
/// render it.
pub struct MidMiss {
    /// the child the declaration names (`util`)
    pub name: String,
    /// the declaring file's display record (`src/mod.rut`)
    pub declaring: String,
    /// the expectation, in the refusal's own spelling (`no
    /// `util/mod.rut` beside it`)
    pub expected: String,
}

/// The mount core: depth-first in declaration order from the root file's own
/// `mod` declarations, every edge resolved through `read`, cycle-guarded by
/// canonical identity, first mount wins on a repeated path. `visit` sees each
/// outcome and answers whether to keep walking. The only `Err` is a cycle or a
/// failing `read`.
pub fn mount_edges(
    root_edges: Vec<(String, Vis)>,
    read: &mut dyn FnMut(&str, &str) -> Result<ChildLookup, String>,
    visit: &mut dyn FnMut(Edge<'_>) -> (Child, bool),
) -> Result<(), String> {
    let mut chain: Vec<String> = Vec::new();
    let mut done: Vec<String> = Vec::new();
    // edge depth: the root's own edges walk at 0, a child edge its
    // parent's + 1 — the budget lanes read it off the edge
    walk_edges("", 0, root_edges, read, visit, &mut chain, &mut done)
}

/// one descent level of the core: resolve `edges` — the `parent`
/// file's own declarations, `depth` levels below it — and recurse into
/// what `visit` declares. The visiting `chain` is the cycle guard
/// (pushed before a found child's descent, popped after); `done`
/// carries the paths already mounted (first mount wins on a repeated
/// declaration).
fn walk_edges(
    parent: &str,
    depth: usize,
    edges: Vec<(String, Vis)>,
    read: &mut dyn FnMut(&str, &str) -> Result<ChildLookup, String>,
    visit: &mut dyn FnMut(Edge<'_>) -> (Child, bool),
    chain: &mut Vec<String>,
    done: &mut Vec<String>,
) -> Result<(), String> {
    // the lookup's answer, narrowed to what the core does with it: the
    // found triple rides the edge, a refusal carries its why
    enum Resolved {
        Found {
            text: String,
            canon: String,
            file: String,
        },
        Refused(Refusal),
    }
    for (name, vis) in edges {
        let path = if parent.is_empty() {
            name.clone()
        } else {
            format!("{parent}/{name}")
        };
        if done.iter().any(|p| p == &path) {
            continue; // first mount wins (a repeated declaration)
        }
        let resolved = match read(parent, &name)? {
            ChildLookup::Found { text, canon, file } => Resolved::Found { text, canon, file },
            ChildLookup::Ambiguous => Resolved::Refused(Refusal::Ambiguous),
            ChildLookup::NoModRut => Resolved::Refused(Refusal::NoModRut),
            ChildLookup::Missing => Resolved::Refused(Refusal::Missing),
        };
        match resolved {
            Resolved::Found { text, canon, file } => {
                if chain.contains(&canon) {
                    return Err(format!(
                        "cyclic mod: `{name}` ({file}) is already being mounted"
                    ));
                }
                chain.push(canon.clone());
                let (child, keep) = visit(Edge::Found {
                    path: &path,
                    vis,
                    text,
                    canon,
                    file,
                    depth,
                });
                if !keep {
                    return Ok(()); // the visitor stopped the walk
                }
                if let Child::Declares(declared) = child {
                    walk_edges(&path, depth + 1, declared, read, visit, chain, done)?;
                }
                chain.pop();
                done.push(path);
            }
            Resolved::Refused(why) => {
                let (_, keep) = visit(Edge::Refused {
                    path: &path,
                    name: &name,
                    why,
                    depth,
                });
                if !keep {
                    return Ok(()); // the visitor stopped the walk
                }
            }
        }
    }
    Ok(())
}

/// the `mod` declarations of a parsed file, in source order
pub(crate) fn mod_edges_of(ast: &Ast) -> Vec<(String, Vis)> {
    let mut out = Vec::new();
    for it in ast.root().items(ast) {
        let ItemRef::ModDecl(h) = it else {
            continue;
        };
        let d = h.get(ast);
        out.push((ast.name(d.name.ident).to_string(), d.vis()));
    }
    out
}

/// Mount a file's mod tree: parse `root_text`, resolve every
/// `ModDecl` against `read(parent_mod_path, name)`, recursively —
/// the compile's RECORDING DOOR over the pure core [`mount_edges`]:
/// a lookup miss is recorded through `miss`, naming the declaring
/// file and the spellings it probed. Cycle-guarded by canonical file
/// identity: a file already in the current mount chain is the loud
/// `cyclic mod` error (the dep walk's `cyclic use` mirrored); a
/// repeated NAME mounts once (first mount wins). The root's own
/// identity (`root_canon`) opens the chain — a child aliasing back
/// onto the root file is a cycle too.
///
/// The flavor is explicit: `mode` is the parse mode the tree speaks
/// ([`Mode::Impl`] for a lib body tree, [`Mode::Decl`] for a host
/// surface tree) and `child_file` the directory form's module file
/// name the lookup resolves against (`"mod.rut"` / `"mod.d.rut"`) —
/// the diagnostics name that spelling (the single-file form spells
/// itself). The ROOT is always the directory form (`mod.rut`/`mod.d.rut`
/// beside the manifest) — only child edges carry two spellings.
///
/// A file that fails to PARSE mounts with no children: the syntax
/// error is the compile's loud half, and decl-walking a broken file
/// would guess. A child the lookup cannot resolve RECORDS a
/// [`MidMiss`] through `miss` and mounts childless the same way —
/// the walk continues, and the doors apply the policy (the CLI's
/// run/bin doors refuse on the recorded row, the editor reads it as
/// a hint; the compile's use-site miss stays the loud half). The
/// only remaining `Err` is a cycle.
pub(crate) fn mount_mod_children(
    root_text: &str,
    root_canon: &str,
    mode: Mode,
    child_file: &str,
    read: &mut dyn FnMut(&str, &str) -> Result<ChildLookup, String>,
    miss: &mut dyn FnMut(MidMiss),
) -> Result<BTreeMap<String, ModSource>, String> {
    let p = parse_with_recover(root_text.to_string(), mode);
    if !p.ast().is_clean() {
        return Ok(BTreeMap::new()); // the compile reports the syntax, loudly
    }
    let root_edges = mod_edges_of(p.ast());
    let mut out = BTreeMap::new();
    // the declaring file's RECORD, by mod path — the refusal messages
    // name it ([`rut_lir::check::display`]): the root speaks the
    // directory form, each cleanly parsed child its own root-relative
    // path
    let mut files: BTreeMap<String, String> =
        BTreeMap::from([(String::new(), child_file.to_string())]);
    // a cycle keeps the loud Err — the one refusal the recording law
    // keeps (the mount cannot continue honestly into a loop)
    let mut cycle: Option<String> = None;
    let mut visit = |e: Edge<'_>| -> (Child, bool) {
        match e {
            Edge::Found {
                path,
                vis,
                text,
                canon,
                file,
                depth: _,
            } => {
                // the root's own identity opens the chain — a child
                // aliasing back onto the root file is a cycle too (the
                // core's chain sees only the children's canons)
                if canon == root_canon {
                    let name = path.rsplit('/').next().unwrap_or(path);
                    cycle = Some(format!(
                        "cyclic mod: `{name}` ({file}) is already being mounted"
                    ));
                    return (Child::Childless, false);
                }
                // the child parses to its OWN module root — its
                // declarations are the next edges; a broken parse
                // mounts childless (the compile reports the syntax,
                // loudly)
                let cp = parse_with_recover(text.clone(), mode);
                let child = if cp.ast().is_clean() {
                    files.insert(path.to_string(), file.clone());
                    Child::Declares(mod_edges_of(cp.ast()))
                } else {
                    Child::Childless
                };
                out.insert(
                    path.to_string(),
                    ModSource {
                        path: path.to_string(),
                        vis,
                        text,
                        file,
                    },
                );
                (child, true)
            }
            Edge::Refused {
                path,
                name,
                why,
                depth: _,
            } => {
                // THE RECORD LAW: a lookup miss is a ledger row (the
                // mid-edit arm), not an Err — the walk continues past
                // it exactly as it continues past a broken parse (the
                // doors apply the policy; the compile's use-site miss
                // is the loud half). `path` is the refused edge's own
                // (would-be) mount path — the declaring file is the
                // parent's; `expected` keeps the old refusal's
                // spelling so the doors' text carries the same
                // content the strict Err named.
                let parent = path.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
                let parent_file = files.get(parent).map(String::as_str);
                let expected = match why {
                    Refusal::Ambiguous => format!(
                        "both `{name}/{child_file}` and `{name}.rut` exist; \
                         the mount is ambiguous — keep one"
                    ),
                    Refusal::NoModRut => format!("`{name}/` has no `{child_file}`"),
                    Refusal::Missing => format!("no `{name}/{child_file}` beside it"),
                };
                miss(MidMiss {
                    name: name.to_string(),
                    declaring: rut_lir::check::display(parent, parent_file),
                    expected,
                });
                (Child::Childless, true)
            }
        }
    };
    mount_edges(root_edges, read, &mut visit)?;
    match cycle {
        Some(msg) => Err(msg),
        None => Ok(out),
    }
}
