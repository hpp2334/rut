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
use crate::pkg::state::{FnKey, Inst, InstKey, TcResult, Types, TypesMark};
use rut_ir::Interner;

// ---- monomorphization driver (generic calls enter the
// queue; HIR contains no generic code) ----

pub(crate) fn ensure_inst(
    scope: &PkgScope,
    _types: &mut Types,
    build: &mut Build,
    inst: Inst,
) -> u32 {
    let fresh = build.fid_of(&inst).is_none();
    // reserve the slot (and queue the body) — the machine label IS the
    // inst name this site already renders
    let name = inst_name(scope, &inst);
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
        // the body index (L4 — the claim is at the mint): one row per
        // `(declaration, arguments, origins)` program-wide, written the
        // moment the body is reserved and read when one is asked for.
        // Lambdas and async blocks are package-local by construction
        // (their keys name this package's AST nodes) and host thunks
        // key by their registration string — none is ever referenced
        // across a package, so none writes a row.
        if let Some(decl) = inst.key.inst_decl() {
            let args: Vec<TypeId> = inst.subst.iter().map(|(_, t)| *t).collect();
            let origins = inst.iface_origins.clone();
            build.index_body(
                InstKey {
                    decl,
                    args,
                    origins,
                },
                fid,
            );
        }
    }
    fid
}

/// An instantiation's machine label, read off the key's own NODE
/// through its package's files — the key names the declaration, so the
/// label is the declaration's own spelling (the span×src join), never
/// a name carried in the key.
pub(crate) fn inst_name(scope: &PkgScope, inst: &Inst) -> String {
    match &inst.key {
        FnKey::Free(at) => scope
            .spelling(at.at.file, at.get(scope.files()).name)
            .to_string(),
        FnKey::Method(at) => {
            let m = scope
                .spelling(at.at.file, at.get(scope.files()).name)
                .to_string();
            let d = scope
                .data_of(at.at)
                .map(|d| d.name.text.to_string())
                .unwrap_or_default();
            format!("{d}${m}")
        }
        FnKey::Lambda(at) => format!("lambda@{}", at.at.value.index()),
        FnKey::AsyncBlock(at) => format!("async@{}", at.at.value.index()),
        FnKey::HostThunk(name) => format!("host@{}", name.text),
    }
}

#[allow(clippy::result_unit_err)] // TcResult's error marks "diag recorded"
pub(crate) fn compile_queue<'a>(
    scope: &PkgScope<'a>,
    names: &mut Interner,
    emit: &mut Emitter<'a>,
    types: &mut Types,
    build: &mut Build<'a, '_>,
    root: Inst,
) -> TcResult<()> {
    ensure_inst(scope, types, build, root);
    drain(scope, names, emit, types, build)
}

/// Drain the instantiation queue without a root — the library
/// shape's compile entry (a package carries no `main`/`offer function`/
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
    types: &mut Types,
    build: &mut Build<'a, '_>,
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

/// One collected vtable fill: the local member's instantiation (its
/// body compiles in this build) or the exporter's fn id, already
/// answered by the graph and mapped into this build's numbering.
enum Fill {
    Own(Inst),
    Mapped(u32),
}

