//! The driver-side collection (the compile lane's plumbing): every
//! mounted file parses to its own module root and its declarations
//! are collected with the mod path attached.

use std::collections::BTreeMap;

use rut_ast::parser::{parse_with_recover, Mode};
use rut_ast::{Ast, ItemRef, Linkage, Vis};

use crate::session::{Mounted, MountedBody};

/// One collected declaration: the name, the visibility it was declared
/// with, the kind, the fn async marker, and — for a `pub use`
/// re-export row — the full path it re-exports (`use a::b::{ c }` →
/// `[a, b, c]`). The path is what makes the row an EDGE: law 5's walk
/// follows it to the declaring module (a row that is not a re-export
/// carries none).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeclRow {
    pub name: String,
    pub vis: Vis,
    pub kind: DeclKind,
    /// the decl's async marker (plan10 phase 3): the unbound-use law
    /// speaks the async gap only for an async row — a plain `pub async
    /// fn` crosses through its start wrapper now, so what still binds
    /// nothing is the generic shape
    pub is_async: bool,
    /// the re-exported path ([`DeclKind::Use`] only): the use's spelled
    /// head and interior segments, then the imported name
    pub path: Option<Vec<String>>,
}

/// The declaration kinds the collection records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DeclKind {
    Fn,
    Struct,
    Enum,
    Class,
    Interface,
    Alias,
    ModuleConst,
    /// a `mod NAME;` declaration (the mounted child's edge)
    Mod,
    /// a `pub use` re-export edge — the imported name joins the
    /// module's surface as a row carrying the use's declared vis AND
    /// the full path it re-exports (a private `use` imports only: no
    /// row, unchanged). The leaf gates read it like any decl; law 5's
    /// walk follows its [`DeclRow::path`] to the DECLARING module
    Use,
    /// a `host fn` surface row (a `type = "host"` pkg's `.d.rut`
    /// files) — the leaf a qualified use validates against
    HostFn,
}

/// One mounted file, parsed: its mod path (`""` = the pkg root) and
/// the declarations collected off its own root (the module is never
/// spliced into the parent's).
pub(crate) struct ModuleUnit {
    pub path: String,
    pub decls: Vec<DeclRow>,
}

/// A package's mounted module set, parsed per file — the phase-2
/// plumbing the compile lanes see; phase 3 gates resolution and
/// visibility on it.
#[derive(Default)]
pub(crate) struct ModuleSet {
    /// the root unit first (`""`), then the children in mod-path order
    pub units: Vec<ModuleUnit>,
}

