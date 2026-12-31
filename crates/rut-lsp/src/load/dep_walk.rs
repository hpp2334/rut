//! The read-only dep walk — the extension's manifest walk
//! (`integrations/vscode-extension/src/deps.ts`) moved INTO the crate,
//! reading only through the injected host environment
//! ([`crate::env::Io`]): pure reads, one fast handler turn, no walk
//! task, no awaits (the actor seam's law — the walk is a sync body
//! over `&mut Session` exactly like every other handler). The module
//! files mount through rut-compiler's ONE reachability core
//! ([`ModuleEdges::resolve_graph`]) — the compile's own law, no second
//! walker.
//!
//! What the port keeps, law for law:
//!
//! - **the lock feed rides the walk root** — `<root>/rut.lock` parses
//!   BEFORE the root manifest, so its url rows carry the lock's pins.
//!   A PRESENT-but-malformed lock is the one hint (and the empty
//!   ledger stands — the honest unpinned refusal); a MISSING lock
//!   clears the previous root's ledger silently (multi-root
//!   precedence: root order decides).
//! - **root module + module files index through the ABI's own lanes** —
//!   the [`Session::index_dep_at`] body the dep walk runs (the DEP
//!   lane's mount door), so a walked dep
//!   resolves in hover/completion/definition exactly like a
//!   host-indexed one (one store, replace-by-origin, no drift) while
//!   its declarations stay READ-ONLY (the rename lane's gate). The
//!   module-file recursion follows rut-compiler's ONE reachability
//!   walk ([`ModuleEdges::resolve_graph`]), the read closure probing
//!   `{stem}/index.rut` then `{stem}.rut` spellings through the env.
//!   A file import cycle is ONE hint (G7) and the walk keeps
//!   discovering the package's other branches — the loader refuses;
//!   the editor never drops the rest of the package.
//! - **url rows mount from the GLOBAL DEP STORE** — the address is
//!   DERIVED through the host-anchored spelling (`<name>@<sha256[:16]>`
//!   under `.rut/deps` — the same address `rut install`
//!   publishes to, never a second table; the crate never reads env,
//!   so its store paths arrive RELATIVE and the host's env anchors
//!   them onto the real home). Dir present AND its
//!   `meta.json` sha256 == the lock pin ⇒ the `unpack/` tree mounts
//!   through the SAME dir lanes (its root module, its module files,
//!   embedded dep groups — go-to-definition lands in real files under
//!   the store, cargo-registry-style). Absent or meta-mismatch ⇒ ONE
//!   hint per dep naming `rut install`; NEVER fetched, NEVER written
//!   — the store owns extraction, drift healing, and eviction. An
//!   unpinned row hints and refuses, never mounts.
//! - **budgets** — `MAX_DEP_DEPTH` / `MAX_DEP_FILES` (the extension
//!   constants, mirrored): depth caps the manifest recursion, files
//!   cap everything the walk indexes, per root. First-mount-wins
//!   `mounted` spans the whole resolve (a diamond's pins cannot
//!   double-stamp); `dev-deps` walk at the root only; the root
//!   manifest's own names accumulate into the direct-dep set.
//! - **no stale sweep, no evict** — the extension's `.rut/deps/`
//!   sweep is GONE by design: the walk never wrote those trees, so it
//!   never deletes one.
//!
//! Paths join with `/` only — the host environment normalizes
//! (`std::path` never enters; a path row may spell `..`, and the env
//! it reads through resolves it).

use std::collections::HashSet;

use rut_ast::Interner;
use rut_compiler::{ModuleEdges, SpecEdge, SpecLookup, SpecRefused};

use crate::doc::Document;
use crate::env::Io;
use crate::load::manifest::{DepRow, DepSource};
use crate::session::Session;

/// the package's root module — the convention every lane reads (the
/// one package kind: any module of any package may declare `host
/// function` rows beside ordinary source).
const ROOT_MODULE: &str = "src/index.rut";

/// the root module path — the root module's path relative to the
/// package's `src/` shell (the module name derives from it at the stamp)
const ROOT_MODULE_PATH: &str = "index.rut";

/// the manifest recursion cap — the extension's `MAX_DEP_DEPTH`
/// mirrored (a guest, not an indexer daemon)
pub(crate) const MAX_DEP_DEPTH: usize = 8;

/// the per-root file budget — the extension's `MAX_DEP_FILES`
/// mirrored: everything the walk indexes (entry files, mod-tree
/// files) decrements it; a dead budget truncates the root
pub(crate) const MAX_DEP_FILES: usize = 200;

