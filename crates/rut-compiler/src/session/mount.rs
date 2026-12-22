//! The package value: one shape. A `Mounted` is pure data — a named
//! package. The driver's load lane (the pack flow's discovery engine
//! and the source-zip staging) yields them; the run chain hands them to
//! [`crate::Compiler::mount`], which CONSUMES each one into a [`Pkg`]
//! — the parsed form the compile-time mount table holds. Walker-found
//! metadata (the pkg's own manifest — dep tables included) is pub data
//! on the staged value; the walk's own bookkeeping (where the pkg's
//! files live) never rides — it died with the walk's move to
//! rut-native.
//!
//! The body is ONE shape: the root module's source text (`src/mod.rut`
//! — every package's root). A `host fn` row is an ordinary decl of
//! that source: the pkg's own compile collects the rows and lays the
//! bodyless thunks; the demand side re-reads them through
//! [`crate::Compiler::host_rows`]. No kind, no second body shape.
//!
//! THE MOUNTED-DOC LAW lives here: a file is parsed once, where it
//! mounts. `Pkg::mount` moves every staged text into the package's
//! module-file map and parses it into the session's one name table;
//! every lane reads that map — no lane joins, copies, or re-parses a
//! file's text (the gate: `tests/parse_once_gate.rs`).
//!
//! This module is the row vocabulary ONLY — the compiler's public
//! input face. The Bundle-reading staging (the srczip halves that turn
//! archive bytes into these rows) lives in rut-driver's run lane: this
//! crate is pure, it never reads bytes.

use std::collections::BTreeMap;

use crate::session::files::{ModuleFileId, ModuleFileSrc, ModuleFiles};
use rut_ast::Vis;
use rut_ir::Interner;

use crate::identity::Spec;
use crate::manifest::Manifest;
use crate::mods::ModuleSource;
use crate::module_tree::{ModuleId, ModuleTree, ModuleTreeBuilder};

/// One declared host row: the mod path it lives under (`""` = the
/// pkg root's own surface, `"net"`, `"net/tls"`), its own name, the
/// signature, the async flag (`is_async` marks a `host async fn` —
/// the row family expands at the call site), and the declared vis
/// (`is_pub` — the export-row gate: `Vis::Pub` crosses, any narrower
/// vis is intra-package only; the row is an ordinary decl).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostRow {
    /// the module's segments relative to the pkg root, root first (empty
    /// for a row on the root surface; `["net"]` / `["net", "tls"]` under
    /// a `mod` tree)
    pub(crate) module: Box<[Box<str>]>,
    /// the row's own name (`connect`) — never path-qualified
    pub(crate) name: String,
    /// The signature as SHAPES (the shaped host contract, L5) — the
    /// structural spelling both sides of the boundary compare. The
    /// compile lane resolves them to type ids ONCE per row through
    /// `Ctx::shape_ty`; the demand side carries them verbatim to the
    /// embedder's contract check.
    pub(crate) params: Vec<rut_ir::types::Shape>,
    pub(crate) ret: rut_ir::types::Shape,
    pub(crate) is_async: bool,
    /// the row's declared TYPE parameters (`pub host fn f<T>()`) —
    /// the compiler's own lane. The wire `params` lead with one `u32`
    /// per type parameter (the linked type id crosses prepended), so
    /// the engine binding's Rust shape is unchanged; this count tells
    /// the surface builder how many of `params` those are.
    pub(crate) type_params: usize,
    /// the row's spelled visibility: `pub host fn` lays an export row
    /// (the qualified-use leaf gate reads the same spelling), a bare
    /// `host fn` stays intra-package — the thunk still exists and the
    /// embedder still binds it.
    pub(crate) is_pub: bool,
}

