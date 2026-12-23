//! The instantiation-queue driver — `ensure_inst` reserves a
//! `FuncCode` slot, `drain` hands each instantiation to the body
//! compiler — and the dispatch tables (`build_vtables`,
//! `disposal_impls`). The ledgers they fill live in
//! [`Build`](crate::pkg::build::Build), the emit sink.

use rut_ir::sym;
use rut_ir::types::TypeId;

use crate::graph::Emitter;
use crate::module_tree::ModuleId;
use crate::pkg::body::FnCompiler;
use crate::pkg::build::Build;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::{FnKey, Inst, TcResult, Types};
use rut_ir::Interner;

// ---- monomorphization driver (generic calls enter the
// queue; HIR contains no generic code) ----

pub(crate) fn ensure_inst(
    scope: &PkgScope,
    types: &mut Types,
    build: &mut Build,
    inst: Inst,
) -> u32 {
    let fresh = build.fid_of(&inst).is_none();
    // reserve the slot (and queue the body) — the machine label IS the
    // inst name this site already renders
    let name = inst_name(&inst);
    if fresh && build.declaration_cycle(&inst) {
        build.err(
            scope.files().module_file_span(ModuleId::ROOT),
            format!("generic instantiation cycle: `{name}` instantiates itself"),
        );
        return build.reserve_aside(inst, &name);
    }
    let fid = build.reserve(inst.clone(), &name);
    if fresh {
        if let Some(parent) = build.active_inst() {
            build.record_inst_parent(inst.clone(), parent);
        }
        // the owner-anchored fn ledger: link unifies instantiations
        // sharing a canonical `(owner, decl, args)` key into ONE
        // program-wide copy. Lambdas and async blocks are
        // package-local by construction (their keys name this package's AST
        // nodes) and never referenced across packages — no row.
        ledger_fn_row(scope, ModuleId::ROOT, types, build, &inst, fid);
    }
    fid
}

/// Mint an instantiation's fn id + ledger row WITHOUT queueing a
/// body — the mirror arm of [`ensure_inst`]: a consumer's call into a
/// used generic
/// struct's method binds a mirror fn that has no body here. The
/// ledger row names the declaring package as owner, so LINK
/// redirects the mirror onto the owner's compiled copy (the key
/// canonicalizes the instantiation the same way the owner's own
/// row spells it) and drops the bodyless stub. `m` is the module
/// the mirror is minted in (the per-file binding law's ask).
pub(crate) fn mirror_inst(
    scope: &PkgScope,
    m: ModuleId,
    types: &mut Types,
    build: &mut Build,
    inst: Inst,
) -> u32 {
    if let Some(f) = build.fid_of(&inst) {
        return f;
    }
    let name = inst_name(&inst);
    let fid = build.reserve_aside(inst.clone(), &name);
    ledger_fn_row(scope, m, types, build, &inst, fid);
    fid
}

/// The owner-anchored fn ledger row of one reserved instantiation —
/// `ensure_inst`/`mirror_inst`'s fresh arm. `m` is the module the
/// mint runs in (a foreign generic fn's owner ask is per-file).
fn ledger_fn_row(
    scope: &PkgScope,
    m: ModuleId,
    types: &mut Types,
    build: &mut Build,
    inst: &Inst,
    fid: u32,
) {
    let subst: Vec<TypeId> = inst.subst.iter().map(|(_, t)| *t).collect();
    let origins = inst.iface_origins.clone();
    match &inst.key {
        FnKey::Lambda(_) | FnKey::AsyncBlock(_) => {}
        FnKey::Free(n) => {
            // a mirrored FOREIGN generic fn names its owner: the stub's
            // row must spell the
            // same owner text the real body's row does, or the keys
            // never unify at link. Own fns keep this package's spec.
            let origin = match scope.find_foreign_generic_fn(m, n.id) {
                Some(gf) => gf.owner.clone(),
                None => scope.own_spec().clone(),
            };
            let owner: Box<str> = origin.to_string().into();
            build.ledger_fn(rut_ir::program::InstFn {
                owner,
                kind: rut_ir::program::InstFnKind::Free {
                    name: n.clone(),
                    subst,
                    origins,
                },
                fid,
            });
        }
        FnKey::Method { data, name, .. } => {
            // the carried-type law: a mirror over a carried
            // row names the row's HOME package (set by the mirror site),
            // so link unifies the stub with the real body there
            let owner = match types.take_pending_mirror_owner() {
                Some(o) => o,
                None => scope.owner_of_data(data.id),
            };
            let owner: Box<str> = owner.to_string().into();
            build.ledger_fn(rut_ir::program::InstFn {
                owner,
                kind: rut_ir::program::InstFnKind::Method {
                    data: data.clone(),
                    name: name.clone(),
                    subst,
                    origins,
                },
                fid,
            });
        }
        FnKey::HostThunk(n) => {
            let owner: Box<str> = scope.own_spec().to_string().into();
            build.ledger_fn(rut_ir::program::InstFn {
                owner,
                kind: rut_ir::program::InstFnKind::HostThunk {
                    name: n.text.clone(),
                },
                fid,
            });
        }
    }
}