/// one url row the walk refused — the informational hint row the
/// host's answer carries (the `rut install` recipe itself rides the
/// notify lane, once per reason).
#[derive(Debug, Clone)]
pub(crate) struct MissingDep {
    pub url: String,
    pub sha256: Option<String>,
}

/// the walk's whole answer: the refused url rows. Staged rows need
/// no row — the world they staged into IS the answer.
#[derive(Debug, Clone, Default)]
pub(crate) struct WalkOut {
    pub missing: Vec<MissingDep>,
}

/// the per-root walk state. `seen` (manifest dirs — the cycle break)
/// and the file budget reset per root (the extension's per-folder
/// law); `mounted` and `missing` span the whole resolve. A dead
/// budget TRUNCATES: every mounting site checks the caps first and
/// simply stops — the referenced set stays incomplete, never a
/// failure (the extension's `truncated` flag fed the stale sweep this
/// walk does not have; the caps themselves are the law that remains).
struct WalkCtx<'a> {
    io: &'a dyn Io,
    /// manifest dirs this root resolved — the cycle break
    seen: HashSet<String>,
    /// mounted module names — first mount wins, across every root of
    /// the resolve (the native gate: a name an earlier row or
    /// embedded group mounted never re-mounts, so a diamond's pins
    /// cannot double-stamp)
    mounted: &'a mut HashSet<String>,
    /// remaining dep-file budget
    files: usize,
    /// the refused url rows, accumulating across roots
    missing: &'a mut Vec<MissingDep>,
}

/// the walk's entry: every root, in order — feed its lock, then walk
/// its manifest. One fast handler turn; the state ends in the walked
/// world (the ledger of the LAST root fed, the defs replace-by-origin,
/// the direct-dep set accumulated).
pub(crate) fn resolve(state: &mut Session, io: &dyn Io, roots: &[String]) -> WalkOut {
    let mut out = WalkOut::default();
    let mut mounted: HashSet<String> = HashSet::new();
    for root in roots {
        feed_lock(state, io, root);
        let mut ctx = WalkCtx {
            io,
            seen: HashSet::new(),
            mounted: &mut mounted,
            files: MAX_DEP_FILES,
            missing: &mut out.missing,
        };
        walk_manifest(&mut ctx, state, root, 1);
    }
    out
}

/// one root's lock feed: `<root>/rut.lock` parses into the ledger the
/// root manifest's url rows read. PRESENT-but-malformed is the one
/// error hint (and the empty ledger stands — never half-parsed pins);
/// a MISSING lock hands over empty bytes — clearing the previous
/// root's ledger silently (multi-root precedence: root order decides,
/// and the miss lane is expected, not a hint).
fn feed_lock(state: &mut Session, io: &dyn Io, root: &str) {
    let path = format!("{root}/rut.lock");
    match io.read(&path) {
        None => {
            let _ = state.set_lock_text("");
        }
        Some(bytes) => {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            if let Err(e) = state.set_lock_text(&text) {
                state.hint_once(io, &format!("lock:{path}"), &format!("rut: {path} — {e}"));
            }
        }
    }
}