impl HostRow {
    /// The scope-relative registration spelling: `name` at the root,
    /// `module::…::name` under a module (each module segment a `::`
    /// component — `["net", "tls"]` + `handshake` spells
    /// `net::tls::handshake`) — what the VM's `rut_vm::HostPkg` builder
    /// accepts and the mount table's per-scope keys carry (the pkg scope
    /// prefixes at the install).
    pub fn rel_name(&self) -> String {
        let mut out = String::new();
        for seg in self.module.iter() {
            if !out.is_empty() {
                out.push_str("::");
            }
            out.push_str(seg);
        }
        if !out.is_empty() {
            out.push_str("::");
        }
        out.push_str(&self.name);
        out
    }

    /// The row's value-signature parameter shapes (the type-parameter
    /// prefixes included).
    pub fn params(&self) -> &[rut_ir::types::Shape] {
        &self.params
    }

    /// The row's return shape.
    pub fn ret(&self) -> rut_ir::types::Shape {
        self.ret
    }

    /// Whether the row is a `host async fn`.
    pub fn is_async(&self) -> bool {
        self.is_async
    }

    /// The FULL registration name — `pkg::path::name` (`myhost::net::connect`).
    /// The one source for the registration string: the export rows'
    /// host ids and the expected-fns table both spell it
    /// through here; flat rows are the empty-module case — they spell
    /// `pkg::name` (`myhost::name`).
    pub(crate) fn full_name(&self, pkg: &str) -> String {
        format!("{pkg}::{}", self.rel_name())
    }
}

/// One package as the loader yields it: the bare name it answers to,
/// its root module's source (the body), its mounted mod tree, and the
/// walker-found metadata. Pure data — the driver's load lane stages it
/// and `Compiler::mount` CONSUMES it: the texts move into the package's
/// module-file map (the mounted-doc law — a file is parsed once, where
/// it mounts; no lane joins, copies, or re-parses a file's text).
#[derive(Clone, Debug)]
pub struct Mounted {
    /// the mount key — the package's name and the fingerprint of its files
    pub spec: Spec,
    /// the body: the root module's `.rut` source (`src/mod.rut`) —
    /// one shape for every package. A `host fn` row rides beside the
    /// ordinary source as an ordinary decl.
    pub body: String,
    /// The pkg's mounted file modules (the `mod` tree's children),
    /// keyed by mod path (`"layout"`, `"layout/grid"`) — the loader
    /// mounts them by DECLARATION (`mod NAME;` resolves against
    /// `NAME/mod.rut` — or the single-file `NAME.rut` — beside the
    /// declaring file), never a directory listing. The root file
    /// itself is the body's text, never a row here. Empty for flat
    /// packages: every manifest-spelled source set stays byte-stable,
    /// and a flat pkg's compile is untouched.
    pub mods: BTreeMap<String, ModuleSource>,
    /// The pkg's own parsed manifest — the STRUCTURAL form every
    /// producer stamps: the walk's `rut.jsonc` read, a bundle group's
    /// in-archive manifest, a hand pkg's builder stamp (the driver's
    /// `PkgBuilder::manifest`). Json
    /// text is only a loader input; this is
    /// the one mechanism — the dep tables (`deps`, `dev-deps`) are read
    /// off it, never off pkg fields (the old flat `deps` field folded
    /// in here). For a walked pkg the WHOLE
    /// manifest rides, dev rows included, so a program root's
    /// self-build allowlist reads its own `dev-deps` back later.
    pub manifest: Manifest,
    /// The first-mount edge: WHO pulled this pkg into the world — the
    /// parent package's mount key whose dep row declared it (a dir
    /// walk), the source-zip root whose group it rides, or `None` (a
    /// hand offer, or the walk's own root). Pure diagnostic data: the
    /// uses diagnostic's later "pulled by `a`" clause reads it.
    pub mounted_by: Option<Spec>,
    /// This pkg IS the engine's `builtin` tree — set by the driver's
    /// embedded constructor and its mount-lane adoption (the
    /// byte-identity check lives beside the embedded tree in
    /// rut-driver). The engine-only exemptions' identity key: a pkg
    /// merely NAMED `builtin` carries no marker, the mount law refuses
    /// the claim, and the gates read the marker — never the
    /// user-controlled spec string. THE MARKED TREE IS THE PRELUDE:
    /// `MountTable::prelude` answers it, so the reserved `use` head
    /// names it and it rides every other unit as the virtual dep.
    pub engine_builtin: bool,
}