/// Collect a pkg's module set: every mounted file parses to its own
/// root with its mod path attached, and the declarations are gathered.
/// Answers the set PLUS the loud problems (a declared child with no
/// mounted module, a mounted module nothing declares, a child that
/// fails to parse) — the caller folds each into its diagnostics. A
/// pkg with no mod children collects to the root unit alone.
///
/// The flavor rides the body: a source body speaks Impl and names
/// `mod.rut`; a host body (`type = "host"`) speaks Decl over its
/// retained surface text (`root_surface`) and names `mod.d.rut` — the
/// same files the mount staged, re-parsed for their declaration
/// rows (the host rows ride as [`DeclKind::HostFn`], so a qualified
/// use validates against the path-carrying tree). A hand-built host
/// body with no retained surface (`core`, a `.host(..)` mount)
/// collects no root unit — its rows carry no mod tree to speak of.
pub(crate) fn collect_module_set(spec: &str, pkg: &Mounted) -> (ModuleSet, Vec<String>) {
    let mut problems: Vec<String> = Vec::new();
    let mut set = ModuleSet::default();
    // the flavor: a host body's tree speaks Decl and mounts
    // `NAME/mod.d.rut`; everything else is the lib shape
    let host = matches!(&pkg.body, MountedBody::Host { .. });
    let (mode, child_file) = if host {
        (Mode::Decl, crate::decl::DECL_CHILD_FILE)
    } else {
        (Mode::Impl, "mod.rut")
    };
    // the root unit: the body text (source bodies and host surfaces —
    // a compiled root's children still collect below, the root's AST
    // rides the binary)
    let root_declares: BTreeMap<String, Vis> = match &pkg.body {
        MountedBody::Source { text, is_decl } => {
            let m = if *is_decl { Mode::Decl } else { Mode::Impl };
            // the body stays mounted (the match borrows) — clone to move
            let p = parse_with_recover(text.to_string(), m);
            if !p.ast().is_clean() {
                problems.extend(
                    p.ast()
                        .errors()
                        .iter()
                        .map(|d| format!("`{spec}` (mod.rut): {}", d.msg)),
                );
                BTreeMap::new()
            } else {
                let decls = decl_rows(p.ast());
                let declared: BTreeMap<String, Vis> = decls
                    .iter()
                    .filter(|d| d.kind == DeclKind::Mod)
                    .map(|d| (d.name.clone(), d.vis))
                    .collect();
                set.units.push(ModuleUnit {
                    path: String::new(),
                    decls,
                });
                declared
            }
        }
        MountedBody::Host {
            root_surface: Some(text),
            ..
        } => {
            // the surface stays mounted (the match borrows) — clone to move
            let p = parse_with_recover(text.to_string(), Mode::Decl);
            if !p.ast().is_clean() {
                problems.extend(
                    p.ast()
                        .errors()
                        .iter()
                        .map(|d| format!("`{spec}` ({child_file}): {}", d.msg)),
                );
                BTreeMap::new()
            } else {
                let mut decls = decl_rows(p.ast());
                // the manifest consts ride the root's rows: they bind
                // BARE at the pkg's root (the surface grammar has no
                // `static` spelling), so the leaf gate reads them like
                // any declared name — `use calc_host::{ PI }` names a
                // row the pkg did declare
                if let MountedBody::Host { consts, .. } = &pkg.body {
                    for (name, _ty, _bits) in consts {
                        if !decls.iter().any(|d| &d.name == name) {
                            decls.push(DeclRow {
                                name: name.clone(),
                                vis: Vis::Pub,
                                kind: DeclKind::ModuleConst,
                                is_async: false,
                                path: None,
                            });
                        }
                    }
                }
                let declared: BTreeMap<String, Vis> = decls
                    .iter()
                    .filter(|d| d.kind == DeclKind::Mod)
                    .map(|d| (d.name.clone(), d.vis))
                    .collect();
                set.units.push(ModuleUnit {
                    path: String::new(),
                    decls,
                });
                declared
            }
        }
        _ => BTreeMap::new(),
    };
    // the children, mod-path order — each its own module root
    let mut child_decls: BTreeMap<String, BTreeMap<String, Vis>> = BTreeMap::new();
    for (path, m) in &pkg.mods {
        // the child file's text stays mounted (the map borrows) — clone
        // to move into the child parse
        let p = parse_with_recover(m.text.clone(), mode);
        if !p.ast().is_clean() {
            problems.extend(
                p.ast()
                    .errors()
                    .iter()
                    .map(|d| format!("`{spec}` ({}): {}", m.file, d.msg)),
            );
            child_decls.insert(path.clone(), BTreeMap::new());
            set.units.push(ModuleUnit {
                path: path.clone(),
                decls: vec![],
            });
            continue;
        }
        let decls = decl_rows(p.ast());
        let declared: BTreeMap<String, Vis> = decls
            .iter()
            .filter(|d| d.kind == DeclKind::Mod)
            .map(|d| (d.name.clone(), d.vis))
            .collect();
        child_decls.insert(path.clone(), declared);
        set.units.push(ModuleUnit {
            path: path.clone(),
            decls,
        });
    }
    // every DECLARED child must be mounted (the loader's law; a
    // hand-offered pkg that disagrees is named, never guessed around)
    // the declaring file's record: the mounted child's own path, the
    // root's flavor spelling
    let file_of = |path: &str| -> Option<&str> {
        pkg.mods
            .get(path)
            .map(|m| m.file.as_str())
            .or(if path.is_empty() {
                Some(child_file)
            } else {
                None
            })
    };
    let mut check_declared = |parent: &str, declared: &BTreeMap<String, Vis>| {
        for name in declared.keys() {
            let child = if parent.is_empty() {
                name.clone()
            } else {
                format!("{parent}/{name}")
            };
            if !pkg.mods.contains_key(&child) {
                let file = rut_lir::check::display(parent, file_of(parent));
                problems.push(format!(
                    "`mod {name};` in `{spec}`'s {file} — no `{child}` module is mounted \
                     (the loader mounts `{child}/{child_file}` beside it)"
                ));
            }
        }
    };
    check_declared("", &root_declares);
    for (path, declared) in &child_decls {
        check_declared(path, declared);
    }
    // and every MOUNTED child must be declared — declarations are the
    // graph, never a directory listing
    for path in pkg.mods.keys() {
        let (parent, name) = match path.rsplit_once('/') {
            Some((p, n)) => (p.to_string(), n.to_string()),
            None => (String::new(), path.clone()),
        };
        let declared = if parent.is_empty() {
            &root_declares
        } else {
            match child_decls.get(&parent) {
                Some(d) => d,
                // the parent itself failed to parse / is missing — its
                // own problem is already reported above
                None => continue,
            }
        };
        if !declared.contains_key(&name) {
            let mounted = pkg.mods.get(path).map(|m| m.file.as_str());
            problems.push(format!(
                "`{spec}`'s `{}` is mounted but no `mod {name};` declares it — \
                 declarations are the graph: spell `mod {name};` in {}",
                rut_lir::check::display(path, mounted),
                rut_lir::check::display(&parent, file_of(&parent)),
            ));
        }
    }
    (set, problems)
}