/// one manifest: its root module indexes under the module name (origin
/// = the file's rooted path, so go-to-definition lands in it), its mod
/// tree mounts behind the parsed decls, then its dep rows walk —
/// `deps` at any depth, `dev-deps` only at the root (the loader's
/// law: a dep's dev table never enters a consumer's world). ONE
/// grammar everywhere: a store tree's manifest parses like any
/// directory's.
fn walk_manifest(ctx: &mut WalkCtx, state: &mut Session, dir: &str, depth: usize) {
    // the caps truncate: the referenced set stays incomplete, never a
    // failure
    if depth > MAX_DEP_DEPTH || ctx.files == 0 {
        return;
    }
    if ctx.seen.contains(dir) {
        return;
    }
    ctx.seen.insert(dir.to_string());
    let Some(bytes) = ctx.io.read(&format!("{dir}/rut.jsonc")) else {
        return; // no manifest here — nothing to parse, nothing to hint
    };
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let table = match crate::load::manifest::dep_table_pinned(&text, &state.lock_pins) {
        Ok(t) => t,
        Err(e) => {
            state.hint_once(
                ctx.io,
                &format!("manifest:{dir}"),
                &format!("rut: rut.jsonc — {e}"),
            );
            return;
        }
    };
    let module = table.name.clone().unwrap_or_else(|| basename(dir));
    // the ROOT manifest's own rows are the doc's DIRECT deps — the
    // compiler's program check refuses an import of a loaded-but-
    // undeclared package, so the auto-import tier gates on this set
    // (reads it LIVE at query time — no ordering against the mounts,
    // the gate is structural). Names accumulate across roots and
    // re-walks, never shrink the world.
    if depth == 1 {
        let mut names: Vec<String> = table.deps.iter().map(|r| r.name.clone()).collect();
        names.extend(table.dev_deps.iter().map(|r| r.name.clone()));
        if let Some(n) = &table.name {
            names.push(n.clone());
        }
        for n in names {
            state.direct_deps.insert(n);
        }
    }
    // first mount wins — a module name an earlier row (or root, or
    // embedded group) mounted never re-mounts
    if ctx.mounted.contains(&module) {
        return;
    }
    ctx.mounted.insert(module.clone());
    // the package's module files: the root module (`src/index.rut`)
    // stamps under its module path, then every file its own-package import
    // edges reach resolves through rut-compiler's ONE reachability walk
    // (`ModuleEdges::resolve_graph`) — the read closure probes
    // `{stem}.rut` then `{stem}/index.rut` on the env (both present is
    // the loader's loud ambiguity, hinted once), and the visit charges
    // the file budget, indexes the read file at the canon origin, and
    // answers the file's own specifiers — a file that fails to parse
    // mounts CHILDLESS (the driver's law). Depth- and file-budget-
    // capped: a spent cap stops the package's walk (the set stays
    // incomplete, never a failure).
    mount_mod_tree(ctx, state, dir, &module, depth);
    for row in &table.deps {
        add_row(ctx, state, dir, row, depth);
    }
    if depth == 1 {
        for row in &table.dev_deps {
            add_row(ctx, state, dir, row, depth);
        }
    }
}

/// one dep row's door: url rows go through the store lane, path
/// rows recurse into the directory beside the manifest (OUTSIDE the
/// walk root is the point).
fn add_row(ctx: &mut WalkCtx, state: &mut Session, dir: &str, row: &DepRow, depth: usize) {
    if ctx.files == 0 {
        return; // the budget died — the set stays incomplete
    }
    match &row.source {
        DepSource::Url { .. } => mount_url_dep(ctx, state, row, depth),
        DepSource::Path { dir: rel } => {
            let dep_dir = join(dir, rel);
            if ctx.io.read(&format!("{dep_dir}/rut.jsonc")).is_none() {
                state.hint_once(
                    ctx.io,
                    &format!("path:{dir}:{}", row.name),
                    &format!(
                        "rut: dep `{}` — {rel} has no rut.jsonc; a path dep is a module \
                         directory (one manifest per module)",
                        row.name
                    ),
                );
                return;
            }
            walk_manifest(ctx, state, &dep_dir, depth + 1);
        }
    }
}

