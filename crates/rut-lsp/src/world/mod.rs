//! The mounted world — the session's accumulated language facts, ONE
//! store: every file the session knows (the prelude, the walked deps,
//! the workspace pushes, the open documents) is one [`File`] in one
//! [`World`], keyed by origin. Opening a document adopts the file its
//! loader lane laid down under that origin; syncing re-parses it in place;
//! an open file's buffer is the truth for every reader. No second
//! store, no side parameter carrying a file's own identity.
//!
//! Two read layers live beside the store (the lsp-features survey §3.2
//! design): the **decl layer** (the files' decl maps — types, fns,
//! fields, enum members, module consts, import names, all keyed on the
//! nodes' own recorded name spans, plus the file's name inventory —
//! see [`decls`]) and the **locals record** ([`locals`] — every
//! fn-local binding as
//! `{ name, name.span, scope_span, kind, ty }`, shadow-correct
//! resolve). Both are built ONCE per file version and stored on the
//! [`File`] beside its document (the ownership law: a derived pass
//! belongs to the consumer that asks, never a cell behind the tree).
//! `resolve::ty_infer` is the display-side type heuristic
//! both consume — one layer DOWN, in `resolve`. Heuristic, like the classifier: a miss is an empty
//! answer, never wrong text.
//!
//! Layout: [`World`]/[`File`]/[`Stamp`] here, the per-file doors in
//! `decls` and `locals`, `ty` (the shared vocabulary — TyForm and the
//! `Ty` value
//! type), and the per-node `views/` (a view's verbatim text is a
//! span×src join on the owning file's document); the resolver family
//! that answers the cross-file questions lives one layer down in
//! `resolve` (`scope`, `exports`, `member`, `pkg`, `ty_infer`), the
//! file-module namespace walk in `resolve::mods` — the adapters over
//! rut-compiler's pure laws. The layers above spell this one — never the
//! reverse.

pub(crate) mod decls;
pub(crate) mod locals;
pub(crate) mod ty;
pub(crate) mod views;

pub(crate) use decls::{decls_of, DeclMap};
pub(crate) use locals::{BindKind, Binding, Locals};

use std::collections::HashMap;

use rut_ast::{Interner, TreeIndex};

use crate::doc::Document;

/// a rooted path, lexically normalized — `.` dropped, `..` collapsed
/// segment by segment (a path dep's origins carry the joined `..` —
/// the walk never munges them; the KEY reads through). No `std::path`
/// (the crate's law): the string walk the hosts' env resolves with.
pub(crate) fn lexical(path: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            s => out.push(s),
        }
    }
    format!("/{}", out.join("/"))
}

/// one physical file's identity — the path its origin names, however
/// the mounting lane spelled it: the workspace indexer's uri
/// (`file:///ws/app/src/index.rut`) and the dep walk's rooted string
/// (`/ws/app/src/index.rut`) are ONE file, lexically normalized. An
/// origin naming no rooted path (the prelude's store copies, a store
/// key, a virtual-fs uri) is its own key. THE STORE's key law — the
/// `by_origin` map is keyed through it (the resolver's pkg facts live
/// one layer down; the store names no layer above).
pub(crate) fn file_key(origin: &str) -> String {
    let path = origin.strip_prefix("file://").unwrap_or(origin);
    if path.starts_with('/') {
        lexical(path)
    } else {
        origin.to_string()
    }
}

pub(crate) type FileId = u32;

/// how a file entered the session: the boot prelude, the dep walk, the host's
/// workspace push (`index_file`), or an open document no loader
/// ever mounted. Scratch files are visible only as themselves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lane {
    Prelude,
    Dep,
    Workspace,
    Scratch,
}

