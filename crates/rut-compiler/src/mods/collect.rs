//! The compile lane's collection (the mod law's consumer half): every
//! mounted file's declarations are collected with its mod path
//! attached — read off the package's `ModuleFiles` map (the mount paid
//! the parse once; the mounted-doc law).

use std::collections::{BTreeMap, HashSet};

use rut_ast::{ItemRef, Linkage, ModuleFiles, Vis};

use crate::session::Pkg;

/// One collected declaration: the name, the visibility it was declared
/// with, the kind, the fn async marker, and — for a `pub use`
/// re-export row — the full path it re-exports (`use a::b::{ c }` →
/// `[a, b, c]`). The path is what makes the row an EDGE: law 5's walk
/// follows it to the declaring module (a row that is not a re-export
/// carries none).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeclRow {
    pub(crate) name: String,
    pub(crate) vis: Vis,
    pub(crate) kind: DeclKind,
    /// the decl's async marker (plan10 phase 3): the unbound-use law
    /// speaks the async gap only for an async row — a plain `pub async
    /// fn` crosses through its start wrapper now, so what still binds
    /// nothing is the generic shape
    pub(crate) is_async: bool,
    /// the re-exported path ([`DeclKind::Use`] only): the use's spelled
    /// head and interior segments, then the imported name
    pub(crate) path: Option<Vec<String>>,
}

/// The declaration kinds the collection records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DeclKind {
    Fn,
    Enum,
    Struct,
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
    /// a `host fn` row of any package's module tree — the leaf a
    /// qualified use validates against
    HostFn,
}

/// One mounted file: its mod path (`""` = the pkg root) and the
/// declarations collected off its own items (the module is never
/// spliced into the parent's).
pub(crate) struct ModuleUnit {
    pub(crate) path: String,
    pub(crate) decls: Vec<DeclRow>,
}

/// A package's mounted module set, read off its module-file map — the phase-2
/// plumbing the compile lanes see; phase 3 gates resolution and
/// visibility on it.
#[derive(Default)]
pub(crate) struct ModuleSet {
    /// the root unit first (`""`), then the children in mod-path order
    pub(crate) units: Vec<ModuleUnit>,
}

/// Collect a pkg's module set off its `ModuleFiles` map — no parse here.
/// One unit per module file in mount order (the root, then the children
/// in mod-path order), each carrying its own file's declarations. Answers
/// the set PLUS the loud problems (a declared child with no mounted
/// module, a mounted module nothing declares, a child that fails to
/// parse) — the caller folds each into its diagnostics. A pkg with no
/// mod children collects to the root unit alone.
///
/// ONE flavor: every pkg is source. A `host fn` row rides as
/// [`DeclKind::HostFn`], so a qualified use validates against the
/// path-carrying tree. A file that did not parse contributes its own
/// diags as problems and an empty unit — its rows would be a guess.
pub(crate) fn collect_module_set(label: &str, pkg: &Pkg) -> (ModuleSet, Vec<String>) {
    let files = &pkg.files;
    let layout = &pkg.layout;
    let broken: HashSet<&str> = files.broken_files().collect();
    let mut problems: Vec<String> = Vec::new();
    let mut set = ModuleSet::default();
    // the units, in mount order — a broken file's own diags are problems
    // (the file's record names it: the root speaks `mod.rut`, each
    // child its own root-relative path), and its decls stay empty
    for key in files.keys() {
        let display = layout.display(key);
        if broken.contains(key) {
            for d in files
                .ast()
                .errors()
                .iter()
                .filter(|d| d.file.as_deref() == Some(key))
            {
                problems.push(format!("`{label}` ({display}): {}", d.msg));
            }
            set.units.push(ModuleUnit {
                path: key.to_string(),
                decls: vec![],
            });
            continue;
        }
        set.units.push(ModuleUnit {
            path: key.to_string(),
            decls: decl_rows(files, key),
        });
    }
    // the `mod NAME;` edges each cleanly read file declares: name → vis
    let declared_of = |file: &str| -> Option<BTreeMap<String, Vis>> {
        set.units
            .iter()
            .find(|u| u.path == file && !broken.contains(u.path.as_str()))
            .map(|u| {
                u.decls
                    .iter()
                    .filter(|d| d.kind == DeclKind::Mod)
                    .map(|d| (d.name.clone(), d.vis))
                    .collect()
            })
    };
    let child_file = "mod.rut";
    // every DECLARED child must be mounted (the loader's law; a
    // hand-offered pkg that disagrees is named, never guessed around) —
    // the declaring file's record spells the refusal
    for unit in &set.units {
        let parent = unit.path.as_str();
        if broken.contains(parent) {
            continue;
        }
        for name in unit
            .decls
            .iter()
            .filter(|d| d.kind == DeclKind::Mod)
            .map(|d| &d.name)
        {
            let child = crate::ModuleTree::child_path(parent, name);
            if !layout.has_scope(&child) {
                problems.push(format!(
                    "`mod {name};` in `{label}`'s {} — no `{child}` module is mounted \
                     (the loader mounts `{child}/{child_file}` beside it)",
                    layout.display(parent),
                ));
            }
        }
    }
    // and every MOUNTED child must be declared — declarations are the
    // graph, never a directory listing (a parent that did not parse
    // has its own problem already reported above)
    for path in layout.mounted() {
        let (parent, name) = match path.rsplit_once('/') {
            Some((p, n)) => (p, n),
            None => ("", path),
        };
        let Some(declared) = declared_of(parent) else {
            continue;
        };
        if !declared.contains_key(name) {
            problems.push(format!(
                "`{label}`'s `{}` is mounted but no `mod {name};` declares it — \
                 declarations are the graph: spell `mod {name};` in {}",
                layout.display(path),
                layout.display(parent),
            ));
        }
    }
    (set, problems)
}

