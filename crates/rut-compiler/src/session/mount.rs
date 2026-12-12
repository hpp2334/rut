//! The package value: its body kinds.
//!
//! A `Mounted` is pure data — a named package. The driver's load lane
//! (the pack flow's discovery engine and the source-zip staging)
//! yields them; the run chain mounts them; the compile-time mount
//! table ([`crate::session::Session`]) holds them. Walker-found
//! metadata (the pkg's own manifest — dep tables included) is pub data
//! on it; the walk's own bookkeeping (where the pkg's files live) never
//! rides — it died with the walk's move to rut-native.
//!
//! This module is the row vocabulary ONLY — the compiler's public
//! input face. The Bundle-reading staging (the srczip halves that turn
//! archive bytes into these rows) lives in rut-driver's run lane: this
//! crate is pure, it never reads bytes.

use std::collections::BTreeMap;

use crate::manifest::{Entry, Manifest};
use crate::mods::ModSource;

/// What a mounted pkg's body IS. The graph dispatches on this:
/// a source body compiles (and may splice), a host body synthesizes
/// its placeholder program.
#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
// the payloads ARE the enum: bundles move as values through the graph —
// boxing would churn every construction/match for a size win the graph
// never sees
pub enum MountedBody {
    /// a `.rut` body — compile it. `is_decl` marks a declaration-mode
    /// pkg (a `.d.rut` surface parsed as its own unit):
    /// nothing to compile or run, but `rut dump` shows the AST.
    Source { text: String, is_decl: bool },
    /// a native/host module: no rut body — bodyless
    /// functions the embedder binds at run time. The graph synthesizes a
    /// placeholder program from these rows.
    Host {
        /// the declared rows — [`HostRow`] carries the mod path each
        /// row lives under (`""` = the pkg root's own surface),
        /// `is_async` marks a `host async fn` (the row family expands
        /// at the mount)
        host_funcs: Vec<HostRow>,
        /// the `.d.rut` root surface the rows lowered from — `Some`
        /// for a loaded `type = "host"` pkg (the rows' only carrier;
        /// the dep-side decl tables of phase 2 read the tree off it),
        /// `None` for hand-built row sets (`builtin`, a `.host(..)` mount)
        root_surface: Option<String>,
    },
}

/// One declared host row: the mod path it lives under (`""` = the
/// pkg root's own surface, `"net"`, `"net/tls"`), its own name, the
/// signature, and the async flag (`is_async` marks a `host async fn`
/// — the row family expands at the mount).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostRow {
    /// the module path relative to the pkg root — `""` for a row on
    /// the root surface (flat pkgs), `"net"` / `"net/tls"` under a
    /// `mod` tree
    pub path: String,
    /// the row's own name (`connect`) — never path-qualified
    pub name: String,
    pub params: Vec<rut_ir::types::TypeId>,
    pub ret: rut_ir::types::TypeId,
    pub is_async: bool,
    /// the row's declared TYPE parameters (`pub host fn f<T>()`) —
    /// the compiler's own lane. The wire `params` lead with one `u32`
    /// per type parameter (the linked type id crosses prepended), so
    /// the engine binding's Rust shape is unchanged; this count tells
    /// the surface builder how many of `params` those are.
    pub type_params: usize,
}

impl HostRow {
    /// The scope-relative registration spelling: `name` at the root,
    /// `path::name` under a module (each mod path segment a `::`
    /// component — `net/tls` + `handshake` spells `net::tls::handshake`)
    /// — what the VM's `rut_vm::HostPkg` builder accepts and the mount
    /// table's per-scope keys carry (the pkg scope prefixes at the
    /// install).
    pub fn rel_name(&self) -> String {
        let mut out = String::new();
        for seg in self.path.split('/') {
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

    /// The FULL registration name — `pkg::path::name` (`myhost::net::connect`).
    /// The one source for the registration string: the synthesized
    /// surface's host ids and the expected-fns table both spell it
    /// through here; flat rows are the `path = ""` case — they spell
    /// `pkg::name` (`myhost::name`).
    pub fn full_name(&self, pkg: &str) -> String {
        format!("{pkg}::{}", self.rel_name())
    }
}

impl Default for MountedBody {
    /// An empty source body — the manifest-only pkg (a pkg whose
    /// entries ride on other fields) parses to an empty unit.
    fn default() -> MountedBody {
        MountedBody::Source {
            text: String::new(),
            is_decl: false,
        }
    }
}

/// One package: the bare name it answers to, its entry files, its body
/// ([`MountedBody`]), and the walker-found metadata. Pure data — the
/// run chain mounts it (the driver's load lane stages it).
#[derive(Clone, Debug, Default)]
pub struct Mounted {
    /// the exact package name — bare `[a-zA-Z0-9_]+`
    pub spec: String,
    pub entry: Entry,
    /// the body: `.rut` source, or the native rows
    pub body: MountedBody,
    /// The pkg's mounted file modules (the `mod` tree's children),
    /// keyed by mod path (`"layout"`, `"layout/grid"`) — the loader
    /// mounts them by DECLARATION (`mod NAME;` resolves against
    /// `NAME/mod.rut` beside the declaring file), never a directory
    /// listing. The root file itself is the body's text, never a row
    /// here. Empty for flat packages: every manifest-spelled source
    /// set stays byte-stable, and a flat pkg's compile is untouched.
    pub mods: BTreeMap<String, ModSource>,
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
    /// parent spec whose dep row declared it (a dir walk), the source-zip
    /// root whose group it rides, or `None` (a hand offer,
    /// or the walk's own root). Pure diagnostic data: the uses
    /// diagnostic's later "pulled by `a`" clause reads it.
    pub mounted_by: Option<String>,
    /// This pkg IS the engine-mounted builtin tree — set by the
    /// driver's embedded constructor and its mount-lane adoption (the
    /// byte-identity check lives beside the embedded tree in
    /// rut-driver). The
    /// engine-only exemptions' identity key: a pkg merely NAMED
    /// `builtin` carries no marker, the mount law refuses the claim, and
    /// the gates read the marker — never the user-controlled spec string.
    pub engine_core: bool,
}

impl Mounted {
    /// The same pkg under another name — the mount lanes re-key their
    /// yield to the name they mount it under (a walked pkg by its
    /// spec, a root by the manifest's `name`).
    pub fn named(mut self, spec: &str) -> Mounted {
        self.spec = spec.to_string();
        self
    }
}