/// a file's identity, complete the moment it mounts and replaced only by a later
/// push under the same origin. A plain record: many construction sites, no
/// invariant beyond "the fields spell one file's provenance".
#[derive(Debug, Clone)]
pub(crate) struct Stamp {
    pub lane: Lane,
    pub origin: String, // the replace key: a uri, a rooted path, or a store copy
    pub src_path: Option<String>, // an embedded source's true store path (the prelude)
    pub package: Option<String>, // the manifest name an import's bare specifier spells
    /// the module path — the file's path relative to its package's `src/`
    /// shell (`index.rut`, `a/b.rut`, `a/b/index.rut`); `None` is not a
    /// package file
    pub module_path: Option<String>,
    /// the module name — [`rut_compiler::ModuleEdges::name_of`] of the
    /// module path, computed at the stamp; `""` is the package root
    pub module_name: Option<String>,
}

impl Stamp {
    /// the name for a module path: the one module path → name law,
    /// applied at the stamp so no reader re-derives it
    fn name_of(module_path: Option<&str>) -> Option<String> {
        module_path.map(rut_compiler::ModuleEdges::name_of)
    }

    /// an open document no loader ever mounted — origin only
    pub(crate) fn scratch(uri: &str) -> Stamp {
        Stamp {
            lane: Lane::Scratch,
            origin: uri.to_string(),
            src_path: None,
            package: None,
            module_path: None,
            module_name: None,
        }
    }

    /// the host's workspace push (`index_file`): the package name the
    /// host knows beside the module path the scan pushes (the file's path
    /// relative to its project's `src/` shell)
    pub(crate) fn workspace(uri: &str, pkg: Option<&str>, module_path: Option<&str>) -> Stamp {
        Stamp {
            lane: Lane::Workspace,
            origin: uri.to_string(),
            src_path: None,
            package: pkg.map(str::to_string),
            module_path: module_path.map(str::to_string),
            module_name: Stamp::name_of(module_path),
        }
    }

    /// a mounted dep file — the flat shape (module path `None`) or one
    /// module file of the dep's tree (its own-package import edges
    /// reach it from `src/index.rut`)
    pub(crate) fn dep(name: &str, uri: &str, module_path: Option<&str>) -> Stamp {
        Stamp {
            lane: Lane::Dep,
            origin: uri.to_string(),
            src_path: None,
            package: Some(name.to_string()),
            module_path: module_path.map(str::to_string),
            module_name: Stamp::name_of(module_path),
        }
    }
}

/// One file in the session's world: the document (tree KEPT), its
/// identity stamp, whether it is open (an open file's buffer is the
/// truth for every reader), and the three derived records built once
/// per version — the tree index, the decl map (with the name
/// inventory), and the locals. A plain record: many construction
/// sites (the boot prelude, the dep
/// walk, the workspace scan, the doc sync), no invariant beyond
/// "the records describe doc".
pub(crate) struct File {
    /// the document — the pipeline owner (text, tokens, tree) the
    /// views join over
    pub doc: Document,
    /// the per-file stamp — lane/origin/package/module path/module name,
    /// ONE record built at the mount site
    pub stamp: Stamp,
    /// an open file's buffer is the truth
    pub open: bool,
    /// the tree index — the derived geometry (the cursor query and
    /// the parent rows), built once per file version
    pub index: TreeIndex,
    /// the decl map — node addresses + the name inventory, built
    /// once per file version
    pub decls: DeclMap,
    /// the locals — every fn-local binding, built once per file
    /// version
    pub locals: Locals,
}

impl File {
    /// parse mounted source into a world file — closed (a loader's
    /// lane laid it down; the buffer opens later). Takes the session's
    /// name table by `&mut`: the world owns ONE table, every file it
    /// mounts interns into it (the one-way interner law, R3).
    pub(crate) fn from_src(names: &mut Interner, stamp: Stamp, src: String) -> File {
        let doc = Document::parse(src, names);
        let index = TreeIndex::build(doc.ast());
        let decls = decls_of(&doc);
        let locals = Locals::over(&doc);
        File {
            doc,
            stamp,
            open: false,
            index,
            decls,
            locals,
        }
    }

    /// an open document no loader ever mounted
    pub(crate) fn open_scratch(names: &mut Interner, uri: &str, src: String) -> File {
        let mut f = File::from_src(names, Stamp::scratch(uri), src);
        f.open = true;
        f
    }

