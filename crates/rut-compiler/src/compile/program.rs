//! The pre lane — the one-module compiler behind the graph: the Doc
//! arrives pre-parsed (the graph walk's validation parse), the dumps
//! are never rendered (embedded lanes never read them). One
//! ~1,400-line function by decision — the phases share too much live
//! state to split without a borrow fight; the module owns the exports
//! snapshot and the seed attach.
use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;
use rut_ir::async_frame as af;
use rut_ir::ops::Op;
use rut_ir::program::{AsyncKind, AsyncRow, Program};
use rut_ir::types::{TyKind, TypeId, TY_F64, TY_I32, TY_NIL};
use rut_ir::{sym, IdentId};

/// One use-binding's trait map: `(owning scope, its exports, member
/// remap, dep spec, trait head)` — the cross-module trait plumbing.
type TraitMapRow<'a> = (
    rut_ir::id::ScopeId,
    &'a rut_ir::program::ModuleExports,
    std::collections::HashMap<u32, u32>,
    String,
    String,
);
use crate::check::{Ctx, FnKey, Inst, AMBIENT_SITE};

use super::seeds::Seeds;
use super::REFLECT_GATE_MSG;

/// The marker's wire code (v20; the closed set shrank to `[disposal]`
/// at v31): the checker validates the set at collect, so an unknown
/// word never reaches the exports build.
fn marker_code(m: Option<rut_ir::IdentId>) -> u8 {
    match m {
        None => rut_ir::program::MARKER_NONE,
        Some(w) if w == rut_ir::sym::DISPOSAL_MARKER => rut_ir::program::MARKER_DISPOSAL,
        Some(_) => rut_ir::program::MARKER_NONE,
    }
}

/// The declaration's AST linkage → its crossing flag (v36). `Plain` and
/// `Host` are the embedder's ordinary lanes; `Intrinsic` marks the
/// engine's rows (the consumer lowers them from the table).
fn ir_linkage(l: rut_ast::Linkage) -> rut_ir::program::Linkage {
    match l {
        rut_ast::Linkage::Plain => rut_ir::program::Linkage::Plain,
        rut_ast::Linkage::Host => rut_ir::program::Linkage::Host,
        rut_ast::Linkage::Intrinsic => rut_ir::program::Linkage::Intrinsic,
    }
}

/// The async-gap message (plan10 phase 3): the exports carry the
/// real `is_async` now, so a plain `pub async fn` crosses — its start
/// wrapper rides the row and the importer calls it like any used fn.
/// What still binds nothing is the GENERIC async fn (the weave refuses
/// generics, so no row materializes) — the one spelling of the gap.
fn pub_async_gap(name: &str) -> String {
    format!("`{name}` is a generic `pub async fn` — generic async fns do not cross packages yet")
}

/// The use-line must-bind message for one unbound leaf. `module` is
/// the dep module the leaf validates against (`""` = the dep's root);
/// `row` is the dep's decl row for the name when the dep's decl text
/// rides the mount — `None` when it does not (a compiled dep's decls
/// ride its binary), and the bare law speaks.
fn unbound_use_msg(
    leaf: &str,
    head: &str,
    module: &str,
    row: Option<&crate::mods::DeclRow>,
) -> String {
    match row {
        // the row exists and does not cross: the `pub` fix names itself
        Some(d) if d.vis != rut_ast::Vis::Pub => {
            let at = if module.is_empty() {
                head.to_string()
            } else {
                format!("{head}::{}", module.replace('/', "::"))
            };
            format!("`{leaf}` is not exported by `{at}` — mark it `pub` there")
        }
        // a `pub async fn` that crossed nowhere is the generic refusal
        // (the weave refuses generics, so the exports carried no row)
        Some(d) if d.kind == crate::mods::DeclKind::Fn && d.is_async => pub_async_gap(leaf),
        // a module `const` is not an export const: it has no export row,
        // so a `pub use` naming one refuses at the re-exporting use
        // line — the honest name for the ONE kind that stays refused
        Some(d) if d.kind == crate::mods::DeclKind::ModuleConst => format!(
            "`{leaf}` is a module const — a module const does not cross packages; \
             it binds only inside its own package"
        ),
        // everything else (a compiled dep's binary, a `pub` shape the
        // exports do not carry): the bare law
        _ => format!("`{leaf}` is not exported by `{head}` — nothing binds in this file"),
    }
}

fn respell_exported_ty(
    t: TypeId,
    own_scope: rut_ir::ScopeId,
    dep_scope: rut_ir::ScopeId,
) -> TypeId {
    if t.scope_id() == own_scope && own_scope != dep_scope {
        return TypeId::pack(dep_scope, t.local_id());
    }
    t
}

/// A compiled module. `program` still carries scope-qualified ids — the
/// driver links a graph and flattens once.
pub(crate) struct ProgramOutput {
    pub(crate) diags: Vec<Diag>,
    pub(crate) program: Option<Program>,
    /// the instantiation requests this unit routed to declaring
    /// packages (owner-anchored generics): `(owner, decl, args)` — the
    /// graph resolves them after the walk
    pub(crate) requests: Vec<crate::check::InstRequest>,
}

/// The pre lane's one entry: the caller hands a pre-parsed module (the
/// graph walk's validation parse — the Doc carries the tree AND the
/// normalized text its spans index). `Seeds` carries the owner side of
/// consumer instantiation requests: the requesters' type descriptors
/// (one sparse block per requester scope) and the instantiations to
/// materialize before the compile roots. `mods` carries the
/// file-module inputs (phase 3): the concatenated text's file layout
/// and the scope tree — flat for single-file packages. `own_uses`
/// carries the own-package use bindings the graph validation recorded:
/// `(importing file mod path, bound name, target module)` — the
/// bare-name ladder resolves these through the target module's decls,
/// per file. `dep_decls` carries the deps' per-module decl rows keyed
/// by the spelled head (the validated-must-bind classification input:
/// the visibility/kind row that spells the use-line fix) — a head with
/// no entry (a compiled dep's binary) classifies generically.
#[allow(clippy::too_many_arguments)]
pub(crate) fn compile_program_pre(
    parsed: rut_ast::Doc,
    module_name: &str,
    scope: rut_ir::ScopeId,
    uses: &[(
        rut_ir::ScopeId,
        rut_ir::program::ModuleExports,
        String,
        String,
    )],
    allow_uses: bool,
    seeds: &Seeds<'_>,
    mods: &crate::check::ModInputs,
    own_uses: &[(String, String, String)],
    foreign_uses: &[(String, String, Vec<String>)],
    dep_decls: &[(
        String,
        std::collections::BTreeMap<String, Vec<crate::mods::DeclRow>>,
    )],
    builtin_reflect: bool,
    declared_keys: &[&'static str],
    engine_core: bool,
) -> ProgramOutput {
    compile_program_inner(
        parsed,
        module_name,
        scope,
        uses,
        allow_uses,
        seeds,
        mods,
        own_uses,
        foreign_uses,
        dep_decls,
        builtin_reflect,
        declared_keys,
        engine_core,
    )
}

/// Resolve an exports `fn_generics` row back to its unit-local fn decl.
/// The exports spell a module-resident fn MOD-QUALIFIED
/// (`reactive::mutate` — the qualified-use composition law), while the
/// unit's fn table (and every checker-side instantiation key) spells
/// the BARE leaf per module. Both the closed-union enumeration and the
/// template pass must find the real node — keyed the way the checker
/// knows it — or the row silently falls through as a bodyless template
/// (and, once bodies DO compile, the closed-union shapes refuse the
/// stability law). Answers the `(name id, fn node)` pair, matched on
/// the leaf text + the row's module path; `None` leaves the row on its
/// export id (doctored exports refuse loudly downstream).
fn resolve_local_fn<'a>(
    ctx: &Ctx<'a>,
    row: IdentId,
) -> Option<(IdentId, rut_ast::Handle<rut_ast::FnNode>)> {
    let row_text = ctx.name(row).to_string();
    let (mod_path, leaf) = match row_text.rsplit_once("::") {
        Some((m, l)) => (m.replace("::", "/"), l.to_string()),
        None => (String::new(), row_text.clone()),
    };
    ctx.fn_nodes
        .iter()
        .find(|(n, node)| ctx.name(*n) == leaf && ctx.mod_of(node.span(ctx.ast)) == mod_path)
        .map(|(n, node)| (*n, *node))
}