/// one package's module files through rut-compiler's ONE resolver
/// ([`ModuleEdges::resolve_graph`]): the root module (`src/index.rut`)
/// stamps under its module path, then every file its own-package import
/// edges reach resolves through `read` — the directory form
/// `NAME/index.rut` beside the declaring file first, then the
/// single-file spelling `NAME.rut`; BOTH present is the loader's loud
/// ambiguity (hinted once, neither mounts). `visit` charges the file
/// budget, indexes the read file at the canon origin, and answers the
/// file's own specifiers — a file that fails to parse mounts CHILDLESS
/// (the driver's law). Depth- and file-budget-capped: a spent cap
/// stops the package's walk (the set stays incomplete, never a
/// failure).
fn mount_mod_tree(
    ctx: &mut WalkCtx,
    state: &mut Session,
    pkg_dir: &str,
    module: &str,
    depth: usize,
) {
    if depth > MAX_DEP_DEPTH || ctx.files == 0 {
        return; // the caps truncate — the set stays incomplete
    }
    let root_path = join(pkg_dir, ROOT_MODULE);
    let Some(bytes) = ctx.io.read(&root_path) else {
        return; // no root module — nothing mounts
    };
    ctx.files -= 1;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    // the root stamps under its module path — the fresh read moves
    // into the parse; its own specifiers open the walk
    let root_specs =
        ModuleEdges::own_edges(Document::parse(text.clone(), &mut Interner::new()).ast());
    state.index_dep_at(&root_path, module, ROOT_MODULE_PATH, text);
    let src_dir = format!("{pkg_dir}/src");
    let io = ctx.io; // the env — a shared handle, copied out of the ctx
    let mut read = |module_path: &str, spec: &str| -> Result<SpecLookup, String> {
        // the module paths the specifier probes, in node order — an
        // escaping or bare specifier never reaches here (the seeds are
        // pre-filtered), so the refusal maps onto the honest miss
        let probes = match ModuleEdges::probe_rows(module_path, spec) {
            Ok(p) => p,
            Err(_) => return Ok(SpecLookup::Missing),
        };
        let mut found: Option<SpecLookup> = None;
        let mut reads = 0usize;
        for rec in &probes {
            let path = format!("{src_dir}/{rec}");
            if let Some(bytes) = io.read(&path) {
                reads += 1;
                if found.is_none() {
                    found = Some(SpecLookup::Found {
                        text: String::from_utf8_lossy(&bytes).into_owned(),
                        canon: path,
                        file: rec.clone(),
                    });
                }
            }
        }
        match (reads, found) {
            (0, _) => {
                // nothing readable: a directory without its barrel is
                // its own refusal, plain absence the other
                let barrel_dir = probes
                    .iter()
                    .find(|p| p.ends_with("/index.rut"))
                    .map(|p| format!("{src_dir}/{}", &p[..p.len() - "/index.rut".len()]));
                match barrel_dir {
                    Some(d) if io.is_dir(&d) => Ok(SpecLookup::NoIndexRut),
                    _ => Ok(SpecLookup::Missing),
                }
            }
            (1, Some(lookup)) => Ok(lookup),
            _ => Ok(SpecLookup::Ambiguous),
        }
    };
    let mut visit = |e: SpecEdge| -> (Vec<SpecEdge>, bool) {
        match e {
            SpecEdge::Found {
                file: module_path,
                text,
                canon,
                depth: edge_depth,
            } => {
                // the caps truncate: a spent depth or a dead budget
                // stops this package's walk — the child never mounts
                if edge_depth + depth >= MAX_DEP_DEPTH || ctx.files == 0 {
                    return (Vec::new(), false);
                }
                ctx.files -= 1;
                // the driver's law: a child that fails to parse mounts
                // CHILDLESS — its import edges never walk (the same
                // parse the mount below runs)
                let parsed = Document::parse(text.clone(), &mut Interner::new());
                let clean = parsed.ast().is_clean();
                let specs = ModuleEdges::own_edges(parsed.ast());
                state.index_dep_at(&canon, module, &module_path, text);
                if !clean {
                    return (Vec::new(), true);
                }
                (specs, true)
            }
            SpecEdge::Refused {
                spec,
                file: declaring,
                why,
                depth: _,
            } => {
                // BOTH spellings present — the loader's loud ambiguity,
                // hinted once, neither mounts; any other refusal mounts
                // nothing and the walk continues silently
                if let SpecRefused::Ambiguous = why {
                    let stem = ModuleEdges::resolve(&declaring, &spec).unwrap_or_default();
                    let name = stem.rsplit('/').next().unwrap_or(&stem);
                    state.hint_once(
                        io,
                        &format!("mods:{declaring}:{spec}"),
                        &format!(
                            "rut: {module} — both {name}.rut and {name}/index.rut exist; keep one"
                        ),
                    );
                }
                (Vec::new(), true)
            }
            SpecEdge::Cycle { file, depth: _ } => {
                // G7: ONE hint per package naming the closing edge's
                // target — the cycle is one bad edge, not a reason to
                // drop the package's other branches
                state.hint_once(
                    io,
                    &format!("mods:{root_path}:{file}"),
                    &format!("rut: {module} — cyclic import: `{file}` is already being resolved"),
                );
                (Vec::new(), true)
            }
            SpecEdge::Seed { .. } => (Vec::new(), true),
        }
    };
    // a failing read (the env refused) ends this package's walk with
    // ONE hint naming the reason
    if let Err(e) = ModuleEdges::resolve_graph(root_specs, &mut read, &mut visit) {
        state.hint_once(
            io,
            &format!("mods:{root_path}"),
            &format!("rut: {module} — {e}"),
        );
    }
}

/// the host-anchored home — the crate never reads env (rut-driver's
/// purity law holds through this crate's lanes), so the store paths
/// it spells arrive RELATIVE and the host's env anchors them onto the
/// real home (the extension's `resolveHostPath`, the wasm face's
/// store-env)
const ANCHORED_HOME: &str = ".rut";

/// inside a store dep dir: the verification surface ([`EntryMeta`])
const META_NAME: &str = "meta.json";

/// inside a store dep dir: the extracted tree
const UNPACK_DIR: &str = "unpack";