/// after the instantiations: fill the declared itables. Each fill is a
/// (concrete type × interface) pair the type's head DECLARES (the
/// declared-fill law: the fill reads the emitted declaration table,
/// never the boxing sites); the pair's row binds every interface
/// member slot to the concrete type's own inherent member — the member
/// compiles here (with its transitive calls) so every reachable slot
/// carries a real function id. A fill body that cannot compile is a
/// package error — the diag is already in the Build; swallowing it
/// here would ship the reserved empty fn and fail verification instead.
///
/// Only the pairs `type_impls` gained since `mark` fill: the mark is
/// the one the schedule took when the package began (or the emission
/// took when it began — the same fill runs where the pairs are born),
/// so every pair is filled by the compile that declared it, and
/// another package's pairs — already filled by their owner — are never
/// touched. Writes land on `types` (`Types::fill_vtable`); the walk's
/// finish lays the rows onto the Program.
#[allow(clippy::result_unit_err)] // TcResult's error marks "diag recorded"
pub(crate) fn build_vtables<'a>(
    scope: &PkgScope<'a>,
    names: &mut Interner,
    emit: &mut Emitter<'a>,
    types: &mut Types,
    build: &mut Build<'a, '_>,
    mark: &TypesMark,
) -> TcResult<()> {
    // (type, slot, inst) — collected first, compiled after, so
    // queue-driven interning cannot mutate what we walk. Pairs sort
    // on the type id (the row index — deterministic emission — the
    // same source always emits the same binary); the dedupe is a no-op
    // by construction (every collection point checks) and keeps
    // the walk honest if that ever drifts.
    let laid: std::collections::HashSet<(TypeId, u32)> =
        mark.type_impls().iter().copied().collect();
    let mut fills: Vec<(TypeId, u32, Fill)> = Vec::new();
    let mut pairs: Vec<(TypeId, u32)> = types
        .type_impls()
        .iter()
        .copied()
        .filter(|pair| !laid.contains(pair))
        .collect();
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
                // row another package declared): its owner's fill
                // already wrote the same shared row
                continue;
            };
            let fill = match member {
                crate::pkg::resolve::MemberSrc::Local { node, env, .. } => Fill::Own(Inst {
                    key: FnKey::Method(scope.in_pkg(node)),
                    subst: env,
                    iface_origins: vec![],
                }),
                crate::pkg::resolve::MemberSrc::Foreign { subst, data, .. } => {
                    // a plain used struct's member: the exporter's
                    // compiled fn — the bound export row's own fid (the
                    // eager body the owner compiled; Phase 1's finding).
                    // A generic struct's member (its export row's fid is
                    // zero — the body is per instantiation) asks the
                    // graph: the body emits beside its owner, and the
                    // answered fid IS the program's own.
                    let eager = types
                        .find_foreign_method(scope, concrete, tm.name.id)
                        .and_then(|(ih, midx, _)| {
                            scope
                                .foreign_inherents()
                                .get(ih)
                                .and_then(|row| row.methods.get(midx))
                        })
                        .map(|m| m.fid)
                        .filter(|&f| f != 0);
                    let fid = match eager {
                        Some(fid) => fid,
                        None => {
                            let owner = scope
                                .foreign_generics_of()
                                .get(&data.id)
                                .map(|g| g.owner.clone())
                                .unwrap_or_else(|| scope.owner_of_data(data.id));
                            let inst = crate::graph::Instantiation {
                                owner,
                                decl: data.id,
                                args: subst.iter().map(|(_, t)| *t).collect(),
                                methods: vec![tm.name.id],
                                is_fn: false,
                            };
                            emit.emit(names, types, build, &inst)?
                        }
                    };
                    Fill::Mapped(fid)
                }
            };
            fills.push((concrete, slot, fill));
        }
    }
    for (_, _, fill) in &fills {
        if let Fill::Own(inst) = fill {
            compile_queue(scope, names, emit, types, build, inst.clone())?;
        }
    }

    for (ty, slot, fill) in fills {
        let fid = match fill {
            Fill::Own(inst) => build.fid_of(&inst),
            Fill::Mapped(fid) => Some(fid),
        };
        if let Some(fid) = fid {
            types.fill_vtable(ty, slot, fid);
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
    let mint_fills = types.mint_registry().vtable_fills().to_vec();
    for (ty, slot, fid) in mint_fills {
        types.fill_vtable(ty, slot, fid);
    }
    Ok(())
}

// ---- module consts (load-time expressions only) ----

/// The per-type disposal rows (the cell-death dispatch): entry per
/// type row — `Some(dispose func id)` when the type carries a
/// `[disposal]`-marked member, None otherwise. The engine's release
/// path reads this table at refcount zero; no vtable and no trait
/// lookup — the marker IS the designated slot (v20). The member
/// queues eagerly at its impl (no call site exists); a generic
/// target was refused at collect — no static row. Writes land on
/// `types` (`Types::set_disposal`).
pub(crate) fn disposal_impls(scope: &PkgScope, types: &mut Types, build: &Build) {
    let disposal = sym::DISPOSAL_MARKER;
    let datas = scope.datas_of().to_vec();
    for (_dname, d) in datas {
        for (_, mnode) in &d.methods {
            if mnode.get(scope.files()).marker().map(|w| w.ident) != Some(disposal) {
                continue;
            }
            let key = Inst {
                key: FnKey::Method(scope.in_pkg(*mnode)),
                subst: vec![],
                iface_origins: vec![],
            };
            if let Some(fid) = build.fid_of(&key) {
                types.set_disposal(d.ty, fid);
            }
            break;
        }
    }
}