    /// the caret's node — the byte under it, else the byte just
    /// before (a cursor sitting on a token's end reads that token —
    /// the old token scan's boundary convention). THE one probe:
    /// every feature's classification (the resolver's
    /// `resolve::cursor`) rides it.
    pub(crate) fn node_at_caret(&self, pos: u32) -> Option<rut_ast::AnyHandle> {
        self.index
            .node_at(pos)
            .or_else(|| pos.checked_sub(1).and_then(|p| self.index.node_at(p)))
    }

    /// the fence residue at `pos` — the composition the index and the
    /// token window spell together: the index lands on an `ErrorNode`
    /// and the token under `pos` is the residue (a real node at the
    /// cursor owns the answer — `None` here, the consumer walks it;
    /// dead space is neither).
    pub(crate) fn name_at(&self, pos: u32) -> Option<(rut_ast::Span, &str)> {
        let h = self.index.node_at(pos)?;
        if !h.is::<rut_ast::ErrorNode>() {
            return None;
        }
        self.doc.token_at(pos)
    }
}

/// the session's world — every file the session knows, in store order
/// (mount order; the prelude's root is `files[0]`), keyed by origin,
/// and the session's ONE name table (every parse interns into it; ids
/// compare across files because the table is shared). Rebuilt never —
/// the store mutates in place per mount/sync/close.
pub(crate) struct World {
    files: Vec<File>,
    by_origin: HashMap<String, FileId>,
    pub(crate) names: Interner,
}

impl World {
    /// the world as it boots — the engine's embedded tree pre-mounted
    /// (`builtin`'s source files, root first; every other std pkg rides the
    /// dep lane like any third-party lib), the table the prelude was
    /// parsed on moving in as the world's own
    pub(crate) fn new(prelude: Vec<File>, names: Interner) -> World {
        let mut by_origin = HashMap::new();
        let mut files = Vec::with_capacity(prelude.len());
        for (id, file) in prelude.into_iter().enumerate() {
            let key = file_key(&file.stamp.origin);
            by_origin.insert(key, id as FileId);
            files.push(file);
        }
        debug_assert!(!files.is_empty(), "the prelude mounts at least its root");
        World {
            files,
            by_origin,
            names,
        }
    }

    /// the file mounted at `origin` (by identity — either spelling of
    /// its path), if any
    pub(crate) fn get(&self, origin: &str) -> Option<FileId> {
        self.by_origin.get(&file_key(origin)).copied()
    }

    /// the file mounted at `origin`, only when open — the position
    /// queries' gate (a closed file answers no position query)
    pub(crate) fn open(&self, origin: &str) -> Option<FileId> {
        self.get(origin).filter(|id| self.files[*id as usize].open)
    }

    /// the file at `id`
    pub(crate) fn file(&self, id: FileId) -> &File {
        &self.files[id as usize]
    }

    /// THE SYNC LANE's door: the open file's buffer cold re-parses in
    /// place and interns into the world's own table — the SAME table
    /// its document was parsed with (the one-way interner law).
    /// Field-level borrows: `File` and `names` are disjoint.
    pub(crate) fn sync_file(&mut self, id: FileId, src: &str) {
        let World { files, names, .. } = self;
        let f = &mut files[id as usize];
        f.open = true;
        f.doc.sync(src, names);
        f.index = TreeIndex::build(f.doc.ast());
        f.decls = crate::world::decls_of(&f.doc);
        f.locals = Locals::over(&f.doc);
    }

    /// the id of a file in the store — the resolver family's views
    /// carry `&File`, the typed answer (`resolve::Def`) keys files by
    /// id, so a collected view joins back through identity
    pub(crate) fn id_of(&self, f: &File) -> FileId {
        self.files
            .iter()
            .position(|x| std::ptr::eq(x, f))
            .expect("a view's file is a world file") as FileId
    }