pub(crate) fn inst_name(inst: &Inst) -> String {
    match &inst.key {
        FnKey::Free(n) => n.text.to_string(),
        FnKey::Method { data, name } => format!("{}${}", data.text, name.text),
        FnKey::Lambda(node) => format!("lambda@{}", node.value.index()),
        FnKey::AsyncBlock(node) => format!("async@{}", node.value.index()),
        FnKey::HostThunk(name) => format!("host@{}", name.text),
    }
}

#[allow(clippy::result_unit_err)] // TcResult's error marks "diag recorded"
pub(crate) fn compile_queue<'a>(
    scope: &PkgScope<'a>,
    names: &mut Interner,
    emit: &mut Emitter<'a>,
    types: &mut Types<'a>,
    build: &mut Build<'a>,
    root: Inst,
) -> TcResult<()> {
    ensure_inst(scope, types, build, root);
    drain(scope, names, emit, types, build)
}

/// Drain the instantiation queue without a root — the library
/// shape's compile entry (a package carries no `main`/`offer fn`/
/// struct-method roots of its own). Every queued body compiles under ITS OWN substitution —
/// the `#<param>` placeholder rows exactly when the substitution
/// spells them (the generic-body check's roots), concrete rows at a
/// real instantiation; the bound-member call paths read the body's
/// env, so a placeholder receiver mints its stub into the sink the
/// drain was handed.
#[allow(clippy::result_unit_err)] // TcResult's error marks "diag recorded"
pub(crate) fn drain<'a>(
    scope: &PkgScope<'a>,
    names: &mut Interner,
    emit: &mut Emitter<'a>,
    types: &mut Types<'a>,
    build: &mut Build<'a>,
) -> TcResult<()> {
    let mut guard = 0;
    let mut failed = false;
    while let Some(inst) = build.next_queued() {
        guard += 1;
        if guard > 100_000 {
            build.err(
                scope.files().module_file_span(ModuleId::ROOT),
                "monomorphization queue exploded (>100k instantiations)",
            );
            return Err(());
        }
        if build.diags().len() > 64 {
            return Err(());
        }
        let fid = build
            .fid_of(&inst)
            .expect("a queued instantiation reserved its slot");
        build.set_active_inst(Some(inst.clone()));
        let done = FnCompiler::compile(scope, names, emit, types, build, &inst, fid);
        build.set_active_inst(None);
        if done.is_err() {
            // a body's diags are already in the Build — keep
            // draining so a LATER body's sites report too (the
            // first failure used to starve every body behind it).
            // Each site prints exactly once and the package still
            // fails: the callers refuse on non-empty diags.
            failed = true;
        }
    }
    if failed {
        return Err(());
    }
    Ok(())
}