/// `<anchored>/deps/<name>@<sha256[:16]>` — the store dir one pinned
/// url dep mounts from (the same address `rut install` publishes to).
/// interim: dies in Phase 10C when the driver's walk owns discovery.
fn store_dir(name: &str, pin: &str) -> String {
    let pin = pin.to_ascii_lowercase();
    format!("{ANCHORED_HOME}/deps/{name}@{}", &pin[..pin.len().min(16)])
}

/// one url row — the store's mount door. The address is DERIVED
/// (the host-anchored `.rut/deps/<name>@<sha256[:16]>` — the same
/// address `rut install` publishes
/// to, never re-derived here). The door: dir present AND its
/// `meta.json` vouches the FULL sha256 == the lock pin (a reader never
/// re-hashes the artifact — install-time verification is the only
/// hash pass) ⇒ the `unpack/` tree mounts through the SAME dir lanes
/// [`walk_manifest`] runs — its root module, its module files, its
/// embedded `deps/<identity>/` groups (path rows beside the manifest
/// resolve into them). Anything else is ONE hint per dep naming
/// `rut install`; never fetched, never written, never evicted — the
/// store owns all of that.
fn mount_url_dep(ctx: &mut WalkCtx, state: &mut Session, row: &DepRow, depth: usize) {
    let DepSource::Url { url, sha256 } = &row.source else {
        return;
    };
    let Some(pin) = sha256 else {
        state.hint_once(
            ctx.io,
            &format!("unpinned:{url}"),
            &format!(
                "rut: dep `{}` has no sha256 pin in rut.lock — the editor never mounts \
                 unpinned url bytes; run `rut install` in the project to (re)pin, then \
                 reload the window",
                row.name
            ),
        );
        ctx.missing.push(MissingDep {
            url: url.clone(),
            sha256: None,
        });
        return;
    };
    let dir = store_dir(&row.name, pin);
    if !ctx.io.is_dir(&dir) {
        state.hint_once(
            ctx.io,
            &format!("store:{url}"),
            &format!(
                "rut: dep `{}` ({url}) is not in the dep store — run `rut install` in the \
                 project, then reload the window",
                row.name
            ),
        );
        ctx.missing.push(MissingDep {
            url: url.clone(),
            sha256: Some(pin.clone()),
        });
        return;
    }
    // the verification surface: the dir's meta.json carries the FULL
    // sha256 the dir name's 16-hex suffix abbreviates. Absent,
    // malformed, or vouching a different pin — same refusal, one hint.
    let verified = ctx
        .io
        .read(&format!("{dir}/{META_NAME}"))
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .and_then(|t| rut_driver::EntryMeta::parse(&t).ok())
        .is_some_and(|m| m.sha256() == pin.to_ascii_lowercase());
    if !verified {
        state.hint_once(
            ctx.io,
            &format!("meta:{url}"),
            &format!(
                "rut: dep `{}` — the store entry at {dir} does not verify against the \
                 rut.lock pin; run `rut install` in the project, then reload the window",
                row.name
            ),
        );
        ctx.missing.push(MissingDep {
            url: url.clone(),
            sha256: Some(pin.clone()),
        });
        return;
    }
    // hit: the unpacked tree is a package directory like any other —
    // the SAME dir lanes mount it (and its embedded groups through its
    // own path rows). ONE grammar at the store door too — the unpacked
    // manifest parses like any directory's.
    walk_manifest(ctx, state, &format!("{dir}/{UNPACK_DIR}"), depth + 1);
}

// ---- the rooted-string path helpers (join with `/` only — `std::path`
// never enters; the host resolves reads) ----

/// `<dir>/<rel>`, `<seg>/..` collapsed lexically (an absolute `rel`
/// wins, mirroring `path.resolve`) — ONE spelling per file, so the
/// origin a signature or a diagnostic names is the file's true path.
/// A `..` pops the last segment only when it is a real name; a leading
/// `..` stays (a path above the base is legal input the host's reads
/// resolve), and nothing here touches the fs.
fn join(dir: &str, rel: &str) -> String {
    if rel.starts_with('/') {
        return rel.to_string();
    }
    let joined = format!("{dir}/{rel}");
    let mut segs: Vec<&str> = Vec::new();
    for seg in joined.split('/') {
        if seg == ".."
            && segs
                .last()
                .is_some_and(|last| !last.is_empty() && *last != "." && *last != "..")
        {
            segs.pop();
        } else {
            segs.push(seg);
        }
    }
    segs.join("/")
}

/// the last `/` segment — the module name a manifest-less dir answers
fn basename(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}