/// The declaration rows off one module file of a package — the items
/// whose module file is the row keyed `key` (`ModuleFiles::id`).
/// `pub(crate)`: the graph compiler's dep tables run it per module — a
/// module's rows are the qualified-use leaf gate's reads. A `pub use`'s
/// imported names ride as [`DeclKind::Use`] re-export rows — the use's
/// declared vis and the full re-exported path on each, so the row is an
/// EDGE and law 5's walk can land it on the declaring module; a private
/// `use` contributes nothing.
pub(crate) fn decl_rows(files: &ModuleFiles, key: &str) -> Vec<DeclRow> {
    let Some(id) = files.id(key) else {
        return Vec::new();
    };
    let ast = files.ast();
    let mut out = Vec::new();
    for it in ast.root().items(ast) {
        if it.module_file_span(ast).module_file != id {
            continue;
        }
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
                    .map(|n| files.text(n.module_file_span()).to_string())
                    .collect();
                for n in &d.names {
                    let name = files.text(n.module_file_span()).to_string();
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
            // a `host fn` row — any package's leaf decl: the declaring
            // `pub` rides it, so a qualified use validates (`pub host
            // fn` crosses, a bare `host fn` is private). The crossing
            // row IS an FnNode — the LINKAGE keys the arm, never a
            // node split; the guard rides FIRST
            ItemRef::Fn(h) if matches!(h.get(ast).linkage(), Linkage::Host) => {
                let d = h.get(ast);
                (d.name, d.vis(), DeclKind::HostFn, d.is_async())
            }
            ItemRef::Fn(h) => {
                let d = h.get(ast);
                (d.name, d.vis(), DeclKind::Fn, d.is_async())
            }
            ItemRef::Alias(h) => {
                let d = h.get(ast);
                (d.name, d.vis(), DeclKind::Alias, false)
            }
            ItemRef::ModuleConst(h) => {
                let d = h.get(ast);
                (d.name, d.vis(), DeclKind::ModuleConst, false)
            }
            ItemRef::Enum(h) => {
                let d = h.get(ast);
                (d.name, d.vis(), DeclKind::Enum, false)
            }
            ItemRef::Struct(h) => {
                let d = h.get(ast);
                (d.name, d.vis(), DeclKind::Struct, false)
            }
            ItemRef::Interface(h) => {
                let d = h.get(ast);
                (d.name, d.vis(), DeclKind::Interface, false)
            }
            ItemRef::ModDecl(h) => {
                let d = h.get(ast);
                (d.name, d.vis(), DeclKind::Mod, false)
            }
            _ => continue,
        };
        out.push(DeclRow {
            name: files.text(name.module_file_span()).to_string(),
            vis,
            kind,
            is_async,
            path: None,
        });
    }
    out
}