    /// THE BINDING REPLACE LAW — mount `file` under its origin:
    ///
    /// - No file under that origin: push at the end, return the new id.
    /// - A file exists: it takes the incoming stamp and keeps `open`.
    ///   An open file keeps its `Document` and `decls` (the incoming
    ///   text is dropped — the buffer is the truth); a closed file
    ///   takes the incoming `Document` and `decls`.
    /// - A `Scratch` file is removed from its slot and pushed at the
    ///   end first (its id changes) — this reproduces the old store
    ///   order, where the indexed copy of a scratch document was
    ///   appended after the mounted world.
    ///
    /// The entry keeps the origin it FIRST mounted under (the spelling
    /// the session's lookups key on); its stamp and text are the latest
    /// lane's — the walk's is the loader's law.
    pub(crate) fn mount(&mut self, mut file: File) -> FileId {
        let key = file_key(&file.stamp.origin);
        let Some(slot) = self.by_origin.get(&key).copied() else {
            let id = self.files.len() as FileId;
            self.by_origin.insert(key, id);
            self.files.push(file);
            return id;
        };
        // the entry keeps the origin it first mounted under
        file.stamp
            .origin
            .clone_from(&self.files[slot as usize].stamp.origin);
        let open = self.files[slot as usize].open;
        file.open = open;
        if open {
            // the buffer is the truth — the incoming text drops (the
            // swap hands the kept document and its records to `file`;
            // the slot's own contents are replaced below either way)
            let slot_file = &mut self.files[slot as usize];
            std::mem::swap(&mut file.doc, &mut slot_file.doc);
            std::mem::swap(&mut file.index, &mut slot_file.index);
            std::mem::swap(&mut file.decls, &mut slot_file.decls);
            std::mem::swap(&mut file.locals, &mut slot_file.locals);
        }
        if matches!(self.files[slot as usize].stamp.lane, Lane::Scratch) {
            // store order: the scratch slot empties, the file rides at
            // the end (the old defs-append order)
            self.by_origin.remove(&key);
            self.remove_slot(slot);
            let id = self.files.len() as FileId;
            self.by_origin.insert(key, id);
            self.files.push(file);
            id
        } else {
            self.files[slot as usize] = file;
            slot
        }
    }

    /// THE CLOSE LAW — the file under `origin` closes: a `Scratch`
    /// file is removed (later files shift down; its ids die), any
    /// other file sets `open = false` and KEEPS its text — the buffer
    /// it held at close is what every reader answers from then on.
    pub(crate) fn close(&mut self, origin: &str) {
        let Some(id) = self.get(origin) else {
            return;
        };
        if matches!(self.files[id as usize].stamp.lane, Lane::Scratch) {
            self.by_origin.remove(&file_key(origin));
            self.remove_slot(id);
        } else {
            self.files[id as usize].open = false;
        }
    }

    /// remove slot `i`: every later file shifts down one, and the
    /// origin index follows (ids are stable only between mutations)
    fn remove_slot(&mut self, i: FileId) {
        self.files.remove(i as usize);
        for id in self.by_origin.values_mut() {
            if *id > i {
                *id -= 1;
            }
        }
    }

    /// every file in store order — Scratch excluded (a scratch file is
    /// visible only as itself: never a store answer)
    pub(crate) fn files(&self) -> impl Iterator<Item = FileId> + '_ {
        let files = &self.files;
        (0..files.len() as FileId)
            .filter(move |id| !matches!(files[*id as usize].stamp.lane, Lane::Scratch))
    }

    /// THE QUERY CHAIN — `from` first (the queried file), then every
    /// non-Scratch file in store order except `from`. This is the old
    /// `[head] + defs` sequence with ONE store behind it: one entry
    /// per origin, no file speaks twice.
    pub(crate) fn chain(&self, from: FileId) -> impl Iterator<Item = FileId> + '_ {
        let files = &self.files;
        std::iter::once(from).chain((0..files.len() as FileId).filter(move |id| {
            *id != from && !matches!(files[*id as usize].stamp.lane, Lane::Scratch)
        }))
    }
}