/// after all instantiations: materialize the declared itables.
/// Each fill is a (concrete type × interface) pair the type's head
/// DECLARES (the declared-fill law: the walk reads the emitted
/// declaration table, never the boxing sites); the pair's row
/// binds every interface member slot to the concrete type's own
/// inherent member — the member compiles here (with its transitive
/// calls) so every reachable slot carries a real function id. A
/// fill body that cannot compile is a package error — the diag is
/// already in the Build; swallowing it here would ship the
/// reserved empty fn and fail verification instead.
#[allow(clippy::result_unit_err)] // TcResult's error marks "diag recorded"
pub(crate) fn build_vtables<'a>(
    scope: &PkgScope<'a>,
    names: &mut Interner,
    emit: &mut Emitter<'a>,
    types: &mut Types<'a>,
    build: &mut Build<'a>,
) -> TcResult<Vec<Vec<Vec<Option<u32>>>>> {
    // (type, slot, inst) — collected first, compiled after, so
    // queue-driven interning cannot mutate what we walk. Pairs sort
    // on the type id (the packed `(scope, local)` bits — scope
    // order then local order, deterministic emission — the same
    // source always emits the same binary); the dedupe is a no-op
    // by construction (every collection point checks) and keeps
    // the walk honest if that ever drifts.
    let mut fills: Vec<(TypeId, u32, Inst)> = Vec::new();
    let mut pairs: Vec<(TypeId, u32)> = types.type_impls().to_vec();
    #[allow(clippy::unnecessary_sort_by)]
    // the plan's grep gate forbids the key-sorting method spelling here
    pairs.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    pairs.dedup();
    for (concrete, iface_id) in pairs {
        let desc = types.iface(iface_id).clone();
        for (midx, tm) in desc.methods.iter().enumerate() {
            let Some(slot) = types.iface_slot(iface_id, midx as u32) else {
                continue;
            };
            let Some(member) = types.find_inherent_member(scope, concrete, tm.name.id) else {
                // no member surface for this pair in THIS package (a
                // carried/mirror row): the declaring package's fill
                // merges onto the same global row at link
                continue;
            };
            let inst = match member {
                crate::pkg::resolve::MemberSrc::Local { env, data, .. } => Inst {
                    key: FnKey::Method {
                        data,
                        name: tm.name.clone(),
                    },
                    subst: env,
                    iface_origins: vec![],
                },
                crate::pkg::resolve::MemberSrc::Foreign { subst, data, .. } => {
                    // the exporter's compiled fn, mirrored: the stub's
                    // ledger row names the declaring package, link
                    // redirects it onto the owner's copy. The fill
                    // STILL lands (the vtable row binds the slot to
                    // the mirror's fn id) — skipping the push left
                    // every (concrete × iface) pair whose members
                    // live in another module with an EMPTY slot,
                    // and the first dispatch trapped.
                    let inst = Inst {
                        key: FnKey::Method {
                            data,
                            name: tm.name.clone(),
                        },
                        subst,
                        iface_origins: vec![],
                    };
                    mirror_inst(scope, ModuleId::ROOT, types, build, inst.clone());
                    inst
                }
            };
            fills.push((concrete, slot, inst));
        }
    }
    for (_, _, inst) in &fills {
        compile_queue(scope, names, emit, types, build, inst.clone())?;
    }

    let total_slots: usize = types.ifaces().iter().map(|t| t.methods.len()).sum();
    // the shipped rows: scope → type local → slot — every loaded
    // row gets a slot row of Nones (the shape the wire decode
    // rebuilds, so encode → decode round-trips the table exactly)
    let mut vt: Vec<Vec<Vec<Option<u32>>>> = types
        .table()
        .blocks
        .iter()
        .map(|b| vec![vec![None; total_slots]; b.as_ref().map_or(0, |b| b.rows.len())])
        .collect();
    for (ty, slot, inst) in fills {
        if let Some(fid) = build.fid_of(&inst) {
            vt[ty.scope_id() as usize][ty.local_id() as usize][slot as usize] = Some(fid);
        }
    }
    // the async weave's engine-minted fills: the hidden
    // frame's `Future::yield` row and the sleep future's engine-
    // backed row — no AST method nodes, so the walk above can't
    // see them; their (type, slot, fid) fills were recorded at mint.
    // A borrow, never a drain: the rows are idempotent (the same
    // fid rewrites the same slot), and a later pass — the driver
    // builds vtables twice around the fill-body drain — must see
    // them again.
    for (ty, slot, fid) in types.mint_registry().vtable_fills() {
        vt[ty.scope_id() as usize][ty.local_id() as usize][*slot as usize] = Some(*fid);
    }
    Ok(vt)
}

// ---- module consts (load-time expressions only) ----

/// The per-type disposal rows (the cell-death dispatch): entry per
/// type row — `Some(dispose func id)` when the type carries a
/// `[disposal]`-marked member, None otherwise, nested scope → type
/// local (the table's own layout). The engine's release
/// path reads this table at refcount zero; no vtable and no trait
/// lookup — the marker IS the designated slot (v20). The member
/// queues eagerly at its impl (no call site exists); a generic
/// target was refused at collect — no static row.
pub(crate) fn disposal_impls(
    scope: &PkgScope,
    types: &mut Types,
    build: &Build,
) -> Vec<Vec<Option<u32>>> {
    let mut out: Vec<Vec<Option<u32>>> = types
        .table()
        .blocks
        .iter()
        .map(|b| vec![None; b.as_ref().map_or(0, |b| b.rows.len())])
        .collect();
    let disposal = sym::DISPOSAL_MARKER;
    let datas = scope.datas_of().to_vec();
    for (_dname, d) in datas {
        for (n, mnode) in &d.methods {
            if mnode.get(scope.files()).marker().map(|w| w.ident) != Some(disposal) {
                continue;
            }
            let key = Inst {
                key: FnKey::Method {
                    data: d.name.clone(),
                    name: n.clone(),
                },
                subst: vec![],
                iface_origins: vec![],
            };
            if let Some(fid) = build.fid_of(&key) {
                out[d.ty.scope_id() as usize][d.ty.local_id() as usize] = Some(fid);
            }
            break;
        }
    }
    out
}