#[allow(clippy::too_many_arguments)]
fn compile_program_inner(
    pre: rut_ast::Doc,
    module_name: &str,
    scope: rut_ir::ScopeId,
    uses: &[(
        rut_ir::ScopeId,
        rut_ir::program::ModuleExports,
        String,
        String,
    )],
    allow_uses: bool,
    seeds: &Seeds<'_>,
    mods: &crate::check::ModInputs,
    own_uses: &[(String, String, String)],
    foreign_uses: &[(String, String, Vec<String>)],
    dep_decls: &[(
        String,
        std::collections::BTreeMap<String, Vec<crate::mods::DeclRow>>,
    )],
    builtin_reflect: bool,
    declared_keys: &[&'static str],
    engine_core: bool,
) -> ProgramOutput {
    let fail = |diags: Vec<Diag>| ProgramOutput {
        diags,
        program: None,
        requests: Vec::new(),
    };
    // the Doc IS the unit's artifact: `text` is the NORMALIZED text
    // every span indexes (the line/col table slices it — never a
    // caller's raw input)
    let text = pre.text(pre.span());
    let ast = pre.ast();
    let mut diags: Vec<Diag> = Vec::new();
    if !ast.is_clean() {
        diags.extend(ast.errors().iter().cloned());
        return fail(diags);
    }
    // Intern every name the used exports carry, so a member reached qualified
    // (`math::sqrt(x)` after a use, or the pkg-rooted
    // `calc::math::sqrt(x)` with none) resolves by name even though
    // the module's member names are never spelled in `use { .. }`.
    // The exports' names are
    // ids in the exporter's interner (`exports.names`) — re-interned by
    // text into this module's. The texts also feed `dep_exports` (the
    // terminal-miss hint's "a use statement could name it" table).
    // v1 interned these into the AST's own interner before the Ctx
    // cloned it; v2's store is frozen post-parse, so they intern into
    // the CLONE the ctx already holds — the clone's tail order (parse
    // names, dep names, then the ctx's mints) is byte-identical to
    // v1's, and every later lookup rides `ctx.interner` (the same table
    // v1's `ast.interner` reads served).
    let mut ctx = Ctx::new_scoped(ast, scope);
    let mut dep_export_leaf_texts: Vec<String> = Vec::new();
    for (_, exports, ..) in uses {
        for f in &exports.funcs {
            let text = exports.names.name(f.name);
            ctx.intern(text);
            dep_export_leaf_texts.push(text.rsplit("::").next().unwrap_or(text).to_string());
        }
        for g in &exports.fn_generics {
            let text = exports.names.name(g.name);
            dep_export_leaf_texts.push(text.rsplit("::").next().unwrap_or(text).to_string());
        }
        for c in &exports.consts {
            let text = exports.names.name(c.name);
            ctx.intern(text);
            dep_export_leaf_texts.push(text.rsplit("::").next().unwrap_or(text).to_string());
        }
        for t in &exports.ifaces {
            ctx.intern(exports.names.name(t.name));
        }
        for t in &exports.type_exports {
            let text = exports.names.name(t.name);
            dep_export_leaf_texts.push(text.rsplit("::").next().unwrap_or(text).to_string());
        }
    }
    // v1's frozen view: the AST's own interner carried [parse names,
    // dep interns] and NOTHING else ever wrote to it — the lookups
    // below (the binding lanes, the iface pass's use-gate) read that
    // exact table. The ctx's live interner grows past it (the iface
    // pass re-interns trait and method names), so the snapshot keeps
    // every read answering v1's question against v1's word.
    ctx.allow_uses = allow_uses;
    // the participation contract's taker half: the import right THIS
    // unit's own manifest grants (`builtin.reflect`). The bind gates
    // read it against the rows' `gated_origin` flag, and the ambient
    // tree composes gated rows only for a declaring unit (an
    // undeclared unit's view tombstones the module child instead)
    ctx.builtin_reflect = builtin_reflect;
    // the participation contract's taker half: the capability keys
    // THIS unit's own manifest declares — the declaring side reads
    // them at the export lay (the gated origin)
    ctx.declared_keys = declared_keys.to_vec();
    // the core-only exemptions' identity key: THIS unit is the
    // engine-mounted core tree (the marker the embedded constructors
    // set — never the user-controlled spec string)
    ctx.engine_core = engine_core;
    // the file-module inputs (phase 3): the file layout + scope tree
    // this unit resolves against (flat for single-file packages)
    ctx.mods = mods.clone();
    // the own-package use bindings (the intra-package import): the
    // graph validation's rows — a bare name bound by `use imp::{ X }`
    // resolves through the TARGET module's decls, in the file whose
    // `use` wrote it. (Read off the pre-snapshot table — nothing has
    // interned between the dep loop and here.)
    for (site, name, target) in own_uses {
        if let Some(id) = ctx.interner.lookup(name) {
            ctx.own_uses.insert((site.clone(), id), target.clone());
        }
    }
    // `UseBinding` — one use leaf's row: `file` the importing file's
    // mod path, `head` the dep head text, `leaf` the bound bare name,
    // `qualified` flat vs `head::path::{leaf}`, `composed` the
    // host-row spelling when qualified (`net::ping`), `pub_use` a full
    // `pub use` (the ONLY vis that lays a cross-package export row —
    // law 3; a `pub(pkg)`/`pub(super)` re-export is law 2's
    // package-private edge and crosses nothing, so its bindings ride no
    // exports), `span` the use item's span (the must-bind law's error
    // site).
    struct UseBinding {
        file: String,
        head: String,
        leaf: rut_ir::IdentId,
        qualified: bool,
        composed: String,
        pub_use: bool,
        span: rut_ast::lexer::span::Span,
    }
    // the snapshot rides after the dep names, keeping the tail order
    // deterministic: parse names, dep names, then the ctx's mints.
    let frozen = ctx.interner.clone();
    // the pkg names this unit's use statements name — a qualified head
    // spelling one of these is the cross-package door the position
    // grammar refuses; the diagnostic names the use fix
    for it in ast.root().items(ast) {
        if let rut_ast::ItemRef::Use(uh) = it {
            if let Some(head) = uh.get(ast).path.first() {
                ctx.used_pkgs.insert(ast.name(head.ident).to_string());
            }
        }
    }
    // ---- T1: the per-file binding index. One walk over the AST's use
    // items (the `dep_use_heads` walk's shape), each leaf keyed by the
    // importing file's mod path (`layout.file_of`; `""` = the root).
    // This is the single source of truth for "which file bound what
    // from which head": the binding loops below insert every dep row
    // per (file, leaf) row instead of unit-globally.
    // the own-package claims: the graph validation's rows — a leaf
    // these claim is the intra-package import, no dep head behind it
    let own_claims: std::collections::HashSet<(String, rut_ir::IdentId)> = own_uses
        .iter()
        .filter_map(|(site, name, _)| frozen.lookup(name).map(|id| (site.clone(), id)))
        .collect();
    let mut use_bindings: Vec<UseBinding> = Vec::new();
    for it in ast.root().items(ast) {
        if let rut_ast::ItemRef::Use(uh) = it {
            let u = uh.get(ast);
            let (path, names) = (&u.path, &u.names);
            let head = ast.name(path[0].ident).to_string();
            let file = ctx.mods.file_of(it.span(ast).lo).to_string();
            let span = it.span(ast);
            let prefix = path[1..]
                .iter()
                .map(|s| ast.name(s.ident).to_string())
                .collect::<Vec<_>>()
                .join("::");
            for n in names {
                // the intra-package lane: the graph validation
                // recorded these leaves in `own_uses` — they bind
                // through the target module, never through a dep head
                if own_claims.contains(&(file.clone(), n.ident)) {
                    continue;
                }
                let (qualified, composed) = if path.len() >= 2 {
                    (true, format!("{prefix}::{}", ast.name(n.ident)))
                } else {
                    (false, String::new())
                };
                use_bindings.push(UseBinding {
                    file: file.clone(),
                    head: head.clone(),
                    leaf: n.ident,
                    qualified,
                    composed,
                    pub_use: u.vis() == rut_ast::Vis::Pub,
                    span,
                });
            }
        }
    }
    // law 3's cross-package hand-off: the graph's own-lane walk found
    // `use b::{ f }` where `b` (a module of this package) re-exports a
    // DEPENDENCY's `f`. The row's path is the target's exporting
    // spelling — head = the dependency, interior = the walked module,
    // leaf = the name — so the binding is a use of THIS file against the
    // dependency's export row (nothing chases a path across the
    // boundary). The synthetic row shares the consumer's own
    // `(file, leaf)` site: the must-bind ledger already covers it, and a
    // `pub use` here re-exports the dependency's row in turn.
    for (file, leaf, path) in foreign_uses {
        if path.len() < 2 {
            continue;
        }
        let head = &path[0];
        let interior = &path[1..path.len() - 1];
        let Some(id) = frozen.lookup(leaf) else {
            continue;
        };
        let Some(orig) = use_bindings
            .iter()
            .find(|b| b.file == *file && b.leaf == id)
        else {
            continue;
        };
        let (qualified, composed) = if interior.is_empty() {
            (false, String::new())
        } else {
            (true, format!("{}::{leaf}", interior.join("::")))
        };
        if use_bindings
            .iter()
            .any(|b| b.file == *file && b.head == *head && b.leaf == id)
        {
            continue;
        }
        use_bindings.push(UseBinding {
            file: file.clone(),
            head: head.clone(),
            leaf: id,
            qualified,
            composed,
            pub_use: orig.pub_use,
            span: orig.span,
        });
    }
    // the binding sites for one dep export row: `text` is the row's
    // export spelling — bare, or `net::ping` for a host mod row.
    // Answers the `(binding file, bound leaf)` pairs: a host mod row
    // binds under the LEAF of the qualified use that composed its
    // spelling; a bare row binds in every file whose use leaf (flat
    // or qualified) matches, skipping sites an own-package binding
    // claims (today's `use_bound_here` guard, hoisted into the
    // binding). `head` is the SPELLED head text — the use row's key.
    let binding_sites = |head: &str, text: &str| -> Vec<(String, rut_ir::IdentId)> {
        if text.contains("::") {
            use_bindings
                .iter()
                .filter(|b| b.qualified && b.head == head && b.composed == text)
                .map(|b| (b.file.clone(), b.leaf))
                .collect()
        } else {
            let Some(id) = frozen.lookup(text) else {
                return Vec::new();
            };
            use_bindings
                .iter()
                .filter(|b| {
                    b.head == head && b.leaf == id && !own_claims.contains(&(b.file.clone(), id))
                })
                .map(|b| (b.file.clone(), b.leaf))
                .collect()
        }
    };
    // the binding's own span: the use item that bound the (file, leaf)
    // pair — the gate diagnostics' attribution site (a binding-gate
    // error names the use line, not span 0). The span-0 fallback
    // covers a site no use row carries (never fires for the real
    // bindings; the hand-off rows share their origin's span).
    let bind_span = |site: &str, id: rut_ir::IdentId| -> Span {
        use_bindings
            .iter()
            .find(|b| b.file == site && b.leaf == id)
            .map(|b| b.span)
            .unwrap_or_else(|| Span::new(0, 0))
    };
    // the value-lane names the mounted dep exports carry — the
    // terminal-miss hint's table: a miss on one of these names the
    // exact fix ("no `use` statement names it") instead of a plain
    // unknown-name. Only ids the interner already carries record (no
    // new interns — the name table's byte-stability is load-bearing).
    for text in &dep_export_leaf_texts {
        if let Some(id) = ctx.interner.lookup(text) {
            ctx.dep_exports.insert(id);
        }
    }
    // the orphan rule's locality input: this unit's own
    // pkg spec. Every decl's origin IS its module — no source crosses
    // a boundary, the origin map is gone.
    ctx.own_spec = module_name.to_string();
    // THE COMPILE LAW: the unit's own host rows collect here, from the
    // same AST the ordinary decls compile from (the one parse, one
    // grammar). Each row lays its bodyless thunk (the `HostThunk`
    // inst, `compile_host_thunk` filling it from `host_row_sigs` at
    // the drain) and registers the wire signature under the interned
    // registration name — `pkg::path::name` through the row's own
    // `full_name`, the scope the bare half of the mount key spells. A
    // non-crossing signature refuses at the row's own span; the pub
    // rows' export rows lay beside the ordinary export loop below.
    let (host_rows, host_diags) = crate::host::collect(ast, mods);
    if !host_diags.is_empty() {
        diags.extend(host_diags);
        return fail(diags);
    }
    let host_scope = crate::identity::mount_name(module_name);
    let mut laid_host_rows: Vec<(crate::session::HostRow, rut_ir::IdentId, u32)> = Vec::new();
    for row in host_rows {
        let id = ctx.intern(&row.full_name(host_scope));
        ctx.host_row_sigs.insert(id, (row.params.clone(), row.ret));
        let fid = ctx.ensure_inst(crate::check::Inst {
            key: crate::check::FnKey::HostThunk(id),
            subst: vec![],
            iface_origins: vec![],
        });
        laid_host_rows.push((row, id, fid));
    }
    // the binding gate: the names this module's `use` statements wrote
    // — read off the AST before any binding runs
    for it in ast.root().items(ast) {
        if let rut_ast::ItemRef::Use(uh) = it {
            ctx.used.extend(uh.get(ast).names.iter().map(|n| n.ident));
        }
    }
    // trait names resolve across ALL uses (an impl may live in a
    // different module than the trait it implements):
    // trait text -> this module's registered trait id
    let mut ext_trait: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
    let mut trait_maps: Vec<TraitMapRow<'_>> = Vec::new();
    for (dep_scope, exports, origin, head) in uses {
        // ---- pass 1: interface declarations from every dep's exports. A
        // descriptor registers when its name was used (the use-both
        // gate's binding); inst-descriptor rows ride nameless. A
        // descriptor whose local the exports' OWN type rows reference
        // in an `[interface]` row ALSO registers — namelessly when the
        // name was not used: `use_types` remaps those rows' iface ids
        // through this pass's trait map, and an unregistered local
        // leaves the id stale. The re-shipped rows carry the
        // intermediate exporter's private numbering, so the stale id
        // names whatever interface happens to sit at that index in
        // THIS table — the cross-scope misbind that mistypes every
        // signature mentioning it (the duplicate-boot-scope family).
        let iface_refs: std::collections::HashSet<u32> = exports
            .type_blocks
            .iter()
            .flat_map(|(_, rows)| rows.iter())
            .filter_map(|d| match &d.kind {
                TyKind::IfaceObj { iface_id } => Some(*iface_id),
                _ => None,
            })
            .collect();
        let impl_trait_texts: std::collections::HashSet<&str> = std::collections::HashSet::new();
        let mut tmap: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
        for t in &exports.ifaces {
            let text = exports.names.name(t.name);
            // an inst descriptor's spelling (`Readable<#T>`) is not a
            // declaration name: it rides for the trait map's remap and
            // registers nameless (no use-gate, no dispatch registry)
            let is_inst_desc = text.contains('<');
            let used_name = frozen.lookup(text).filter(|id| ctx.used.contains(id));
            let carried_ref = iface_refs.contains(&t.local);
            if !carried_ref
                && !is_inst_desc
                && used_name.is_none()
                && !impl_trait_texts.contains(text)
            {
                continue;
            }
            let reg_name = if is_inst_desc || (carried_ref && used_name.is_none()) {
                None
            } else {
                used_name
            };
            // a re-export must never steal an existing NAME binding:
            // the declaring record's row carries the true generics
            // count and origin (a carried-ref re-registration exists to
            // decode the re-shipped rows' ids, not to rebind the name)
            let reg_name = match reg_name {
                Some(n) if ctx.extern_iface_decls.contains_key(&n) => None,
                r => r,
            };
            let cid = ctx.add_extern_iface_decl(reg_name, t, &exports.names);
            // the trait's origin pkg rides the binding
            if let Some(n) = reg_name {
                ctx.extern_origins.insert(n, origin.clone());
            }
            tmap.insert(t.local, cid);
            // ext_trait stays name-resolution surface: a carried-ref
            // re-registration (the name never used here) does not make
            // the trait text resolvable
            if reg_name.is_some() || is_inst_desc {
                ext_trait.insert(text.to_string(), cid);
            }
        }
        trait_maps.push((*dep_scope, exports, tmap, origin.clone(), head.clone()));
    }
    // ---- pass 2: type descriptors (types first: descriptors must be in
    // the table before any own type is interned — TypeTable::use_block;
    // names re-intern from the exporter's interner)
    for (_, exports, tmap, _, _) in &trait_maps {
        ctx.use_types(exports.type_blocks.clone(), &exports.names, tmap);
    }
    // the seeds' requester rows join AFTER the roots (see the seed
    // half below the drain): the owner's own block must intern at the
    // exact locals the un-seeded compile gave it, or every export id
    // an earlier-compiled consumer already bound goes stale.
    // ---- pass 3: fns, consts, types, impls, natives. Every lane
    // binds per (file, leaf) off `use_bindings` — a flat row binds in
    // every file whose leaf matches, a host mod row in the file whose
    // qualified use composed its spelling; no site, no binding (the
    // per-file binding law; the vacuous name-table lookup is gone).
    // The binding key is the SPELLED head (`head` — the use row's
    // text); `origin` (the exporter's mount key) rides the owner
    // anchors.
    //
    // The must-bind ledger fills alongside: every `(file, leaf)` pair a
    // loop actually inserted, plus the names that bind AMBIENT (the
    // flagged prelude rows, the primitive impls — a use leaf naming one
    // stays redundant-but-legal). The validated-must-bind walk after
    // the pass reads these; the trait lane rides `extern_iface_decls`
    // (trait names resolve across ALL uses — the use-both gate).
    let mut bound_sites: std::collections::HashSet<(String, rut_ir::IdentId)> =
        std::collections::HashSet::new();
    // the gated-origin refusals own the unit's fail: a gated row never
    // bound, so every later stage would only pile use-site misses on
    // top of the gate's fix message — the gate diags (one per refused
    // leaf, at the use lines) ARE the unit's diagnostics
    let mut gated_refused = false;
    let mut ambient_names: std::collections::HashSet<rut_ir::IdentId> =
        std::collections::HashSet::new();
    // the `pub use` const re-exports: (importing file's mod path, the
    // bound name id, ty, bits) — laid onto the unit's own exports
    // after the binding passes (spelled mod-qualified, like every
    // module row)
    let mut reexport_consts: Vec<(String, rut_ir::IdentId, TypeId, u64)> = Vec::new();
    // v27: the `pub use` re-export rows of the non-value kinds — one per
    // (importing file's mod path, bound leaf). A row carries the
    // DECLARING unit's identity (the fn's `(scope, local)`, the type's
    // scope + local, the generic's owner), never the re-exporter's, so a
    // chain of re-exports collapses to the original spelling. Each vector
    // is sorted by (file, leaf text) before it is laid: the pack's bytes
    // must not depend on the dep iteration order.
    let mut reexport_fns: Vec<(String, rut_ir::IdentId, rut_ir::program::ExportedFn)> = Vec::new();
    let mut reexport_generic_fns: Vec<(
        String,
        rut_ir::IdentId,
        rut_ir::program::ExportedGenericFn,
    )> = Vec::new();
    let mut reexport_types: Vec<(String, rut_ir::IdentId, rut_ir::program::ExportedType)> =
        Vec::new();
    // a re-exported struct carries its DECLARING unit's inherent rows too
    // — the methods are part of the type's usable surface (a consumer's
    // declared conformance and method calls read them), and their
    // `local`s name the declaring unit's fns exactly like the type row
    let mut reexport_inherents: Vec<(String, rut_ir::IdentId, rut_ir::program::ExportedInherent)> =
        Vec::new();
    // the `pub use` use row that imported `id` from the spelled head —
    // the re-export site an export row is spelled by (one name, one row)
    let reexport_site = |head: &str, id: rut_ir::IdentId| -> Option<String> {
        use_bindings
            .iter()
            .find(|b| b.head == head && b.leaf == id && b.pub_use)
            .map(|b| b.file.clone())
    };
    // the integer primitives' numeric methods: the lowering table is
    // compiler-owned (`rut_ir::primitives::prim_methods`), ambient on the
    // primitive — `x.wrapping_add(y)` needs no `use`. The builtin source's
    // `primitive` bodies declare the same member set; the checker
    // validates the two against each other.
    for (prim, n, i) in rut_ir::primitives::prim_methods() {
        let name = ctx.intern(rut_ir::sym::text(n).unwrap_or_default());
        ambient_names.insert(name);
        ctx.add_builtin_impl(name, prim, i);
    }
    for (dep_scope, exports, _tmap, origin, head) in trait_maps.iter() {
        let dep_scope = *dep_scope;
        // the `use builtin::{ X }` miss hint derives from the compiled builtin
        // exports' gated `pub` names
        if *head == sym::ENGINE_PKG {
            for f in &exports.funcs {
                let id = ctx.intern(exports.names.name(f.name));
                ctx.pub_core.insert(id);
            }
            for g in &exports.fn_generics {
                let id = ctx.intern(exports.names.name(g.name));
                ctx.pub_core.insert(id);
            }
            for c in &exports.consts {
                let id = ctx.intern(exports.names.name(c.name));
                ctx.pub_core.insert(id);
            }
            for t in &exports.type_exports {
                let id = ctx.intern(exports.names.name(t.name));
                ctx.pub_core.insert(id);
            }
            for t in &exports.ifaces {
                let id = ctx.intern(exports.names.name(t.name));
                ctx.pub_core.insert(id);
            }
        }
        for f in &exports.funcs {
            let text = exports.names.name(f.name);
            let sites = binding_sites(head, text);
            if sites.is_empty() {
                continue;
            }
            let exported_types: Vec<(rut_ir::IdentId, TypeId)> = exports
                .type_exports
                .iter()
                .map(|t| (t.name, TypeId::pack(t.scope.unwrap_or(dep_scope), t.local)))
                .collect();
            let ret2 = ctx.respell_future_ret(f.ret, &exported_types);
            // the row's declaring unit: an ordinary row is the exporter's
            // own (`None`), a re-export row spells the unit that compiled
            // the fn
            let row_scope = f.scope.unwrap_or(dep_scope);
            for (site, id) in sites {
                bound_sites.insert((site.clone(), id));
                // the manifest gate's origin law: a row re-laid from
                // builtin's reflect module IS the capability — the
                // importing unit binds it only when its OWN manifest
                // declares it (whatever spelling brought the row in)
                if f.gated_origin && !builtin_reflect {
                    diags.push(Diag::new(bind_span(&site, id), REFLECT_GATE_MSG));
                    gated_refused = true;
                    continue;
                }
                ctx.add_extern_fn(
                    &site,
                    id,
                    crate::link::pack_fid(row_scope, f.local),
                    f.params.clone(),
                    ret2,
                    f.is_async,
                    f.host.map(|h| exports.names.name(h).to_string()),
                    f.type_params,
                    f.linkage == rut_ir::program::Linkage::Intrinsic,
                );
                if let Some(file) = reexport_site(head, id) {
                    // the gated-origin row law: the flag CHAINS — a
                    // re-export row copies its origin row's flag, so a
                    // chain of re-exports carries the declaring
                    // surface's bit to every spelling downstream
                    let gated_origin = f.gated_origin;
                    reexport_fns.push((
                        file,
                        id,
                        rut_ir::program::ExportedFn {
                            name: id,
                            params: f.params.clone(),
                            ret: f.ret,
                            local: f.local,
                            // the DECLARING unit (a chain's carried scope
                            // wins; an ordinary row's exporter is
                            // `dep_scope`)
                            scope: Some(row_scope),
                            is_async: f.is_async,
                            type_params: f.type_params,
                            gated_origin,
                            // the host registration name re-interns into
                            // THIS unit's exports' names (only a host row
                            // carries one)
                            host: f.host.map(|h| ctx.intern(exports.names.name(h))),
                            // a re-export row copies the DECLARING row's
                            // linkage flag
                            linkage: f.linkage,
                        },
                    ));
                }
            }
        }
        // the async Future trait objects re-spell at the binding: a
        // linked pkg's `Future<Response>` ret is ITS unit's
        // instantiation (per-unit minted); the importing unit's await
        // keys the Future iface_inst per-unit, so the ret re-spells to
        // THIS unit's `Future<Response>` — the element decodes from the
        // instantiation's name (its only carrier) and resolves through
        // the same record's own type exports (carried unconditionally
        // by `use_types`)
        // exported generic fns (the linkable-structs phase): the
        // placeholder signature + the declaring pkg — the call site
        // infers against it and requests the body. Per (file, leaf).
        for g in &exports.fn_generics {
            let text = exports.names.name(g.name);
            for (site, id) in binding_sites(head, text) {
                bound_sites.insert((site.clone(), id));
                // the manifest gate's origin law (the fns loop's twin):
                // a reflect-origin row binds only for a declaring unit
                if g.gated_origin && !builtin_reflect {
                    diags.push(Diag::new(bind_span(&site, id), REFLECT_GATE_MSG));
                    gated_refused = true;
                    continue;
                }
                let params: Vec<rut_ir::IdentId> = g
                    .params
                    .iter()
                    .map(|&p| ctx.intern(exports.names.name(p)))
                    .collect();
                // the owner anchor: the DECLARING package (a re-export
                // row's carried owner wins; an ordinary row is this
                // mount key)
                let owner = g
                    .owner
                    .map(|o| exports.names.name(o).to_string())
                    .unwrap_or_else(|| origin.clone());
                ctx.add_extern_generic_fn(&site, id, owner, params.clone(), g.args.clone(), g.ret);
                if let Some(file) = reexport_site(head, id) {
                    let owner = g
                        .owner
                        .map(|o| ctx.intern(exports.names.name(o)))
                        .unwrap_or_else(|| ctx.intern(origin));
                    // the gated-origin row law (the fns lay's twin): the
                    // flag chains from the declaring row
                    let gated_origin = g.gated_origin;
                    reexport_generic_fns.push((
                        file,
                        id,
                        rut_ir::program::ExportedGenericFn {
                            name: id,
                            params,
                            args: g.args.clone(),
                            ret: g.ret,
                            owner: Some(owner),
                            gated_origin,
                        },
                    ));
                }
            }
        }
        // builtin's const stays USE-GATED: the primitive names ride the
        // name prelude ambient by kind, its const does not — `NAN` is
        // `use builtin::{NAN}` explicit. Other pkgs' consts bind where
        // their use was written (a lib module const rides its own
        // pkg's export row; a host surface carries none — the
        // host-const lane died with calc_host). A `pub use`
        // const binding is a RE-EXPORT EDGE: the row also rides this
        // unit's own exports, spelled by the importing file's mod path
        // (`math::PI` for a `pub use builtin::math::{ PI }` in
        // `math.rut`) — self-contained rows (consts are
        // f64-manifest rows, so the type is the universal `f64`, never
        // a scope-packed id).
        for c in &exports.consts {
            let text = exports.names.name(c.name);
            let Some(id) = frozen.lookup(text) else {
                continue;
            };
            for (site, id) in binding_sites(head, text) {
                bound_sites.insert((site.clone(), id));
                ctx.add_extern_const(&site, id, c.ty, c.bits);
            }
            for b in use_bindings
                .iter()
                .filter(|b| b.head == *head.as_str() && b.leaf == id && b.pub_use)
            {
                reexport_consts.push((b.file.clone(), id, c.ty, c.bits));
            }
        }
        for t in &exports.type_exports {
            let text = exports.names.name(t.name);
            let scope = t.scope.unwrap_or(dep_scope);
            let ty_id = TypeId::pack(scope, t.local);
            // declared-conformance rows cross for EVERY exported type, not
            // only names this file binds: a factory's return type can carry
            // a generic instantiation the consumer never spells.
            if !t.impls.is_empty() {
                if t.is_generic {
                    let base = ctx.intern(exports.names.name(t.name));
                    let params: Vec<rut_ir::IdentId> = t
                        .params
                        .iter()
                        .map(|&p| ctx.intern(exports.names.name(p)))
                        .collect();
                    ctx.add_extern_impl_template(base, &params, &t.impls);
                    ctx.extern_generic_templates.insert(base, ty_id);
                    let owner = t
                        .owner
                        .map(|o| exports.names.name(o).to_string())
                        .unwrap_or_else(|| origin.clone());
                    ctx.decl_owner.entry(base).or_insert(owner);
                } else {
                    ctx.add_extern_impls(ty_id, &t.impls);
                }
            }
            // the head's declared conformance crosses by TYPE ROW, not
            // only by a used NAME: a concrete returned by a used fn is
            // bound to the interface at the consumer's boundary even
            // when the consumer never wrote the type's name
            if !t.is_generic {
                ctx.add_extern_impls(ty_id, &t.impls);
            }
            // builtin's `Future<T>` template: the weave mints struct
            // instances without a source `use`, so the template is
            // recorded whether or not this file spelled the name
            if *head == sym::ENGINE_PKG
                && text == rut_ir::sym::text(rut_ir::sym::FUTURE).unwrap_or_default()
                && t.is_generic
            {
                let params: Vec<rut_ir::IdentId> = t
                    .params
                    .iter()
                    .map(|&p| ctx.intern(exports.names.name(p)))
                    .collect();
                let owner = t
                    .owner
                    .map(|o| exports.names.name(o).to_string())
                    .unwrap_or_else(|| origin.clone());
                ctx.future_generic = Some(crate::check::ExternGeneric {
                    owner,
                    params,
                    template: ty_id,
                });
            }
            for (site, id) in binding_sites(head, text) {
                bound_sites.insert((site.clone(), id));
                // the manifest gate's origin law (the fns loop's twin):
                // a reflect-origin row binds only for a declaring unit
                if t.gated_origin && !builtin_reflect {
                    diags.push(Diag::new(bind_span(&site, id), REFLECT_GATE_MSG));
                    gated_refused = true;
                    continue;
                }
                // the DECLARING package (a re-export row's owner anchor
                // wins; an ordinary row is this exporter's)
                let owner = t
                    .owner
                    .map(|o| exports.names.name(o).to_string())
                    .unwrap_or_else(|| origin.clone());
                // a used enum: the member paths resolve through the
                // registry; the descriptor row rode use_types above
                if let TyKind::Enum { members } = ctx.types.kind(ty_id).clone() {
                    ctx.add_extern_enum(&site, id, ty_id, members);
                }
                ctx.add_extern_type(&site, id, ty_id);
                // the v36 linkage flag: an intrinsic type's literal is
                // banned and its methods lower from the table
                if t.linkage == rut_ir::program::Linkage::Intrinsic {
                    ctx.add_intrinsic_type(ty_id);
                }
                // the type's origin pkg rides the binding
                ctx.extern_origins.insert(id, owner.clone());
                // the head's declared conformance: a plain type binds its
                // crossable rows; a generic template binds the rows per
                // instantiation (the consumer substitutes its arguments)
                if t.is_generic {
                    ctx.add_extern_generic_impls(id, &t.impls);
                }
                // a linked generic: the template row (its placeholder
                // fields came across in the carried block), the parameter
                // names in order, and the declaring pkg — the owner every
                // instantiation is requested from
                if t.is_generic {
                    let params: Vec<rut_ir::IdentId> = t
                        .params
                        .iter()
                        .map(|&p| ctx.intern(exports.names.name(p)))
                        .collect();
                    let template_row = TypeId::pack(scope, t.local);
                    ctx.add_extern_generic(id, owner.clone(), params, template_row);
                }
                if let Some(file) = reexport_site(head, id) {
                    let params: Vec<rut_ir::IdentId> = t
                        .params
                        .iter()
                        .map(|&p| ctx.intern(exports.names.name(p)))
                        .collect();
                    // the gated-origin row law for TYPE rows (the fns
                    // lay's twin): the flag chains from the declaring
                    // row — core's type rows lay the origin themselves
                    let gated_origin = t.gated_origin;
                    reexport_types.push((
                        file.clone(),
                        id,
                        rut_ir::program::ExportedType {
                            name: id,
                            local: t.local,
                            is_generic: t.is_generic,
                            params,
                            scope: Some(scope),
                            // the DECLARING package: the owner anchor a
                            // generic instantiation routes to, and the
                            // origin a carried field's visibility hint
                            // names (a chain's carried owner wins)
                            owner: t
                                .owner
                                .map(|o| ctx.intern(exports.names.name(o)))
                                .or_else(|| Some(ctx.intern(origin))),
                            impls: t.impls.clone(),
                            gated_origin,
                            linkage: t.linkage,
                        },
                    ));
                    // the declaring unit's inherent rows for this struct
                    for ih in &exports.inherents {
                        if ih.target != ty_id {
                            continue;
                        }
                        let methods: Vec<rut_ir::program::ExportedMethod> = ih
                            .methods
                            .iter()
                            .map(|m| rut_ir::program::ExportedMethod {
                                name: ctx.intern(exports.names.name(m.name)),
                                params: m.params.clone(),
                                ret: m.ret,
                                local: m.local,
                                marker: m.marker,
                                generics: m
                                    .generics
                                    .iter()
                                    .map(|&g| ctx.intern(exports.names.name(g)))
                                    .collect(),
                            })
                            .collect();
                        reexport_inherents.push((
                            file.clone(),
                            id,
                            rut_ir::program::ExportedInherent {
                                target: ty_id,
                                methods,
                            },
                        ));
                    }
                }
            }
        }
        // inherent-method rows (the linkable-structs phase): the
        // used structs' method signatures + fn ids, each fn
        // scope-qualified with the exporter's scope. A generic struct's
        // row carries the TEMPLATE (placeholder signatures, fn local
        // zero) — the call site substitutes and requests. The rows'
        // ids (target, params, rets) spell the EXPORTER'S own scope
        // verbatim — re-spelled here to `TypeId::pack(dep_scope, local)`,
        // the same law the type exports speak, or two linked pkgs (each
        // compiling as its own scope 1) collide on their ids.
        //
        // A unit that binds no inherent-method rows compiles to the same bytes
        // whether or not the prelude is mounted.
        if !exports.inherents.is_empty() {
            // the exporter's OWN block closes the carried list (the
            // emission law), so the last block names the exporter's own
            // scope
            let own_scope = exports
                .type_blocks
                .last()
                .map(|(s, _)| *s)
                .unwrap_or(dep_scope);
            for ih in &exports.inherents {
                // the struct's declaring unit: an ordinary row is the
                // exporter's own packed scope; a re-exported struct's row
                // spells its declaring unit (and the method locals belong
                // to THAT unit's fn table)
                let target2 = respell_exported_ty(ih.target, own_scope, dep_scope);
                let row_scope = target2.scope_id();
                let methods: Vec<rut_ir::program::ExportedMethod> = ih
                    .methods
                    .iter()
                    .map(|m| rut_ir::program::ExportedMethod {
                        name: ctx.intern(exports.names.name(m.name)),
                        params: m
                            .params
                            .iter()
                            .map(|p| respell_exported_ty(*p, own_scope, dep_scope))
                            .collect(),
                        ret: respell_exported_ty(m.ret, own_scope, dep_scope),
                        local: crate::link::pack_fid(row_scope, m.local),
                        marker: m.marker,
                        generics: m
                            .generics
                            .iter()
                            .map(|&g| ctx.intern(exports.names.name(g)))
                            .collect(),
                    })
                    .collect();
                // the v36 linkage flag rides the type row: a type's
                // members inherit its linkage
                let is_intrinsic = exports
                    .type_exports
                    .iter()
                    .find(|t| TypeId::pack(t.scope.unwrap_or(dep_scope), t.local) == target2)
                    .is_some_and(|t| t.linkage == rut_ir::program::Linkage::Intrinsic);
                ctx.add_extern_inherent(target2, methods, is_intrinsic);
                // the struct's declaring pkg anchors the mirror requests
                // (`MutCtx::set<A, R>` — a PLAIN struct's generic method —
                // names its owner through this row; `owner_of_data`
                // reads it). A re-export row carries the declaring
                // package; an ordinary row is this exporter's.
                let owner = exports
                    .type_exports
                    .iter()
                    .find(|t| TypeId::pack(t.scope.unwrap_or(dep_scope), t.local) == target2)
                    .and_then(|t| t.owner)
                    .map(|o| exports.names.name(o).to_string())
                    .unwrap_or_else(|| origin.clone());
                ctx.decl_owner
                    .insert(ctx.types.type_at(target2).name, owner);
            }
        }
    }
    // the dep-module bindings: a flat use leaf naming the dep's
    // `pub mod` row binds the MODULE (`use calc::{ math }` — the
    // qualified forms `math::sqrt(x)`/`math::PI` resolve through it),
    // and a dep whose exports carry module-qualified rows (a mod
    // tree) binds its own NAME at the ambient site — the pkg-rooted
    // fully-qualified path (`calc::math::sqrt(x)`, no use) is the
    // manifest's own naming, unit-global like the trait lane.
    {
        // one tree per head: the module rows composed off the dep
        // exports' own spellings (`math::sqrt` → the child `math`,
        // the member `sqrt`). `insert` walks/creates the path's child
        // chain first (segments keyed by the CONSUMER's ids — only a
        // segment the source spells can be walked), then lays the
        // member row.
        fn insert(
            frozen: &rut_ir::Interner,
            tree: &mut crate::check::DepMod,
            path: &[&str],
            lay: impl FnOnce(&mut crate::check::DepMod),
        ) {
            let mut m = tree;
            for seg in path {
                let Some(id) = frozen.lookup(seg) else {
                    return; // a segment this unit never spelled —
                }; // unwalkable here, the row stays unreachable
                m = m.children.entry(id).or_default();
            }
            lay(m);
        }
        for (dep_scope, exports, _tmap, origin, head) in trait_maps.iter() {
            let dep_scope = *dep_scope;
            let mut tree = crate::check::DepMod::default();
            let mut has_rows = false;
            for f in &exports.funcs {
                let text = exports.names.name(f.name);
                let Some((path, member)) = split_qualified(text) else {
                    continue; // a root row — the flat lane's own
                };
                // the gated-origin row law (the ambient half): a gated
                // row never composes for an undeclared unit — its
                // module path child tombstones instead, and the
                // module-leaf binding and the qualified-head walks
                // answer the gate message off the tree's fact. The
                // tombstone needs only the path the unit spells, never
                // the member name.
                if f.gated_origin && !builtin_reflect {
                    has_rows = true;
                    insert(&frozen, &mut tree, &path, |m| m.gated = true);
                    continue;
                }
                let Some(id) = frozen.lookup(member) else {
                    continue;
                };
                has_rows = true;
                let exported_types: Vec<(rut_ir::IdentId, TypeId)> = exports
                    .type_exports
                    .iter()
                    .map(|t| (t.name, TypeId::pack(t.scope.unwrap_or(dep_scope), t.local)))
                    .collect();
                let ret2 = ctx.respell_future_ret(f.ret, &exported_types);
                let row = crate::check::ExternFn {
                    func: crate::link::pack_fid(f.scope.unwrap_or(dep_scope), f.local),
                    params: f.params.clone(),
                    ret: ret2,
                    is_async: f.is_async,
                    host: f.host.map(|h| exports.names.name(h).to_string()),
                    type_params: f.type_params,
                    is_intrinsic: f.linkage == rut_ir::program::Linkage::Intrinsic,
                };
                insert(&frozen, &mut tree, &path, |m| {
                    m.fns.insert(id, row);
                });
            }
            for g in &exports.fn_generics {
                let text = exports.names.name(g.name);
                let Some((path, member)) = split_qualified(text) else {
                    continue;
                };
                // the gated-origin row law (the fns loop's twin)
                if g.gated_origin && !builtin_reflect {
                    has_rows = true;
                    insert(&frozen, &mut tree, &path, |m| m.gated = true);
                    continue;
                }
                let Some(id) = frozen.lookup(member) else {
                    continue;
                };
                has_rows = true;
                let params: Vec<rut_ir::IdentId> = g
                    .params
                    .iter()
                    .map(|&p| ctx.intern(exports.names.name(p)))
                    .collect();
                let row = crate::check::ExternGenericFn {
                    owner: origin.clone(),
                    params,
                    args: g.args.clone(),
                    ret: g.ret,
                };
                insert(&frozen, &mut tree, &path, |m| {
                    m.generic_fns.insert(id, row);
                });
            }
            for c in &exports.consts {
                let text = exports.names.name(c.name);
                let Some((path, member)) = split_qualified(text) else {
                    continue;
                };
                let Some(id) = frozen.lookup(member) else {
                    continue;
                };
                has_rows = true;
                let (ty, bits) = (c.ty, c.bits);
                insert(&frozen, &mut tree, &path, |m| {
                    m.consts.insert(id, (ty, bits));
                });
            }
            if !has_rows {
                continue; // a flat dep — no module path can root inside
            }
            // the pkg-name root binds AMBIENT: the fully-qualified
            // path (`calc::math::sqrt(x)`) is the manifest's own
            // naming, never a use's
            if let Some(head_id) = frozen.lookup(head.as_str()) {
                ctx.add_extern_mod(AMBIENT_SITE, head_id, tree.clone());
            }
            // a flat use leaf naming a `pub mod` row of the dep's root
            // binds the MODULE in the use's file (the per-file law). A
            // leaf whose ambient-tree child is the gated tombstone
            // refuses at the use line instead — the recognition keys
            // on the tombstoned child (the fact the tree carries),
            // never the decl-row classification
            let root_rows = dep_decls
                .iter()
                .find(|(h, _)| h == head.as_str())
                .and_then(|(_, t)| t.get(""));
            for b in &use_bindings {
                if b.head != *head.as_str() || b.qualified {
                    continue;
                }
                if let Some(child) = tree.children.get(&b.leaf) {
                    if child.gated {
                        bound_sites.insert((b.file.clone(), b.leaf));
                        diags.push(Diag::new(b.span, REFLECT_GATE_MSG));
                        gated_refused = true;
                        continue;
                    }
                }
                if let Some(rows) = root_rows {
                    let leaf_text = ast.name(b.leaf);
                    if rows
                        .iter()
                        .any(|d| d.name == leaf_text && d.kind == crate::mods::DeclKind::Mod)
                    {
                        if let Some(child) = tree.children.get(&b.leaf) {
                            bound_sites.insert((b.file.clone(), b.leaf));
                            let child = child.clone();
                            ctx.add_extern_mod(&b.file, b.leaf, child);
                        }
                    }
                }
            }
        }
    }
    // the gated refusals own the fail (see `gated_refused`): the
    // binding gates and the tombstones spoke, the unit stops here
    if gated_refused {
        return fail(diags);
    }
    // ---- validated-must-bind (plan10 phase 2): every `use` leaf that
    // binds nothing in its own file errors AT THE USE LINE — a hard
    // error where the `use` was written, not at some later call site.
    // The dep's decl row (when the dep's decl text rides the mount)
    // classifies the gap: a private row names the `pub` fix, a
    // `pub async fn` names the async gap (the one helper above; the
    // phase-3 flip retunes it alone); a compiled dep's binary carries
    // no decl text, so its misses state the bare law. Ambient prelude
    // rows stay redundant-but-legal, and the trait lane binds
    // unit-globally (trait names resolve across ALL uses — the
    // use-both gate).
    if ctx.allow_uses {
        let mut bad: Vec<Diag> = Vec::new();
        let mut reported: std::collections::HashSet<(String, rut_ir::IdentId)> =
            std::collections::HashSet::new();
        for b in &use_bindings {
            if bound_sites.contains(&(b.file.clone(), b.leaf))
                || ambient_names.contains(&b.leaf)
                || ctx.extern_iface_decls.contains_key(&b.leaf)
            {
                continue;
            }
            // one error per (file, leaf): a leaf spelled twice that
            // binds nothing reports once (the duplicate law owns the
            // twice-spelled shape when the leaf does bind)
            if !reported.insert((b.file.clone(), b.leaf)) {
                continue;
            }
            let leaf_text = ast.name(b.leaf).to_string();
            // the dep module the leaf validates against: a flat leaf
            // reads the dep's root, a qualified leaf its walked module
            // (the composed spelling minus the leaf, `::` → `/` — the
            // decl table's mod-path key)
            let module = if b.qualified {
                b.composed
                    .rsplit_once("::")
                    .map(|(p, _)| p)
                    .unwrap_or("")
                    .replace("::", "/")
            } else {
                String::new()
            };
            let drow = dep_decls
                .iter()
                .find(|(h, _)| h == &b.head)
                .and_then(|(_, t)| t.get(&module))
                .and_then(|rows| rows.iter().find(|d| d.name == leaf_text));
            bad.push(Diag::new(
                b.span,
                unbound_use_msg(&leaf_text, &b.head, &module, drow),
            ));
        }
        if !bad.is_empty() {
            diags.append(&mut bad);
            return fail(diags);
        }
    }
    // the carried mirror rows join the instantiation maps (see
    // `register_carried_insts`) — after the exports bind (the extern
    // generics must be known) and before the unit's own collect
    ctx.register_carried_insts();
    ctx.collect();
    // the seed half: the requesters' rows join AFTER the roots — the
    // owner's own block must intern at the exact locals the un-seeded
    // compile gave it, or every export id an earlier-compiled consumer
    // already bound goes stale. NEW structural rows the seeded bodies
    // intern attribute to THIS unit's own scope (the seed block sits
    // above the own block; the default greatest-base attribution would
    // steal the ids into the requester's space).
    // the offer surface's crossing contract is compile-time: bad signatures are source diagnostics, never call-time
    // surprises for the embedder. The gate masks only ITSELF: a bad
    // signature rides WITH the bodies' diagnostics — the unit flows on,
    // and the stage-end check after the roots owns the fail
    ctx.check_offers();
    // module consts (load-time expression check)
    ctx.compile_module_consts();
    // compilation roots: every `offer fn` — the host-callable
    // surface. A module may have none (pure library shape);
    // `main` is an ordinary name, never a root by convention.
    let mut roots: Vec<Inst> = Vec::new();
    for name in ctx.offers.clone() {
        if ctx.find_free_fn(name) {
            roots.push(Inst {
                key: FnKey::Free(name),
                subst: vec![],
                iface_origins: vec![],
            });
        }
    }
    // library surface: every non-generic `pub fn` is usable, so its body
    // must be compiled even when nothing local calls it. PRIVATE free
    // fns join the roots at the TAIL (see the dead-code-checking block
    // before the final drain) — the pre-snapshot root set stays exactly
    // what the published envelopes were packed with, so every id a
    // consumer may already have bound keeps its local.
    for (name, node) in ctx.fn_nodes.clone() {
        let is_pub = ctx.exports.iter().any(|(n, _)| *n == name);
        if !is_pub {
            continue;
        }
        if !node.get(ctx.ast).generics.is_empty() {
            continue;
        }
        // a `pub async fn` roots too (plan10 phase 3): the export
        // materializes its woven body eagerly — the export row needs
        // the woven layout (the start wrapper mints frames of it), and
        // an uncalled export must cross exactly like a called one.
        // GENERIC async fns skipped above stay uncrossed (the weave
        // refuses generics; the use line speaks the gap).
        roots.push(Inst {
            key: FnKey::Free(name),
            subst: vec![],
            iface_origins: vec![],
        });
    }
    // library surface, struct half (the linkable-structs phase): every
    // non-generic data's pub methods are callable from a
    // consumer, so their bodies compile even when nothing local calls
    // them — the inherent export rows carry the fn ids. Generic
    // structs monomorphize per instantiation (the owner-side request
    // machinery seeds their bodies). An async METHOD roots for the
    // refusal only — an async method is refused in this build, dead or
    // called, and the export rows still carry none; generic METHODS
    // stay call-site shapes and cross in no export row. Private methods join
    // at the tail (the dead-code-checking block).
    for (dname, d) in ctx.datas.clone() {
        if !d.generics.is_empty() {
            continue;
        }
        for (mname, mnode) in &d.methods {
            let md = mnode.get(ctx.ast);
            let exported = md.vis() == Some(rut_ast::Vis::Pub);
            if !exported || !md.generics.is_empty() {
                continue;
            }
            roots.push(Inst {
                key: FnKey::Method {
                    data: dname,
                    name: *mname,
                },
                subst: vec![],
                iface_origins: vec![],
            });
        }
    }
    for root in roots {
        if ctx.compile_queue(root).is_err() {
            diags.append(&mut ctx.diags);
            return fail(diags);
        }
    }
    if !ctx.diags.is_empty() {
        diags.append(&mut ctx.diags.clone());
        return fail(diags);
    }
    diags.append(&mut ctx.diags);
    if ctx.drain_queue().is_err() || !ctx.diags.is_empty() {
        diags.append(&mut ctx.diags);
        return fail(diags);
    }
    // vtable pass 1: collects the impl fills and queues their bodies
    // (they drain with the seeds below); the SHIPPED rows assemble at
    // the tail, once the settle makes every fill resolve. A fill body
    // that cannot compile is a unit error — the diag joins ctx.diags.
    if ctx.build_vtables().is_err() || !ctx.diags.is_empty() {
        diags.append(&mut ctx.diags);
        return fail(diags);
    }
    // per-type disposal rows: `(target type, dispose func id)` per
    // `impl ..: Disposal` — the release path's table, flowing module→link
    // beside the vtables
    let disposal_impls = ctx.disposal_impls();
    if !ctx.diags.is_empty() {
        diags.append(&mut ctx.diags);
        return fail(diags);
    }
    // finalize the offer table: `offer fn`s — the whole
    // host-callable surface (`main` is an ordinary name: a
    // `pub fn main` crosses no offer row, only the crossing-checked
    // `offer fn`s do).
    let mut offers: Vec<(IdentId, u32)> = Vec::new();
    for n in ctx.offers.clone() {
        if let Some(&f) = ctx.inst_map.get(&Inst {
            key: FnKey::Free(n),
            subst: vec![],
            iface_origins: vec![],
        }) {
            offers.push((n, f));
        }
    }
    // exports: every `pub` fn + its signature, for using modules
    let mut exports = rut_ir::program::ModuleExports::default();
    let pub_exports = ctx.exports.clone();
    for (name, _) in &pub_exports {
        if let Some(&fid) = ctx.inst_map.get(&Inst {
            key: FnKey::Free(*name),
            subst: vec![],
            iface_origins: vec![],
        }) {
            if let Some(f) = ctx.funcs.get(fid as usize).cloned() {
                // the async rows carry the REAL `is_async` (plan10
                // phase 3): the woven body's ABI is the frame
                // alone, so the row's signature re-resolves off the DECL
                // in the fn's own module — the ANSWER type on the row
                // (the host-row convention) — and `local` names the
                // start wrapper the importer's call aims at. A sync row
                // keeps reading the compiled FuncCode verbatim.
                let node = ctx
                    .fn_nodes
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, n)| *n);
                let is_async = node.map(|n| n.get(ctx.ast).is_async()).unwrap_or(false);
                // a module's fn rides the exports MOD-QUALIFIED
                // (`math::sqrt`, the host rows' `net::connect`
                // convention): the consumer's qualified uses and
                // dep-module paths match the composed spelling; a
                // root fn stays bare (flat pkgs byte-identical)
                let mod_path = node
                    .map(|n| ctx.mod_of(n.span(ctx.ast)).to_string())
                    .unwrap_or_default();
                let row_name = if mod_path.is_empty() {
                    *name
                } else {
                    ctx.intern(&format!(
                        "{}::{}",
                        mod_path.replace('/', "::"),
                        ctx.name(*name)
                    ))
                };
                let (params, ret, local) = if is_async {
                    let n = node.expect("an async export has its decl node");
                    let fd = n.get(ctx.ast);
                    let saved_mod = ctx.cur_mod.clone();
                    ctx.cur_mod = ctx.mod_of(n.span(ctx.ast)).to_string();
                    let mut ps = Vec::new();
                    for &p in &fd.params {
                        let t = match p {
                            rut_ast::ParamRef::Param(ph) => ph.get(ctx.ast).ty,
                            _ => None,
                        };
                        match t {
                            Some(t) => ps.push(ctx.resolve_type(t, &[])),
                            None => ps.push(TY_I32),
                        }
                    }
                    let r = fd.ret.map(|r| ctx.resolve_type(r, &[])).unwrap_or(TY_NIL);
                    ctx.cur_mod = saved_mod;
                    let start = ctx.ensure_async_start(*name, fid, ps.clone(), r);
                    (ps, r, start)
                } else {
                    (f.params.clone(), f.ret, fid)
                };
                let linkage = node
                    .map(|n| ir_linkage(n.get(ctx.ast).linkage()))
                    .unwrap_or(rut_ir::program::Linkage::Plain);
                exports.funcs.push(rut_ir::program::ExportedFn {
                    name: row_name,
                    params,
                    ret,
                    local,
                    scope: None,
                    is_async,
                    host: None,
                    type_params: 0,
                    // the gated origin, laid by the declaring side: the
                    // engine core's own rows of a module its manifest
                    // declares a key for (the gated surface)
                    gated_origin: ctx.gated_origin(&mod_path),
                    linkage,
                });
            }
        }
    }
    // the unit's own host rows: the PUB rows lay their export rows —
    // `host` carries the registration name (`pkg::path::name`), the
    // linkage flags the row family, and the checker-facing `params`
    // are the VALUE signature (the declared type parameters ride
    // `type_params`; the call site prepends one linked type id per
    // parameter — the host-row convention). A narrower vis stays
    // intra-package: the thunk exists, the export row does not.
    for (row, id, fid) in &laid_host_rows {
        if !row.is_pub {
            continue;
        }
        let value_params = row.params[row.type_params..].to_vec();
        exports.funcs.push(rut_ir::program::ExportedFn {
            name: ctx.intern(&row.rel_name()),
            params: value_params,
            ret: row.ret,
            local: *fid,
            scope: None,
            is_async: row.is_async,
            type_params: row.type_params as u32,
            gated_origin: ctx.gated_origin(&row.path),
            host: Some(*id),
            linkage: rut_ir::program::Linkage::Host,
        });
    }
    // the `pub use` const re-exports, laid as export rows spelled by
    // the importing file's mod path — the re-exported const's own
    // spelling on this pkg's exports (the consumer's `math::PI` and
    // the dep-module tree both read it)
    for (file, name, ty, bits) in reexport_consts {
        let row_name = if file.is_empty() {
            name
        } else {
            ctx.intern(&format!("{}::{}", file.replace('/', "::"), ctx.name(name)))
        };
        exports.consts.push(rut_ir::program::ExportedConst {
            name: row_name,
            ty,
            bits,
        });
    }
    // v27: the `pub use` re-export rows — the same lay as the consts,
    // one row per (importing file's mod path, bound leaf), sorted so the
    // pack's bytes never depend on the dep iteration order. `scope` /
    // `owner` ride the row verbatim: the DECLARING unit's identity.
    let row_name_of = |ctx: &mut Ctx, file: &str, name: rut_ir::IdentId| -> rut_ir::IdentId {
        if file.is_empty() {
            name
        } else {
            ctx.intern(&format!("{}::{}", file.replace('/', "::"), ctx.name(name)))
        }
    };
    reexport_fns.sort_by_cached_key(|(f, n, _)| (f.clone(), ctx.name(*n).to_string()));
    reexport_fns.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    for (file, leaf, mut row) in reexport_fns {
        row.name = row_name_of(&mut ctx, &file, leaf);
        exports.funcs.push(row);
    }
    reexport_generic_fns.sort_by_cached_key(|(f, n, _)| (f.clone(), ctx.name(*n).to_string()));
    reexport_generic_fns.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    for (file, leaf, mut row) in reexport_generic_fns {
        row.name = row_name_of(&mut ctx, &file, leaf);
        exports.fn_generics.push(row);
    }
    reexport_types.sort_by_cached_key(|(f, n, _)| (f.clone(), ctx.name(*n).to_string()));
    reexport_types.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    for (file, leaf, mut row) in reexport_types {
        row.name = row_name_of(&mut ctx, &file, leaf);
        exports.type_exports.push(row);
    }
    reexport_inherents
        .sort_by_cached_key(|(f, n, ih)| (f.clone(), ctx.name(*n).to_string(), ih.target));
    reexport_inherents.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1 && a.2.target == b.2.target);
    for (_, _, row) in reexport_inherents {
        exports.inherents.push(row);
    }
    // inherent-method rows (the linkable-structs phase): one row
    // per struct with exported methods — a plain struct's row binds
    // the compiled fn ids; a generic struct's row spells the
    // TEMPLATE (placeholder `#<param>` signatures, fn local zero),
    // and the consumer substitutes per instantiation and requests
    // the bodies. Method visibility is the pub law — `pub fn` crosses,
    // plain `fn` is module-private; async and generic METHODS cross in
    // no export row (call-site shapes).
    for (dname, d) in ctx.datas.clone() {
        if d.methods.is_empty() {
            continue;
        }
        // the exports' signatures resolve in the TYPE's module (phase 3)
        let saved_mod = ctx.cur_mod.clone();
        ctx.cur_mod = ctx.mod_of(d.node.span(ctx.ast)).to_string();
        // the struct's template substitution: each generic parameter
        // spells its `#<param>` placeholder row, `Self` — for a
        // GENERIC struct — its own `#Self` placeholder (the
        // consumer's receiver instantiation substitutes it; a
        // plain struct's `Self` is the struct's own row, which
        // resolves through the carried block). `resolve_sig_ty`
        // binds `Self` at any structural depth.
        let generic = !d.generics.is_empty();
        let self_ph = if generic {
            Some(ctx.param_placeholder(sym::SELF_TY))
        } else {
            None
        };
        let env: Vec<(IdentId, TypeId)> = d
            .generics
            .iter()
            .map(|&p| (p, ctx.param_placeholder(p)))
            .collect();
        let mut methods = Vec::new();
        for (mname, mnode) in &d.methods {
            let md = mnode.get(ctx.ast);
            let exported = md.vis() == Some(rut_ast::Vis::Pub);
            // GENERIC methods cross too: the row carries the method's
            // own generic parameters, the call site substitutes, and
            // the bodies ride the request machinery
            if !exported || md.is_async() {
                continue;
            }
            let method_generic = !md.generics.is_empty();
            // a generic method's signature resolves under ITS OWN
            // placeholder env layered on the struct's (the struct env for
            // the receiver's `Self`, the method env for its parameters)
            let mut menv = env.clone();
            menv.extend(md.generics.iter().map(|&p| (p, ctx.param_placeholder(p))));
            let self_ty = self_ph.unwrap_or(d.ty);
            // the FULL signature — the receiver IS params[0] (the
            // one-signature law): spelled as the struct's self row (the
            // struct's own row for a plain struct, the `#Self`
            // placeholder for a generic — the same spelling `Self`
            // resolves to everywhere else in the row)
            let mut params = Vec::new();
            for &p in md.params.iter() {
                match p {
                    rut_ast::ParamRef::SelfParam(_) => params.push(self_ty),
                    rut_ast::ParamRef::Param(ph) => match ph.get(ctx.ast).ty {
                        Some(t) => params.push(ctx.resolve_sig_ty(t, &menv, Some(self_ty))),
                        None => params.push(TY_I32),
                    },
                    _ => params.push(TY_I32),
                }
            }
            let ret = md
                .ret
                .map(|r| ctx.resolve_sig_ty(r, &menv, Some(self_ty)))
                .unwrap_or(TY_NIL);
            // a plain non-generic method's fn id: the eager struct-method
            // roots compiled it; a generic struct's or generic method's
            // body is per instantiation — zero, the request machinery
            // carries it
            let local = if generic || method_generic {
                0
            } else {
                ctx.inst_map
                    .get(&Inst {
                        key: FnKey::Method {
                            data: dname,
                            name: *mname,
                        },
                        subst: vec![],
                        iface_origins: vec![],
                    })
                    .copied()
                    .unwrap_or(0)
            };
            methods.push(rut_ir::program::ExportedMethod {
                name: *mname,
                params,
                ret,
                local,
                // the designated-slot marker crosses with the exports (the
                // consumer's disposal path reads it): the checker
                // validated the closed set at collect
                marker: marker_code(md.marker()),
                generics: if method_generic {
                    md.generics.clone()
                } else {
                    vec![]
                },
            });
        }
        if methods.is_empty() {
            continue;
        }
        exports.inherents.push(rut_ir::program::ExportedInherent {
            target: d.ty,
            methods,
        });
        ctx.cur_mod = saved_mod;
    }
    // exported GENERIC fns (the linkable-structs phase): names +
    // placeholder signatures — the bodies exist per argument list, so
    // nothing compiles here; the consumer mints the mirror
    // instantiation and requests the body from this pkg. A module's
    // generic rides MOD-QUALIFIED like every module fn.
    for (name, node) in ctx.fn_nodes.clone() {
        let is_pub = ctx.exports.iter().any(|(n, _)| *n == name);
        if !is_pub {
            continue;
        }
        let fd = node.get(ctx.ast);
        // a host row crosses through its own export row (the host lay
        // above) — never this lane
        if matches!(fd.linkage(), rut_ast::Linkage::Host) {
            continue;
        }
        if fd.generics.is_empty() || fd.is_async() {
            continue;
        }
        // the placeholder signature resolves in the fn's module (phase 3)
        let saved_mod = ctx.cur_mod.clone();
        ctx.cur_mod = ctx.mod_of(node.span(ctx.ast)).to_string();
        let mod_path = ctx.cur_mod.clone();
        // the placeholder substitution: each generic parameter spells
        // its `#<param>` row (interned BEFORE the type snapshot below
        // carries it)
        let env: Vec<(IdentId, TypeId)> = fd
            .generics
            .iter()
            .map(|&p| (p, ctx.param_placeholder(p)))
            .collect();
        let args: Vec<TypeId> = fd
            .params
            .iter()
            .map(|&p| match p {
                rut_ast::ParamRef::Param(ph) => match ph.get(ctx.ast).ty {
                    Some(t) => ctx.resolve_sig_ty(t, &env, None),
                    None => TY_I32,
                },
                _ => TY_I32,
            })
            .collect();
        let ret = fd
            .ret
            .map(|r| ctx.resolve_sig_ty(r, &env, None))
            .unwrap_or(TY_NIL);
        let row_name = if mod_path.is_empty() {
            name
        } else {
            ctx.intern(&format!(
                "{}::{}",
                mod_path.replace('/', "::"),
                ctx.name(name)
            ))
        };
        exports
            .fn_generics
            .push(rut_ir::program::ExportedGenericFn {
                name: row_name,
                params: fd.generics.clone(),
                args,
                ret,
                owner: None,
                // the fns lay's twin: the gated origin, laid by the
                // declaring side
                gated_origin: ctx.gated_origin(&mod_path),
            });
        ctx.cur_mod = saved_mod;
    }

    // the GENERIC ifaces' declaration descriptors: the placeholder
    // instantiation of each (`IntoFlow<#E>`-shaped) — minted BEFORE the
    // type snapshot below so the descriptor's structural rows (`Flow<#E>`,
    // the fn-typed field spellings) ride the carried block. The trait
    // rows read these ids.
    let mut generic_trait_rows: Vec<(IdentId, u32, usize)> = Vec::new();
    {
        let decls: Vec<(IdentId, u32, Vec<IdentId>, rut_ast::ItemRef)> = ctx
            .iface_decls
            .iter()
            .map(|(n, i)| (*n, i.id, i.generics.clone(), i.node))
            .collect();
        for (name, id, generics, inode) in decls {
            if id != u32::MAX {
                continue;
            }
            // the trait's signatures resolve in ITS module (phase 3)
            let saved_mod = ctx.cur_mod.clone();
            ctx.cur_mod = ctx.mod_of(inode.span(ctx.ast)).to_string();
            let ph_args: Vec<TypeId> = generics.iter().map(|&g| ctx.param_placeholder(g)).collect();
            let ph_id = ctx.mk_iface_inst(name, ph_args);
            ctx.cur_mod = saved_mod;
            generic_trait_rows.push((name, ph_id, generics.len()));
        }
    }

    // the carried types: every mounted non-boot block, rows verbatim
    // (so `(scope, local)` ids and field layouts resolve in a using
    // module) + the exported names. The inherent rows above ran FIRST:
    // its template signature rows (`#<param>`, `#Self`, their structural
    // spellings) are interned before this snapshot carries them. Used
    // blocks ride in scope order, the unit's OWN block closes the list
    // — the consumer reads the own scope off the last row.
    {
        let mut blocks: Vec<(rut_ir::ScopeId, Vec<rut_ir::types::RutType>)> = ctx
            .types
            .blocks
            .iter()
            .enumerate()
            .filter(|&(s, _)| s != rut_ir::BOOT_SCOPE as usize && s != scope as usize)
            .filter_map(|(s, b)| b.as_ref().map(|b| (s as rut_ir::ScopeId, b.rows.clone())))
            .collect();
        // the unit's OWN block closes the list — `own_scope` reads it
        // back as the last row, which stays unambiguous even when blocks
        // are empty (a pkg with no own types ties the list at the used
        // blocks)
        if let Some(own) = ctx
            .types
            .blocks
            .get(scope as usize)
            .and_then(|b| b.as_ref())
        {
            blocks.push((scope, own.rows.clone()));
        }
        exports.type_blocks = blocks;
        // the type block's interface-object references: each carried
        // `[interface] ..` row names an interface-table index the consumer's
        // `use_types` remaps through the interface map. EVERY referenced
        // id must ride — the per-argument-list INST DESCRIPTORS of
        // generic ifaces AND bare base declarations alike: a carried row
        // crosses with ids in THIS unit's private numbering (this unit's
        // own `use_types` already remapped the original exporter's ids
        // into it), so a referenced id the exports do not re-declare
        // lands in the consumer unmapped — a stale index that names
        // whatever interface sits at that position in the consumer's
        // table, silently mistyping every signature that mentions it.
        // (Re-declared base rows are safe at link: the global iface
        // table dedups by name and only checks member agreement.)
        let mut inst_traits: Vec<u32> = Vec::new();
        for d in exports.type_blocks.iter().flat_map(|(_, rows)| rows) {
            if let rut_ir::types::TyKind::IfaceObj { iface_id } = d.kind {
                if iface_id == u32::MAX || inst_traits.contains(&iface_id) {
                    continue;
                }
                if ctx.ifaces.get(iface_id as usize).is_none() {
                    continue;
                }
                // this unit's OWN declarations export through the decl
                // lane below (with their true generics count) —
                // re-exporting them here would double-declare the local
                // and the two registrations would split the consumer's
                // identity for one interface
                if ctx.iface_decls.iter().any(|(_, info)| info.id == iface_id) {
                    continue;
                }
                inst_traits.push(iface_id);
            }
        }
        for tid in inst_traits {
            let Some(row) = ctx.ifaces.get(tid as usize) else {
                continue;
            };
            if exports.ifaces.iter().any(|t| t.local == tid) {
                continue;
            }
            // a re-declared BARE base row carries the base's true
            // generics count (the distinct `#`-leaves across its
            // placeholder signatures — the crossing template law): a
            // consumer that binds THIS row (the declaring record not
            // yet seen, or never — the transitive shape) type-checks
            // `Base<args>` spellings against it. Inst descriptors keep
            // the historical 0 (they never bind a name).
            let bare = !ctx.interner.name(row.name).contains('<');
            let generics = if bare {
                ctx.carried_trait_leaves(row).len()
            } else {
                0
            };
            exports.ifaces.push(rut_ir::program::ExportedIface {
                local: tid,
                name: row.name,
                generics,
                methods: row.methods.clone(),
            });
        }
        for (name, d) in &ctx.datas {
            exports.type_exports.push(rut_ir::program::ExportedType {
                name: *name,
                local: d.ty.local_id(),
                is_generic: !d.generics.is_empty(),
                params: if d.generics.is_empty() {
                    Vec::new()
                } else {
                    d.generics.clone()
                },
                scope: None,
                owner: None,
                impls: d.impls_cross.clone(),
                // the gated origin, laid by the declaring side (the
                // struct's own module)
                gated_origin: ctx.gated_origin(ctx.mod_of(d.node.span(ctx.ast))),
                linkage: ir_linkage(d.linkage),
            });
        }
        for (name, e) in &ctx.enums {
            exports.type_exports.push(rut_ir::program::ExportedType {
                name: *name,
                local: e.ty.local_id(),
                is_generic: false,
                params: Vec::new(),
                scope: None,
                owner: None,
                impls: Vec::new(),
                // the struct lay's twin (the enum's own module)
                gated_origin: ctx.gated_origin(ctx.mod_of(e.node.span(ctx.ast))),
                linkage: rut_ir::program::Linkage::Plain,
            });
        }
        // type aliases: a single-target alias adds a row keyed
        // by the TARGET's id — importers need zero changes, cross-module
        // transparency by construction; `is_generic` false
        // (aliases are non-generic). Union aliases stay module-local.
        // A boot target (`pub type Meters = i64;`) keeps the shared boot
        // scope — its id needs no rebase.
        for (name, ty) in ctx.alias_exports() {
            let scope = ty.scope_id();
            let mod_path = ctx
                .aliases
                .iter()
                .find(|a| a.name == name)
                .map(|a| ctx.mod_of(a.node.span(ctx.ast)).to_string())
                .unwrap_or_default();
            exports.type_exports.push(rut_ir::program::ExportedType {
                name,
                local: ty.local_id(),
                is_generic: false,
                params: Vec::new(),
                scope: (scope == rut_ir::BOOT_SCOPE).then_some(scope),
                owner: None,
                impls: Vec::new(),
                // the struct lay's twin (the alias decl's own module)
                gated_origin: ctx.gated_origin(&mod_path),
                linkage: rut_ir::program::Linkage::Plain,
            });
        }
        // the iface rows: declared ifaces with their
        // resolved signatures, keyed by the exporter's interface-table
        // index (`local`) — the key the carried `[interface] ..` descriptors
        // reference. Generic ifaces instantiate per argument list where
        // they are declared (their methods are per-inst, so the base
        // row carries none) but the DECLARATION itself crosses: a
        // consumer binds the trait's parameterized impls (`impl
        // Readable<T> for Source<T>`) through it.
        let trait_decls_snapshot: Vec<(IdentId, u32, Vec<IdentId>)> = ctx
            .iface_decls
            .iter()
            .map(|(n, i)| (*n, i.id, i.generics.clone()))
            .collect();
        for (name, id, generics) in &trait_decls_snapshot {
            if *id == u32::MAX {
                // a GENERIC trait's declaration row: the placeholder
                // instantiation's descriptor is the row that crosses —
                // `local` names a real trait-table entry (the reader
                // validates it) whose method signatures spell the
                // trait's `#<param>` placeholder leaves, so the consumer
                // binds the shape its dispatch and mirror requests need.
                // The name stays the clean trait name — the consumer's
                // use-gate binding, not a nameless inst-descriptor row.
                // (The mint itself ran BEFORE the type snapshot — the
                // `generic_trait_rows` pass above.)
                let Some(&(_, ph_id, generics_len)) =
                    generic_trait_rows.iter().find(|(n, _, _)| n == name)
                else {
                    continue;
                };
                exports.ifaces.push(rut_ir::program::ExportedIface {
                    local: ph_id,
                    name: *name,
                    generics: generics_len,
                    methods: ctx.ifaces[ph_id as usize].methods.clone(),
                });
                continue;
            }
            if *id as usize >= ctx.ifaces.len() {
                continue;
            }
            exports.ifaces.push(rut_ir::program::ExportedIface {
                local: *id,
                name: *name,
                generics: generics.len(),
                methods: ctx.ifaces[*id as usize].methods.clone(),
            });
        }
    }
    // the seed half attaches only AFTER the exports snapshot: the
    // exports' template rows must intern at the exact locals the
    // un-seeded compile gave them, or every export id an
    // earlier-compiled consumer already bound goes stale (the seeded
    // bodies' fresh structural rows would otherwise land between).
    // ONE run per scope across ALL groups: two requesters' rows share
    // a scope (the structs of a common dependency), and a second mount
    // would strand the first group's ids. Each group's
    // rows re-intern through ITS OWN interner first; identical texts
    // converge onto one ident here, so equal keys dedup safely.
    {
        let mut merged: std::collections::BTreeMap<(rut_ir::ScopeId, u32), rut_ir::types::RutType> =
            std::collections::BTreeMap::new();
        for group in seeds.groups {
            for ((s, l), row) in ctx.stage_seed_rows(group.rows.clone(), group.names) {
                merged.entry((s, l)).or_insert(row);
            }
        }
        let pad = rut_ir::types::RutType {
            name: rut_ir::sym::NIL,
            kind: rut_ir::types::TyKind::Nil,
        };
        // one PADDED row vector per scope: the row for local L lands at
        // index L, so the requester's packed id `(s, L)` reads its row
        // exactly (the two sides spell every argument the same way —
        // the owner anchor's whole point). Absent locals ride Nil
        // shells. `use_seed_rows` mounts each vector as that scope's
        // seed block — every old id resolves while intern's dedup
        // skips the rows (a recompile request's staged rows are the
        // requester's, and the link claim unifies the pair).
        let mut blocks: Vec<(rut_ir::ScopeId, Vec<rut_ir::types::RutType>)> = Vec::new();
        let mut iter = merged.iter().peekable();
        while let Some((&(s, lo), _)) = iter.peek() {
            let s: rut_ir::ScopeId = s;
            let mut rows: Vec<rut_ir::types::RutType> = (0..lo).map(|_| pad.clone()).collect();
            let mut off = lo;
            loop {
                match iter.peek() {
                    Some(&(&(s2, l2), row)) if s2 == s => {
                        // pad any gap inside the scope's local space,
                        // then take the row at its local
                        while off < l2 {
                            rows.push(pad.clone());
                            off += 1;
                        }
                        rows.push(row.clone());
                        off += 1;
                        iter.next();
                    }
                    _ => break,
                }
            }
            blocks.push((s, rows));
        }
        ctx.use_staged_seed_rows(blocks);
        for group in seeds.groups {
            for ((_, _), row) in &group.rows {
                let text = group.names.name(row.name).to_string();
                ctx.carried_names
                    .entry(text)
                    .or_insert_with(|| group.requester.clone());
            }
            for (ty_text, iface_text) in &group.impls {
                let iface_id = ctx
                    .ifaces
                    .iter()
                    .position(|d| ctx.name(d.name) == *iface_text)
                    .map(|i| i as u32)
                    .or_else(|| {
                        ctx.interner
                            .lookup(iface_text)
                            .and_then(|id| ctx.extern_iface_decls.get(&id).map(|e| e.id))
                    });
                if let Some(id) = iface_id {
                    let row = ctx.carried_impls.entry(ty_text.clone()).or_default();
                    if !row.contains(&id) {
                        row.push(id);
                    }
                }
            }
        }
        for group in seeds.groups {
            ctx.seeded_insts.extend(group.insts.iter().cloned());
            ctx.seeded_fns.extend(group.fns.iter().cloned());
        }
    }
    let mut seeded_bodies: Vec<Inst> = Vec::new();
    // the graph-seeded instantiations (the owner side of consumer
    // requests): materialize each AFTER the roots (see the reseed note
    // in the fn-seed half) — the owner's unit carries the row, and the
    // requested method bodies queue after the drain

    for (decl, args, methods) in std::mem::take(&mut ctx.seeded_insts) {
        let Some(dname) = ctx.lookup_name(&decl) else {
            ctx.err(
                rut_ast::lexer::span::Span::new(0, 0),
                format!("seeded instantiation `{decl}<..>` — no such type here"),
            );
            continue;
        };
        let d = ctx.find_data(dname).cloned();
        // a generic struct's instantiation carries ONLY the struct's own
        // arguments — a generic method's ride the request tail (below)
        let struct_arity = d.as_ref().map_or(0, |d| d.generics.len());
        ctx.mk_data_inst(
            dname,
            args[..struct_arity.min(args.len())].to_vec(),
            rut_ast::lexer::span::Span::new(0, 0),
        );
        if let Some(d) = d {
            // a generic CLASS's bodies substitute the struct parameters
            // (a generic METHOD's own parameters ride the request's
            // tail — the caller's full substitution flattened: struct
            // parameters first, the method's appended in declaration
            // order — `Flow<i32>.map<R>` crosses `[i32, i32]`);
            // a PLAIN struct's seeded method (`MutCtx::set<A, R>`) reads
            // the args as the METHOD's own parameters, in declaration
            // order
            let plain_method_env = |ctx: &Ctx,
                                    mname: rut_ir::IdentId|
             -> Vec<(rut_ir::IdentId, rut_ir::types::TypeId)> {
                d.methods
                    .iter()
                    .find(|(n, _)| *n == mname)
                    .map(|(_, node)| node.get(ctx.ast).generics.clone())
                    .unwrap_or_default()
                    .into_iter()
                    .zip(args.iter().cloned())
                    .collect()
            };
            if !d.generics.is_empty() {
                let env: Vec<(rut_ir::IdentId, rut_ir::types::TypeId)> = d
                    .generics
                    .iter()
                    .cloned()
                    .zip(args.iter().cloned())
                    .collect();
                for m in &methods {
                    let Some(mname) = ctx.lookup_name(m) else {
                        continue;
                    };
                    let mgen = d
                        .methods
                        .iter()
                        .find(|(n, _)| *n == mname)
                        .map(|(_, node)| node.get(ctx.ast).generics.clone())
                        .unwrap_or_default();
                    let mut full = env.clone();
                    for (g, t) in mgen.iter().zip(args[struct_arity.min(args.len())..].iter()) {
                        if !full.iter().any(|(n, _)| n == g) {
                            full.push((*g, *t));
                        }
                    }
                    seeded_bodies.push(Inst {
                        key: FnKey::Method {
                            data: dname,
                            name: mname,
                        },
                        subst: full,
                        iface_origins: vec![],
                    });
                }
            } else {
                for m in &methods {
                    let Some(mname) = ctx.lookup_name(m) else {
                        continue;
                    };
                    seeded_bodies.push(Inst {
                        key: FnKey::Method {
                            data: dname,
                            name: mname,
                        },
                        subst: plain_method_env(&ctx, mname),
                        iface_origins: vec![],
                    });
                }
            }
        }
    }
    // the seed half's NESTED struct instantiations: the consumer's rows
    // (`Vec<Vec<i64>>` and its element `Vec<i64>`) ride the seed block,
    // and the group impl bodies recurse into the element's own impls —
    // the dispatch reads `inst_data`, which only `mk_data_inst` fills.
    // Register every seed row that parses as `Base<..>` with a bound
    // used generic; the args resolve to the closure's own rows (or the
    // boot rows for primitives).
    {
        // the scan registers BOTH used-generic and LOCAL-generic bases: an
        // owner's own struct arrives as a carried row (the requester's
        // spelling), and the reseed drain's mk_data_inst must dedup onto
        // it (the type_inst cache) — or the admit re-derives a second row
        // and checks the members against the wrong id
        fn split_top_commas(s: &str) -> Vec<String> {
            let mut out = Vec::new();
            let mut depth = 0usize;
            let mut cur = String::new();
            for ch in s.chars() {
                match ch {
                    '<' => {
                        depth += 1;
                        cur.push(ch);
                    }
                    '>' => {
                        depth = depth.saturating_sub(1);
                        cur.push(ch);
                    }
                    ',' if depth == 0 => {
                        out.push(cur.trim().to_string());
                        cur = String::new();
                    }
                    _ => cur.push(ch),
                }
            }
            if !cur.trim().is_empty() {
                out.push(cur.trim().to_string());
            }
            out
        }
        // pass 1: the name -> id map over the whole table (the closure
        // copies and the boot rows answer)
        // FIRST row wins: the boot optionals' shell rows reuse their
        // element's name (`?bytes` is a row named "bytes"), and a seed
        // row's argument text must resolve to the primitive, never the
        // shell answer lane spelled over it. Only the two ranges whose
        // ids are well-defined here — boot and the seed blocks — feed
        // the map; the scan's candidates and their arguments live there.
        let mut by_name: std::collections::HashMap<String, TypeId> =
            std::collections::HashMap::new();
        for (s, block) in ctx.types.blocks.iter().enumerate() {
            let Some(b) = block else { continue };
            let seeded = b.seed;
            if s != rut_ir::BOOT_SCOPE as usize && !seeded {
                continue;
            }
            for (l, t) in b.rows.iter().enumerate() {
                by_name
                    .entry(ctx.interner.name(t.name).to_string())
                    .or_insert(TypeId::pack(s as rut_ir::ScopeId, l as u32));
            }
        }
        // pass 2: register the seed rows' instantiations (their NAME
        // texts are the keys; the rows themselves ride the blocks)
        let rows2: Vec<((rut_ir::ScopeId, u32), String)> = ctx
            .types
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(s, b)| {
                let b = b.as_ref()?;
                b.seed.then(|| {
                    (
                        s as rut_ir::ScopeId,
                        b.rows
                            .iter()
                            .map(|t| ctx.interner.name(t.name).to_string())
                            .enumerate()
                            .collect::<Vec<_>>(),
                    )
                })
            })
            .flat_map(|(s, rows)| rows.into_iter().map(move |(l, text)| ((s, l as u32), text)))
            .collect();
        for ((seed_scope, seed_local), text) in rows2.iter() {
            let Some((base_text, rest)) = text.split_once('<') else {
                continue;
            };
            let Some(args_text) = rest.strip_suffix('>') else {
                continue;
            };
            let base_id = ctx.intern(base_text);
            let param_len = match ctx.extern_generics.get(&base_id) {
                Some(g) => g.params.len(),
                // a local generic struct: the arity reads off its decl
                None => match ctx.find_data(base_id) {
                    Some(d) if !d.generics.is_empty() => d.generics.len(),
                    _ => continue,
                },
            };
            let arg_texts = split_top_commas(args_text);
            if arg_texts.len() != param_len {
                continue;
            }
            let mut args: Vec<TypeId> = Vec::new();
            let mut ok = true;
            for a in &arg_texts {
                match by_name.get(a) {
                    Some(t) => args.push(*t),
                    None => {
                        let aid = ctx.intern(a);
                        match ctx.types.id_of_name(aid) {
                            Some(t) => args.push(t),
                            None => {
                                ok = false;
                                break;
                            }
                        }
                    }
                }
            }
            if !ok {
                continue;
            }
            let row_id = TypeId::pack(*seed_scope, *seed_local);
            ctx.inst_data
                .entry(row_id)
                .or_insert((base_id, args.clone()));
            // the drain's mk_data_inst must dedup onto THIS row: seed the
            // type_inst cache with the carried id (a local base's carried
            // instantiation otherwise mints a second row and the admit
            // checks the members against the wrong id)
            ctx.type_inst.entry((base_id, args)).or_insert(row_id);
        }
    }

    for (name, args) in std::mem::take(&mut ctx.seeded_fns) {
        let Some(fname) = ctx.lookup_name(&name) else {
            ctx.err(
                rut_ast::lexer::span::Span::new(0, 0),
                format!("seeded instantiation of fn `{name}` — no such fn here"),
            );
            continue;
        };
        let Some(node) = ctx
            .fn_nodes
            .iter()
            .find(|(n, _)| *n == fname)
            .map(|(_, n)| *n)
        else {
            continue;
        };
        let generics = node.get(ctx.ast).generics.clone();
        if generics.len() != args.len() {
            continue;
        }
        let subst: Vec<(rut_ir::IdentId, rut_ir::types::TypeId)> =
            generics.iter().cloned().zip(args.iter().cloned()).collect();
        seeded_bodies.push(Inst {
            key: FnKey::Free(fname),
            subst,
            iface_origins: vec![],
        });
    }
    // the dead-code-checking roots: every PRIVATE non-generic
    // free fn and every private concrete struct method compiles too
    // — the fused typecheck+codegen walk must see real source whether or
    // not anything calls it (a bogus body in dead code is a real
    // diagnostic, and rut-lsp rides this lane). They run HERE, after the
    // exports snapshot + seed attach + the seed scans: their bodies mint
    // type rows, and a row minted before the snapshot would shift every
    // later local and stale the ids a consumer already bound — the
    // exports must keep byte-matching this compile). Appended tail ids
    // ride no export row; `ensure_inst`
    // dedups, so a private fn an earlier root's call site already
    // reached compiles exactly once.
    //
    // A body is call-site-shaped only when its Inst key NEEDS a call
    // site: a generic substitution, or a trait-object parameter's
    // `iface_origins`. A private FREE fn with box params stays
    // call-site-shaped: the call mints its Inst with one concrete origin
    // per box param (the specialization law — the origins ride the KEY),
    // so an origin-less eager root would be a SECOND instantiation whose
    // boxed lanes refuse (the origin law). Its body checks at its call
    // sites, where the origins are known. Methods need no such gate —
    // their Inst keys never carry origins — and a generic body stays
    // call-site-shaped everywhere (no substitution roots it). `async`
    // is neither a substitution nor an origin: a non-generic free fn is
    // a compile root whatever its modifiers, so a dead async body
    // checks right here, exactly like a sync one. An async METHOD
    // roots the same way — for the refusal only: its compile refuses
    // at the landing (`async methods are not woven in this build`).
    {
        let mut late_roots: Vec<Inst> = Vec::new();
        for (name, node) in ctx.fn_nodes.clone() {
            let is_pub = ctx.exports.iter().any(|(n, _)| *n == name);
            if is_pub {
                continue;
            }
            let fd = node.get(ctx.ast);
            // a host row's thunk is the unit lay's `HostThunk` inst —
            // the row never roots as a body (there is no body)
            if matches!(fd.linkage(), rut_ast::Linkage::Host) {
                continue;
            }
            if !fd.generics.is_empty() {
                continue;
            }
            // the signature resolves in the fn's module (phase 3)
            let saved_mod = ctx.cur_mod.clone();
            ctx.cur_mod = ctx.mod_of(node.span(ctx.ast)).to_string();
            let boxed = fd.params.iter().any(|&p| match p {
                rut_ast::ParamRef::Param(ph) => match ph.get(ctx.ast).ty {
                    Some(t) => {
                        let ty = ctx.resolve_sig_ty(t, &[], None);
                        matches!(ctx.types.kind(ty), TyKind::IfaceObj { .. })
                    }
                    None => false,
                },
                _ => false,
            });
            ctx.cur_mod = saved_mod;
            if boxed {
                continue;
            }
            late_roots.push(Inst {
                key: FnKey::Free(name),
                subst: vec![],
                iface_origins: vec![],
            });
        }
        for (dname, d) in ctx.datas.clone() {
            if !d.generics.is_empty() {
                continue;
            }
            for (mname, mnode) in &d.methods {
                let md = mnode.get(ctx.ast);
                let exported = md.vis() == Some(rut_ast::Vis::Pub);
                if exported || !md.generics.is_empty() {
                    continue;
                }
                late_roots.push(Inst {
                    key: FnKey::Method {
                        data: dname,
                        name: *mname,
                    },
                    subst: vec![],
                    iface_origins: vec![],
                });
            }
        }
        for root in late_roots {
            if ctx.compile_queue(root).is_err() {
                diags.append(&mut ctx.diags);
                return fail(diags);
            }
        }
    }
    for inst in seeded_bodies {
        ctx.ensure_inst(inst);
    }
    diags.append(&mut ctx.diags);
    if ctx.drain_queue().is_err() || !ctx.diags.is_empty() {
        diags.append(&mut ctx.diags);
        return fail(diags);
    }
    // the trait-method slot table enumerates the FINAL trait table —
    // after the second drain: the seeded bodies mint trait
    // instantiations (a `Readable<T>` dispatch inside a seeded `get`),
    // and a table snapshotted before them truncates their slots.
    // vtable pass 2: the settled rows — every fill body compiled by the
    // drain above now answers in `inst_map`, so the shipped rows carry
    // the seeded instantiations' dispatch entries too. The link re-lays
    // both tables through the merged trait table.
    let vtables = match ctx.build_vtables() {
        Ok(v) if ctx.diags.is_empty() => v,
        Err(()) | Ok(_) => {
            diags.append(&mut ctx.diags);
            return fail(diags);
        }
    };
    let mut iface_slots = Vec::new();
    for (i, t) in ctx.ifaces.iter().enumerate() {
        for m in 0..t.methods.len() {
            iface_slots.push((i as u32, m as u32));
        }
    }
    // ---- the closed-union export enumeration ----
    //
    // An exported generic fn whose EVERY parameter carries a closed
    // union bound has finitely many instantiations: the pack compiles
    // each member HERE (concrete substitution — the bodies are
    // ordinary fns, below the template window) and the delivery law's
    // FIRST lane answers every consumer request from the pack-time
    // ledger. No template row, no placeholder compile — which is the
    // point: a closed-union body may branch on the member
    // (`is_same_type<T, f32>()`, the per-width dispatch), and a fold
    // baked into
    // a placeholder template would lie for all but one width. The union
    // bound's admission at every call site keeps the request set
    // inside the enumeration, so a ledger miss for these names is
    // impossible in a sound bundle (an out-of-union request is the
    // loud refusal).
    let mut enumerated: std::collections::HashSet<IdentId> = std::collections::HashSet::new();
    if !exports.fn_generics.is_empty() {
        let mut seeds: Vec<crate::check::Inst> = Vec::new();
        for g in &exports.fn_generics {
            let Some((local_name, node)) = resolve_local_fn(&ctx, g.name) else {
                continue;
            };
            let bounds = node.get(ctx.ast).bounds.clone();
            // every parameter must carry a bound whose members are ALL
            // concrete (a trait member admits infinitely many
            // satisfiers — that decl stays on the template lane)
            let mut per_param: Vec<Vec<TypeId>> = Vec::new();
            let mut closed = true;
            for p in &g.params {
                let Some((_, bnode)) = bounds.iter().find(|(b, _)| b == p) else {
                    closed = false;
                    break;
                };
                let Some(members) = ctx.bound_concrete_members(*bnode) else {
                    closed = false;
                    break;
                };
                if members.is_empty() {
                    closed = false;
                    break;
                }
                per_param.push(members);
            }
            if !closed {
                continue;
            }
            // the cartesian product over the members (calc's shape is
            // one union-bound param — the product is its member list)
            let mut combos: Vec<Vec<TypeId>> = vec![Vec::new()];
            for members in &per_param {
                let mut next = Vec::new();
                for combo in &combos {
                    for &m in members {
                        let mut c = combo.clone();
                        c.push(m);
                        next.push(c);
                    }
                }
                combos = next;
            }
            for combo in combos {
                let subst: Vec<(IdentId, TypeId)> = g.params.iter().copied().zip(combo).collect();
                // the seed keys the LOCAL name id — the checker's
                // FnKey::Free resolution walks `fn_nodes` by that id,
                // and a mod-qualified key misses it (the silent
                // empty-body lane: "unknown fn — already diagnosed")
                seeds.push(crate::check::Inst {
                    key: crate::check::FnKey::Free(local_name),
                    subst,
                    iface_origins: vec![],
                });
            }
            enumerated.insert(g.name);
        }
        if !seeds.is_empty() {
            for inst in seeds {
                let _ = ctx.ensure_inst(inst.clone());
            }
            if ctx.drain_queue().is_err() {
                diags.append(&mut ctx.diags);
                return fail(diags);
            }
        }
    }
    // ---- the template pass (v22): generic bodies ride the binary ----
    //
    // Every exported generic decl compiles ONCE here, against its
    // `#<param>` placeholder rows, and the body appends after the
    // module's functions. A consumer-spelled shape the pack-time closure
    // never saw (`decode_json<Todo>`) monomorphizes at LINK from these
    // rows — the delivery law: a generic export serves requests from
    // the pack-time ledger OR its templates, never from source. Nested
    // generic calls inside a template cascade to the callee's own
    // template fid (lazily emitted by the same drain, depth-first over
    // the template graph; a cycle is the compile error it always was),
    // and a bound-member call the placeholder row cannot resolve mints
    // a STUB the wire records. The window's requests are consumed here —
    // the materialization re-derives them from the template bodies.
    let mut templates: Vec<rut_ir::program::TemplateRow> = Vec::new();
    let mut template_stubs: Vec<rut_ir::program::TemplateStub> = Vec::new();
    let mut template_first_fid = ctx.funcs.len() as u32;
    let mut template_end_fid = ctx.funcs.len() as u32;
    if !exports.fn_generics.is_empty()
        || exports
            .inherents
            .iter()
            .any(|ih| ih.methods.iter().any(|m| m.local == 0))
    {
        let pre_requests = ctx.inst_requests.len();
        let pre_fns = ctx.ledger_fns.len();
        let pre_tys = ctx.ledger_types.len();
        ctx.template_first_fid = template_first_fid;
        // the decl list, in exports order: the exported generic fns
        // (the exports' fn_generics order), then the exported generic
        // methods (a generic struct's members, or a generic method on a
        // plain struct — the inherents order)
        enum Decl {
            Free {
                name: IdentId,
                generics: Vec<IdentId>,
                bounds: Vec<IdentId>,
            },
            Method {
                data: IdentId,
                name: IdentId,
                generics: Vec<IdentId>,
                bounds: Vec<IdentId>,
            },
        }
        let mut decls: Vec<Decl> = Vec::new();
        for g in &exports.fn_generics {
            // a closed-union fn rides the ledger (the enumeration
            // above) — no template row, no placeholder compile
            if enumerated.contains(&g.name) {
                continue;
            }
            // The export row spells a module-resident fn MOD-QUALIFIED
            // while the unit's fn table (and every checker-side
            // instantiation key) spells the BARE leaf per module —
            // resolve the row back to its unit-local decl (see
            // [`resolve_local_fn`]) so the template roots key the ids
            // the checker knows and the placeholder bodies actually
            // compile. An unresolved row (doctored exports) keeps the
            // export id: the row emits, but the materialization match
            // refuses it loudly.
            let (local_name, node) = resolve_local_fn(&ctx, g.name)
                .map(|(n, node)| (n, Some(node)))
                .unwrap_or((g.name, None));
            let bounds = node
                .map(|node| {
                    let fd = node.get(ctx.ast);
                    fd.bounds.iter().map(|(g, _)| *g).collect()
                })
                .unwrap_or_default();
            decls.push(Decl::Free {
                name: local_name,
                generics: g.params.clone(),
                bounds,
            });
        }
        for (dname, d) in ctx.datas.clone() {
            for (mname, mnode) in &d.methods {
                let md = mnode.get(ctx.ast);
                if md.vis() != Some(rut_ast::Vis::Pub) || md.is_async() {
                    continue;
                }
                if d.generics.is_empty() && md.generics.is_empty() {
                    continue;
                }
                let mut generics = d.generics.clone();
                generics.extend(md.generics.iter().copied());
                let mut bounds: Vec<IdentId> = d.requires.iter().map(|(g, _)| *g).collect();
                bounds.extend(md.bounds.iter().map(|(g, _)| *g));
                decls.push(Decl::Method {
                    data: dname,
                    name: *mname,
                    generics,
                    bounds,
                });
            }
        }
        // mint the placeholder substitutions and queue every template
        // root — ensure_inst appends in decl order, so the exported
        // rows' fids are in exports order
        let mut roots = Vec::new();
        for decl in &decls {
            let (name, data, generics) = match decl {
                Decl::Free { name, generics, .. } => (*name, None, generics),
                Decl::Method {
                    data,
                    name,
                    generics,
                    ..
                } => (*name, Some(*data), generics),
            };
            let subst: Vec<(IdentId, TypeId)> = generics
                .iter()
                .map(|&p| (p, ctx.param_placeholder(p)))
                .collect();
            let key = match data {
                Some(d) => FnKey::Method { data: d, name },
                None => FnKey::Free(name),
            };
            let inst = Inst {
                key,
                subst,
                iface_origins: vec![],
            };
            let fid = ctx.ensure_inst(inst.clone());
            roots.push((inst, fid));
        }
        let failed = ctx.drain_queue().is_err();
        // the STABILITY law (v22): a template body's repr-carrying ops
        // must be grounded — any op whose type operand mentions a
        // `#<param>` placeholder row bakes the placeholder's own Ref
        // repr; a different byte means emission depended on the
        // concrete T beyond the TypeId operands. The offending window
        // drops (the pack's templates-must-emit gate refuses when
        // bodies were required — the pinned recipe).
        let stable = check_template_stability(&ctx, template_first_fid).is_none();
        if !failed && stable && ctx.diags.is_empty() {
            // the rows: the roots' fids, in decl order; the window's
            // stubs ride the section table
            for (inst, fid) in roots {
                let (name, data) = match inst.key {
                    FnKey::Free(n) => (n, None),
                    FnKey::Method { data, name } => (name, Some(data)),
                    _ => continue,
                };
                let kind = match data {
                    Some(d) => rut_ir::program::TemplateKind::Method { data: d, name },
                    None => rut_ir::program::TemplateKind::Free { name },
                };
                let param_rows: Vec<TypeId> = inst.subst.iter().map(|(_, t)| *t).collect();
                let bounds = match &inst.key {
                    FnKey::Free(n) => decls
                        .iter()
                        .find_map(|d| match d {
                            Decl::Free {
                                name: dn, bounds, ..
                            } if *dn == *n => Some(bounds.clone()),
                            _ => None,
                        })
                        .unwrap_or_default(),
                    FnKey::Method { data: d, name: n } => decls
                        .iter()
                        .find_map(|decl| match decl {
                            Decl::Method {
                                data: dd,
                                name: dn,
                                bounds,
                                ..
                            } if *dd == *d && *dn == *n => Some(bounds.clone()),
                            _ => None,
                        })
                        .unwrap_or_default(),
                    _ => Vec::new(),
                };
                templates.push(rut_ir::program::TemplateRow {
                    kind,
                    param_rows,
                    bounds,
                    fid,
                });
            }
            // the closed-union evidence never rides the wire: the members'
            // LEDGER rows (concrete subst + real bodies, below the template
            // window) are what the pack/mount gates read as proof the
            // open-looking exports are closed (the generic members all served).

            // the window's end: every body + stub the drain appended —
            // link drops the whole range from the merged table (the
            // templates serve the PRE-link owner mount only)
            template_end_fid = ctx.funcs.len() as u32;
            template_stubs = ctx
                .member_stubs
                .iter()
                .map(|(fid, param, member)| rut_ir::program::TemplateStub {
                    fid: *fid,
                    param: *param,
                    member: *member,
                })
                .collect();
        } else {
            // the window could not lower as placeholder-stable bodies:
            // drop it WHOLE (funcs back to the window start, the
            // window's ledger rows with it). The drop is local to this
            // window — an ordinary directory compile is untouched.
            ctx.funcs.truncate(template_first_fid as usize);
            template_end_fid = ctx.funcs.len() as u32;
            ctx.ledger_fns.truncate(pre_fns);
            ctx.ledger_types.truncate(pre_tys);
            templates.clear();
            template_stubs.clear();
            template_first_fid = ctx.funcs.len() as u32;
        }
        ctx.inst_requests.truncate(pre_requests);
        ctx.template_first_fid = u32::MAX;
        ctx.template_params.clear();
        ctx.member_stubs.clear();
    }
    let mut funcs = std::mem::take(&mut ctx.funcs);
    // resolve pc → (line, col) beside the byte-offset span
    // table, HERE while this module's source is in hand (the compiler's
    // lowering carries byte offsets only). 1-based both; parallel to
    // `spans` entry-for-entry, consumed lazily by the StackTrace members.
    // `text` is the NORMALIZED source the spans index (the pair
    // artifact's) — never a caller's raw input.
    let line_starts: Vec<u32> = {
        let mut ls = vec![0u32];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                ls.push(i as u32 + 1);
            }
        }
        ls
    };
    let line_col = |off: u32| -> (u32, u32) {
        let line = line_starts.partition_point(|&s| s <= off);
        if line == 0 {
            return (0, 0);
        }
        let lo = line_starts[line - 1];
        (line as u32, off - lo + 1)
    };
    for f in funcs.iter_mut() {
        f.pos = f.spans.iter().map(|(_, lo)| line_col(*lo)).collect();
    }
    // ---- the package's own `pub use` re-exports ----------------------
    // A module's `pub` decl crosses on the exports MOD-QUALIFIED
    // (`codec::panic`, `stacktrace::StackTrace`). A root `pub use
    // stacktrace::{ StackTrace }` lays the ROOT spelling on the same
    // exports — the name a consumer's `use builtin::{ StackTrace }`
    // binds. The rows are clones of the declaring module's rows, never
    // re-compiled.
    //
    // First, a `pub const` whose initializer folds to an f64 literal
    // is an export const (the export-const law: literals only).
    for (name, ty, init, vis) in ctx.module_consts.clone() {
        if vis != rut_ast::Vis::Pub {
            continue;
        }
        let mod_path = ctx.mod_of(init.span(ctx.ast)).to_string();
        let saved = std::mem::replace(&mut ctx.cur_mod, mod_path.clone());
        let ty_id = ty
            .map(|t| ctx.resolve_sig_ty(t, &[], None))
            .unwrap_or(TY_F64);
        ctx.cur_mod = saved;
        if ty_id != TY_F64 {
            continue;
        }
        let Some(bits) = crate::host::const_lit_bits(ctx.ast, init) else {
            continue;
        };
        let row_name = row_name_of(&mut ctx, &mod_path, name);
        if exports.consts.iter().any(|c| c.name == row_name) {
            continue;
        }
        exports.consts.push(rut_ir::program::ExportedConst {
            name: row_name,
            ty: TY_F64,
            bits,
        });
    }
    // the own-use re-export rows: one per (importing file, leaf) a
    // `pub use` wrote, keyed by the own-use ledger the graph validated
    let own_reexports: Vec<(String, rut_ir::IdentId, String)> = ctx
        .ast
        .root()
        .items(ctx.ast)
        .iter()
        .filter_map(|it| {
            let rut_ast::ItemRef::Use(uh) = *it else {
                return None;
            };
            let u = uh.get(ctx.ast);
            if u.vis() != rut_ast::Vis::Pub {
                return None;
            }
            let file = ctx.mods.file_of(it.span(ctx.ast).lo).to_string();
            Some(
                u.names
                    .iter()
                    .filter_map(|n| {
                        ctx.own_uses
                            .get(&(file.clone(), n.ident))
                            .map(|target| (file.clone(), n.ident, target.clone()))
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .flatten()
        .collect();
    for (file, leaf, target) in own_reexports {
        let leaf_text = ctx.name(leaf).to_string();
        let want = if target.is_empty() {
            leaf_text.clone()
        } else {
            format!("{}::{leaf_text}", target.replace('/', "::"))
        };
        let new_name = row_name_of(&mut ctx, &file, leaf);
        // fns
        if let Some(row) = exports.funcs.iter().find(|f| ctx.name(f.name) == want) {
            if !exports.funcs.iter().any(|f| f.name == new_name) {
                let mut row = row.clone();
                row.name = new_name;
                exports.funcs.push(row);
            }
        }
        // generic fns
        if let Some(row) = exports
            .fn_generics
            .iter()
            .find(|f| ctx.name(f.name) == want)
        {
            if !exports.fn_generics.iter().any(|f| f.name == new_name) {
                let mut row = row.clone();
                row.name = new_name;
                exports.fn_generics.push(row);
            }
        }
        // consts
        if let Some(row) = exports.consts.iter().find(|c| ctx.name(c.name) == want) {
            if !exports.consts.iter().any(|c| c.name == new_name) {
                let mut row = row.clone();
                row.name = new_name;
                exports.consts.push(row);
            }
        }
        // types (+ their inherent rows)
        if let Some(row) = exports
            .type_exports
            .iter()
            .find(|t| ctx.name(t.name) == want)
            .cloned()
        {
            if !exports.type_exports.iter().any(|t| t.name == new_name) {
                let ty_id = TypeId::pack(row.scope.unwrap_or(scope), row.local);
                let mut row = row;
                row.name = new_name;
                exports.type_exports.push(row);
                for ih in exports
                    .inherents
                    .iter()
                    .filter(|ih| ih.target == ty_id)
                    .cloned()
                    .collect::<Vec<_>>()
                {
                    exports.inherents.push(ih);
                }
            }
        }
    }

    // the program's interner moves out of the Ctx; the exports carry a
    // clone so they stay self-contained when they cross to a using module
    // (the ids they carry stay valid: interning is append-only, so the
    // program's later tail never renumbers an export id)
    let interner = std::mem::take(&mut ctx.interner);
    exports.names = interner.clone();
    // the instantiation ledger, canonical (sorted) order — the wire and
    // the pack must be byte-deterministic for the same source. The sort
    // keys are built ONCE per row (decorate-sort): the old comparator
    // allocated three Strings per comparison, and a real module's
    // ledger runs thousands of them.
    let name_of = |i: rut_ir::IdentId| interner.name(i).to_string();
    let mut ledger_types = std::mem::take(&mut ctx.ledger_types);
    ledger_types.sort_by_cached_key(|a| (name_of(a.owner), name_of(a.decl), a.args.clone()));
    let mut ledger_fns = std::mem::take(&mut ctx.ledger_fns);
    let kind_key = |f: &rut_ir::program::InstFn| -> (String, String, String, bool) {
        match &f.kind {
            rut_ir::program::InstFnKind::Free { name, .. } => {
                ("f".into(), String::new(), name_of(*name), false)
            }
            rut_ir::program::InstFnKind::Method { data, name, .. } => {
                ("m".into(), name_of(*data), name_of(*name), false)
            }
            rut_ir::program::InstFnKind::HostThunk { name } => {
                ("h".into(), String::new(), name_of(*name), false)
            }
        }
    };
    ledger_fns.sort_by_cached_key(|a| (name_of(a.owner), kind_key(a), a.fid));
    let requests = std::mem::take(&mut ctx.inst_requests);
    let mut type_impls = std::mem::take(&mut ctx.type_impls);
    type_impls.sort_unstable_by_key(|&(t, i)| (t, i));
    type_impls.dedup();
    // the registry drain runs while the minted rows are still in hand —
    // `ctx.types` moves into the program below
    let (async_rows, frame_yield_slots) = drain_async_rows(&ctx);
    let program = Program {
        name: module_name.to_string(),
        scope,
        interner,
        exports,
        types: ctx.types,
        ifaces: ctx.ifaces,
        iface_slots,
        type_impls,
        vtables,
        disposal_impls,
        async_rows,
        frame_yield_slots,
        consts: ctx.consts,
        funcs,
        offers,
        inst_types: ledger_types,
        inst_fns: ledger_fns,
        templates,
        template_stubs,
        template_first_fid,
        template_end_fid,
    };
    ProgramOutput {
        diags,
        program: Some(program),
        requests,
    }
}

/// The async-row registry's drain (the registry law): one
/// [`AsyncRow`] per minted weave, recorded while the rows are still in
/// hand — the engine side looks a family up by `(kind, key)` ids and
/// never re-derives a name. Deterministic: the mints drain in a fixed
/// order (sleep first, then select2 by its answer pair, then select_all,
/// then completer — the keyed ones by the packed TypeId bits), so the
/// same source drains the same rows. The row's `fut_ty` is the mint's
/// own recorded `Future<answer>` row (`frame_fut_ty`), read directly —
/// never inverted off `future_elems`: the Future struct's `h` box
/// erases the element, so same-spelling composite rows share one
/// structurally-deduped Future row and an answer-keyed inversion is
/// order-dependent (it drops rows). A frame with no recorded Future
/// row (the surface never fully compiled) drains no row — the
/// engine-side lookup then misses with today's "was not minted"
/// failure shape.
fn drain_async_rows(ctx: &Ctx) -> (Vec<AsyncRow>, Vec<(TypeId, u32)>) {
    // a frame row's checkpoint lane — the mechanical field read
    // `answer_ty_of` performs engine-side, ids never text
    let ckpt_of = |frame_ty: TypeId| -> Option<TypeId> {
        match ctx.types.kind(frame_ty) {
            TyKind::AsyncFrame { fields, .. } => fields.get(af::STATE_FIELD as usize).map(|f| f.ty),
            _ => None,
        }
    };
    let row_of = |kind, key: Vec<TypeId>, frame_ty| -> Option<AsyncRow> {
        let ckpt_ty = ckpt_of(frame_ty)?;
        let fut_ty = ctx.frame_fut_ty.get(&frame_ty).copied()?;
        Some(AsyncRow {
            kind,
            key,
            frame_ty,
            ckpt_ty,
            fut_ty,
        })
    };
    let mut rows = Vec::new();
    if let Some(frame_ty) = ctx.sleep_frame_ty {
        rows.extend(row_of(AsyncKind::Sleep, Vec::new(), frame_ty));
    }
    let mut select2: Vec<_> = ctx.select_minted.iter().collect();
    select2.sort_unstable_by_key(|(&(a, b), _)| (a, b));
    rows.extend(
        select2
            .into_iter()
            .filter_map(|(&(a, b), &frame_ty)| row_of(AsyncKind::Select2, vec![a, b], frame_ty)),
    );
    let mut select_all: Vec<_> = ctx.select_all_minted.iter().collect();
    select_all.sort_unstable_by_key(|(&t, _)| t);
    rows.extend(
        select_all
            .into_iter()
            .filter_map(|(&t, &frame_ty)| row_of(AsyncKind::SelectAll, vec![t], frame_ty)),
    );
    let mut completer: Vec<_> = ctx.completer_minted.iter().collect();
    completer.sort_unstable_by_key(|(&t, _)| t);
    rows.extend(
        completer
            .into_iter()
            .filter_map(|(&t, &frame_ty)| row_of(AsyncKind::Completer, vec![t], frame_ty)),
    );
    // the yield-slot table, drained by the packed bits — a map's keys
    // are unique, so the TypeId dedup holds by construction and the
    // link merge re-applies it first-writer-wins
    let mut slots: Vec<(TypeId, u32)> =
        ctx.frame_yield_slot.iter().map(|(&t, &s)| (t, s)).collect();
    slots.sort_unstable_by_key(|&(t, _)| t);
    slots.dedup_by_key(|(t, _)| *t);
    (rows, slots)
}

/// An export row's module-qualified spelling (`math::sqrt`, the host
/// rows' `net::tls::handshake`): `Some((path segments, member))` when
/// the name carries a `::` separator, `None` for a root row (bare).
/// The one convention the dep-module lane reads — a source pkg's
/// module rows and a host pkg's mod rows spell their path the same
/// way, so the consumer's tree builds off either spelling unchanged.
fn split_qualified(text: &str) -> Option<(Vec<&str>, &str)> {
    let idx = text.rfind("::")?;
    let (path, member) = text.split_at(idx);
    let member = &member["::".len()..];
    if path.is_empty() || member.is_empty() {
        return None;
    }
    let segs = path.split("::").collect::<Vec<&str>>();
    if segs.iter().any(|s| s.is_empty()) {
        return None;
    }
    Some((segs, member))
}

/// The template stability law (v22): a template body's emission must
/// have followed the MECHANICAL rule — every repr-carrying op bakes the
/// repr its (template-side) type operands resolve to. A different byte
/// means emission depended on the concrete T beyond the TypeId
/// operands, and the materialization's rewrite could not repair it.
/// Returns `(fn name, construct)` on the first violation.
fn check_template_stability(ctx: &Ctx, first_fid: u32) -> Option<(String, String)> {
    for fc in ctx.funcs.iter().skip(first_fid as usize) {
        let reg_ty = |r: u16| -> TypeId {
            fc.regs
                .get(r as usize)
                .copied()
                .unwrap_or(rut_ir::types::TY_NIL)
        };
        let field_ty = |t: TypeId, field: u32| -> Option<TypeId> {
            // record cells: the weave's field ops target frame rows the
            // same audit rides
            match ctx.types.kind(t) {
                TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => {
                    fields.get(field as usize).map(|f| f.ty)
                }
                _ => None,
            }
        };
        let arr_elem = |t: TypeId| -> Option<TypeId> {
            match ctx.types.kind(t) {
                TyKind::Array { elem } => Some(*elem),
                _ => None,
            }
        };
        let refuse = |fc: &rut_ir::program::FuncCode, what: &str| -> Option<(String, String)> {
            Some((ctx.name(fc.name).to_string(), what.to_string()))
        };
        for op in &fc.code {
            match op {
                Op::GetF {
                    obj, field, repr, ..
                }
                | Op::SetF {
                    obj, field, repr, ..
                } => {
                    let want = field_ty(reg_ty(*obj), *field).map(|f| ctx.types.repr_of(f));
                    if let Some(w) = want {
                        if w != *repr {
                            return refuse(
                                fc,
                                "a field access whose baked repr is not the field type's",
                            );
                        }
                    }
                }
                Op::ArrNew { ty, repr, .. } => {
                    if let Some(e) = arr_elem(*ty) {
                        if rut_ir::types::arr_elem_repr(&ctx.types, e) != *repr {
                            return refuse(
                                fc,
                                "an array op whose baked repr is not the element type's",
                            );
                        }
                    }
                }
                Op::ArrGet { arr, repr, .. } | Op::ArrSet { arr, repr, .. } => {
                    if let Some(e) = arr_elem(reg_ty(*arr)) {
                        if rut_ir::types::arr_elem_repr(&ctx.types, e) != *repr {
                            return refuse(
                                fc,
                                "an array element op whose baked repr is not the element type's",
                            );
                        }
                    }
                }
                Op::ArrGetF {
                    obj, field, repr, ..
                }
                | Op::ArrSetF {
                    obj, field, repr, ..
                } => {
                    let want = field_ty(reg_ty(*obj), *field)
                        .and_then(arr_elem)
                        .map(|e| rut_ir::types::arr_elem_repr(&ctx.types, e));
                    if let Some(w) = want {
                        if w != *repr {
                            return refuse(
                                fc,
                                "a field-array op whose baked repr is not the element type's",
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }
    None
}