/// The declaration rows off one parsed file. `pub(crate)`: the graph
/// compiler's dep tables run it per module — a module's rows are the
/// qualified-use leaf gate's reads. A `pub use`'s imported names ride
/// as [`DeclKind::Use`] re-export rows — the use's declared vis and
/// the full re-exported path on each, so the row is an EDGE and law
/// 5's walk can land it on the declaring module; a private `use`
/// contributes nothing.
pub(crate) fn decl_rows(ast: &Ast) -> Vec<DeclRow> {
    let mut out = Vec::new();
    for it in ast.root().items(ast) {
        // a `pub use` re-export EDGE, not a private import: the
        // imported names join the module's surface as rows carrying
        // the use's declared vis — the leaf gates read them like any
        // decl. A private `use` stays what it was: an import, no row.
        if let ItemRef::Use(h) = it {
            let d = h.get(ast);
            if d.vis() != Vis::Self_ {
                // the row NAMES its target: the use's spelled path
                // (head + interior) then the imported name
                let path: Vec<String> = d
                    .path
                    .iter()
                    .map(|n| ast.name(n.ident).to_string())
                    .collect();
                for n in &d.names {
                    let name = ast.name(n.ident).to_string();
                    let mut row_path = path.clone();
                    row_path.push(name.clone());
                    out.push(DeclRow {
                        name,
                        vis: d.vis(),
                        kind: DeclKind::Use,
                        is_async: false,
                        path: Some(row_path),
                    });
                }
            }
            continue;
        }
        let (name, vis, kind, is_async) = match it {
            // a `host fn` surface row — the host tree's leaf decl: the
            // declaring `pub` rides it, so a qualified use validates
            // (`pub host fn` crosses, a bare `host fn` is private).
            // The crossing row IS an FnNode — the LINKAGE keys the
            // arm, never a node split; the guard rides FIRST
            ItemRef::Fn(h) if matches!(h.get(ast).linkage(), Linkage::Host) => {
                let d = h.get(ast);
                (d.name.ident, d.vis(), DeclKind::HostFn, d.is_async())
            }
            ItemRef::Fn(h) => {
                let d = h.get(ast);
                (d.name.ident, d.vis(), DeclKind::Fn, d.is_async())
            }
            ItemRef::Alias(h) => {
                let d = h.get(ast);
                (d.name.ident, d.vis(), DeclKind::Alias, false)
            }
            ItemRef::ModuleConst(h) => {
                let d = h.get(ast);
                (d.name.ident, d.vis(), DeclKind::ModuleConst, false)
            }
            ItemRef::Enum(h) => {
                let d = h.get(ast);
                (d.name.ident, d.vis(), DeclKind::Enum, false)
            }
            ItemRef::Struct(h) => {
                let d = h.get(ast);
                (d.name.ident, d.vis(), DeclKind::Struct, false)
            }
            ItemRef::Class(h) => {
                let d = h.get(ast);
                (d.name.ident, d.vis(), DeclKind::Class, false)
            }
            ItemRef::Interface(h) => {
                let d = h.get(ast);
                (d.name.ident, d.vis(), DeclKind::Interface, false)
            }
            ItemRef::ModDecl(h) => {
                let d = h.get(ast);
                (d.name.ident, d.vis(), DeclKind::Mod, false)
            }
            _ => continue,
        };
        out.push(DeclRow {
            name: ast.name(name).to_string(),
            vis,
            kind,
            is_async,
            path: None,
        });
    }
    out
}