/// A package as the session's table holds it — PARSED ONCE, at mount.
/// The one home of a package's text: the package's module-file map —
/// every file moved out of the staged [`Mounted`] into `files` (the root
/// file first, keyed `""`, then the children in mod-path order, keyed by
/// their mod path) — and the layout (the scope tree, each file's
/// display record) laid from the same rows. Every lane — the closure
/// check, the walk, the replay, the decl rows, the host rows — READS
/// this map; none parses or copies.
pub(crate) struct Pkg {
    pub(crate) spec: Spec,
    pub(crate) files: ModuleFiles,
    pub(crate) layout: ModuleTree,
    pub(crate) manifest: Manifest,
    pub(crate) mounted_by: Option<Spec>,
    pub(crate) engine_builtin: bool,
}

/// The shape, never the bytes: a package's identity and its files.
impl std::fmt::Debug for Pkg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pkg")
            .field("spec", &self.spec)
            .field("files", &self.files.keys().collect::<Vec<_>>())
            .field("engine_builtin", &self.engine_builtin)
            .finish()
    }
}

impl Pkg {
    /// Mount a staged package: its texts move into the package's
    /// module-file map (nothing is cloned — a file's buffer is its own
    /// `Source`), parsed into the session's ONE name table, and the
    /// layout is laid once from the same rows. The root's display record
    /// is the convention's own spelling: every package's root is
    /// `mod.rut`.
    pub(crate) fn mount(pkg: Mounted, names: &mut Interner) -> Pkg {
        let Mounted {
            spec,
            body,
            mods,
            manifest,
            mounted_by,
            engine_builtin,
        } = pkg;
        // the root file first, then the children in mod-path order (the
        // map's) — the map's file order IS the layout's child order
        let mut sources = Vec::with_capacity(1 + mods.len());
        sources.push(ModuleFileSrc {
            key: String::new(),
            src: body,
        });
        // each child's mod path, edge visibility and display record, read
        // off its row before the text moves (same order as the map's files)
        let mut rows: Vec<(String, Vis, String)> = Vec::with_capacity(mods.len());
        for (_, m) in mods {
            let ModuleSource {
                path,
                vis,
                text,
                file,
            } = m;
            rows.push((path.clone(), vis, file));
            sources.push(ModuleFileSrc {
                key: path,
                src: text,
            });
        }
        let files = ModuleFiles::parse(sources, names);
        // the layout, laid ONCE: the doc's rows are bound to the tree's
        // nodes by their ordinals (the root row is row 0), each child's
        // node is parsed from its loader row, its display record is the
        // row's, and the re-export rows are read off the same file's
        // non-private `use` items.
        let mut builder = ModuleTreeBuilder::new().own_name(spec.pkg());
        builder.bind_file(ModuleFileId(0), ModuleId::ROOT);
        builder.set_file(ModuleId::ROOT, Some("mod.rut"));
        set_use_rows(&mut builder, &files, ModuleId::ROOT, ModuleFileId(0));
        for (i, (path, vis, file)) in rows.iter().enumerate() {
            let id = builder.mount_row(path, *vis, Some(file));
            let at = ModuleFileId(i as u32 + 1);
            builder.bind_file(at, id);
            set_use_rows(&mut builder, &files, id, at);
        }
        let layout = builder.build();
        Pkg {
            spec,
            files,
            layout,
            manifest,
            mounted_by,
            engine_builtin,
        }
    }
}

/// Feed one module file's non-private `use` rows into its tree node.
fn set_use_rows(
    builder: &mut ModuleTreeBuilder,
    files: &ModuleFiles,
    id: ModuleId,
    at: ModuleFileId,
) {
    let rows = crate::mods::use_rows(files, at);
    builder.set_reexports(
        id,
        rows.iter().map(|(name, path)| {
            (
                name.as_str(),
                path.iter().map(String::as_str).collect::<Vec<_>>(),
            )
        }),
    );
}
