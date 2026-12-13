//! Link — merge module binaries into one program.
//!
//! At rest every module's `TypeId`s, function ids, trait ids and trait
//! slots are module-local — the `(scope, local)` pairs spell the
//! module's own tables. Linking mounts the modules' type BLOCKS into
//! the merged table first-writer-wins: **a scope number is ONE unit
//! per walk**, so a module's ids ARE the linked program's ids — there
//! is no type rebase and no relocation cursor (the one rewrite is the
//! instantiation-mirror claim, pair → pair, below). Function ids
//! and const-pool indices are offset; names re-intern into the merged
//! interner ("`typeid T` constants ride the pairs").
//!
//! **Interface ids are global, not offset**: an interface bound as an
//! extern in one module and declared in another is ONE interface — the merged
//! table dedups by (mapped) name, so every module's `IfaceObj` ids and
//! interface-method slots land on the same global interface.
//! Interface-method slots re-lay through the merged table's enumeration.
//!
//! Impl registrations (`ExportedType::impls`) merge here too: a duplicate
//! `(trait, type)` pair — unobservable per-module, since trait impls may
//! live in any module — is a link error. Vtable fills for
//! types a module merely *uses* merge into the owner module's row, so an
//! impl registered in any module reaches every call site.
//!
//! This pass is pure data — nothing runs — and is the compile/link half;
//! cyclic uses stay the loader's concern.
//!
//! The stage split: this module is the mechanical `link` half —
//! merge (arithmetic only on fn/const vocabularies, no type knowledge,
//! no codegen). The semantic work — template monomorphization, the
//! instantiation-ledger lookups, the repr-dependent refolds — is the
//! `instantiate` stage's (the driver's consumer-side codegen, the
//! graph lane's `instantiate`), and the final sanity pass after link
//! is the `verify` stage (the load gate, `rut-vm`'s `verify`).

use rut_ir::ops::Op;
use rut_ir::program::{
    ConstVal, ExportedConst, ExportedFn, ExportedGenericFn, ExportedIface, ExportedInherent,
    ExportedMethod, ExportedType, FuncCode, IfaceDesc, IfaceMethod, InstFn, InstFnKind, InstTy,
    Program,
};
use rut_ir::sym::IdentId;
use rut_ir::types::{Block, RutType, TyKind, TypeId, TypeTable, BOOT_LEN, HOST_BOX_TID};

/// A link failure — a load error, never a runtime trap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkError(pub String);

impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl std::error::Error for LinkError {}

/// Link a single module into its own program — the form the VM and the
/// binary carry. Infallible: with one module there is nothing to resolve
/// across scopes.
pub fn flatten(prog: Program) -> Program {
    link(vec![prog]).expect("flatten: single-module link cannot fail")
}

/// The FUNCTION-id packing — the same `(scope, local)` bit layout a
/// [`TypeId`] rides, but a different vocabulary (function ids, not type
/// ids): rut-ir ships no public fn packing, so the link side spells its
/// own. One home for every fn-id spell (export rows, entry points).
pub(crate) fn pack_fid(scope: rut_ir::ScopeId, local: u32) -> u32 {
    ((scope as u32) << rut_ir::id::LOCAL_BITS) | (local & rut_ir::id::LOCAL_MASK)
}

/// The scope half of a packed fn id (see [`pack_fid`]).
fn fid_scope(f: u32) -> rut_ir::ScopeId {
    (f >> rut_ir::id::LOCAL_BITS) as rut_ir::ScopeId
}

/// The local half of a packed fn id (see [`pack_fid`]).
fn fid_local(f: u32) -> u32 {
    f & rut_ir::id::LOCAL_MASK
}

/// Merge `modules` (in use order) into one [`Program`] — the
/// load/link pass every composed world rides (the run chain's link
/// step, the tests' lane equality probes).
///
/// The merged record carries its EXPORTS: every unit's exported rows
/// ride the merge (funcs, consts, type exports, the carried blocks —
/// the whole
/// [`ModuleExports`](rut_ir::program::ModuleExports)), rebased into the
/// record's own vocabularies and concatenated in link order, no dedup
/// (two units may export one name — `entry_points` keeps both, so do
/// the exports). Names re-intern into the merged interner; fn locals
/// rebase into the merged func table and interface rows re-key onto
/// the merged iface table (a v27 re-export row's
/// declaring-unit pair is consumed by the rebase — the row spells the
/// global id); the carried type blocks ride verbatim — the ids inside
/// are the linked program's pairs already, and a scope re-shipped by
/// several units' exports mounts once (first writer wins). A consumer
/// reads a linked program's exported
/// names straight off [`Program::exports`](rut_ir::program::Program::exports).
pub fn link(modules: Vec<Program>) -> Result<Program, LinkError> {
    if modules.is_empty() {
        return Err(LinkError("link: no modules".into()));
    }
    let mut seen = std::collections::HashSet::new();
    for m in &modules {
        if !seen.insert(m.name.clone()) {
            return Err(LinkError(format!("link: duplicate module `{}`", m.name)));
        }
    }
    // the mirror-stub law: a consumer's mirrored instantiation fn is a
    // BODYLESS stub (the ledger row keys it; link binds the call to the
    // owner's compiled body). A stub that plans before the body-carrier
    // would WIN the claim and ship an empty fn — so stub-carriers plan
    // after the clean modules, and every stub redirect lands on a real
    // body whichever round the owner compiled in (a re-seeded owner
    // re-emits as a later module; its bodies claim the same keys).
    let is_stub_carrier = |m: &Program| -> bool {
        m.inst_fns.iter().any(|r| {
            m.funcs
                .get(r.fid as usize)
                .is_some_and(|f| f.code.is_empty() && f.host_id.is_none())
        })
    };
    let mut modules: Vec<Program> = modules;
    modules.sort_by_key(is_stub_carrier); // stable: false (bodies) first

    let boot = BOOT_LEN as usize;
    let mut out = Program {
        types: TypeTable::boot(),
        vtables: vec![vec![Vec::new(); boot]],
        disposal_impls: vec![vec![None; boot]],
        ..Default::default()
    };
    out.name = modules.first().map(|m| m.name.clone()).unwrap_or_default();

    // the name rebase, spelled once per module and reused by every pass
    // below (the planning canon, the interface merge, the block mounts,
    // the emission): well-known ids pass through, every other name
    // interns into the merged interner — interning is idempotent, so
    // the passes agree by construction.
    let mut name_maps: Vec<Vec<IdentId>> = Vec::with_capacity(modules.len());
    for m in &modules {
        let wk = m.interner.well_known_len() as usize;
        let mut name_map: Vec<IdentId> = Vec::with_capacity(m.interner.names().len());
        for (i, n) in m.interner.names().iter().enumerate() {
            name_map.push(if i < wk {
                IdentId(i as u32)
            } else {
                out.interner.intern(n)
            });
        }
        name_maps.push(name_map);
    }

    // ---- planning pass: the owner-anchored instantiation ledger ----
    //
    // Instantiation is owned by the declaring package; the rows each
    // module carries for a foreign-owned instantiation are MIRRORS. The
    // first module in link order claims a key; every later mirror
    // redirects onto the claim — its pair spelling maps to the claimed
    // row's pair (the ONE type-id rewrite the id law allows), and
    // duplicate instantiation functions are dropped entirely, their
    // references remapped (the binary ships one copy). The pass
    // pre-computes the per-module plans, so the emission pass — which
    // skips dropped functions — offsets every later module correctly.
    let mut claim_ty: std::collections::HashMap<String, TypeId> = std::collections::HashMap::new();
    let mut claim_fn: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
    let mut func_off_plan: u32 = 0;
    #[derive(Default)]
    struct ModulePlan {
        /// the module's mirror pair spelling -> the claimed global pair
        /// (the instantiation-mirror claim, pair -> pair)
        ty_redirect: std::collections::HashMap<TypeId, TypeId>,
        /// local fn id -> the claimed global fn id
        fn_redirect: std::collections::HashMap<u32, u32>,
        /// local fn ids whose bodies lose the claim and are dropped
        skip_fns: std::collections::HashSet<u32>,
        /// surviving local fn id -> its compacted position (the drop
        /// closes the gaps, so every reference renumbers through this)
        renumber: std::collections::HashMap<u32, u32>,
        /// packed type id -> its canonical instantiation key (the impl
        /// dedup reads it: registrations aimed at one instantiation are
        /// ONE registration, wherever they were compiled)
        inst_key_by_ty: std::collections::HashMap<TypeId, String>,
        appended: usize,
    }

    let mut plans: Vec<ModulePlan> = Vec::with_capacity(modules.len());
    let mut deferred_all: Vec<Vec<(String, u32)>> = Vec::with_capacity(modules.len());
    for (mi, m) in modules.iter().enumerate() {
        let name_map = &name_maps[mi];
        let nm = |id: IdentId| -> IdentId { name_map.get(id.0 as usize).copied().unwrap_or(id) };
        // the instantiation-key canon: boot rows by local id (global by
        // construction — a boot pair packs to itself), everything else by
        // the row's NAME TEXT — the same canon `ir_ledger_hit` speaks.
        // The pair spellings differ per copy of a row (the owner's staged
        // copy of a consumer-spelled shape and the consumer's own row
        // are two rows for one instantiation), but the TEXTS are
        // identical by the re-intern law (the text crosses, never the
        // id) — the name is what makes instantiation keys comparable
        // across module (and binary) boundaries, and it is what
        // collapses the copies onto the one-row law.
        let canonv = |vs: &[TypeId]| -> String {
            vs.iter()
                .map(|&t| {
                    if t == HOST_BOX_TID {
                        "any".to_string() // TY_ANY sentinel — never a real type
                    } else if t.scope_id() == rut_ir::id::BOOT_SCOPE {
                        format!("b{}", t.local_id())
                    } else {
                        // the row's name text, spelled from this module's
                        // own table (the merged table fills later)
                        let name = m.types.type_at(t).name;
                        out.interner.name(nm(name)).to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join(",")
        };
        let text = |id: IdentId| out.interner.name(nm(id)).to_string();
        let mut plan = ModulePlan::default();
        let mut won_claims: Vec<(String, u32)> = Vec::new();
        let mut deferred_claims: Vec<(String, u32)> = Vec::new();
        deferred_all.push(Vec::new());
        // the deferred claims: BODYLESS mirror stubs (the carried-member
        // law's request rows — an empty code word, where every compiled
        // body carries at least its implicit `Ret`) never steal a key
        // from a unit with the real body; a stub claims only what
        // NOTHING else claimed (checked after the walk)
        for r in &m.inst_types {
            let key = format!("{}#{}<{}>", text(r.owner), text(r.decl), canonv(&r.args));
            plan.inst_key_by_ty.insert(r.ty, key.clone());
            match claim_ty.get(&key) {
                Some(&g) => {
                    plan.ty_redirect.insert(r.ty, g);
                }
                None => {
                    // the winner's pair IS the global pair (the id law:
                    // no rebase) — mirrors redirect onto it
                    claim_ty.insert(key, r.ty);
                }
            }
        }
        for r in &m.inst_fns {
            let key = match &r.kind {
                InstFnKind::Free {
                    name,
                    subst,
                    origins,
                } => format!(
                    "{}#f#{}#({})#({})",
                    text(r.owner),
                    text(*name),
                    canonv(subst),
                    canonv(origins)
                ),
                InstFnKind::Method {
                    data,
                    name,
                    subst,
                    origins,
                } => format!(
                    "{}#m#{}${}#({})#({})",
                    text(r.owner),
                    text(*data),
                    text(*name),
                    canonv(subst),
                    canonv(origins)
                ),
                InstFnKind::HostThunk { name } => {
                    format!("{}#h#{}", text(r.owner), text(*name))
                }
            };
            let bodyless = m
                .funcs
                .get(r.fid as usize)
                .map(|f| f.code.is_empty())
                .unwrap_or(false);
            match claim_fn.get(&key) {
                Some(&g) => {
                    plan.fn_redirect.insert(r.fid, g);
                    plan.skip_fns.insert(r.fid);
                }
                None if bodyless => {
                    // the stub cannot win — the real body may claim in a
                    // LATER unit (the carried-member law's direction: the
                    // body lives in the requester, which mounts after its
                    // deps). The stub stays in the table; if a later unit
                    // claims the key, emission redirects to it.
                    deferred_claims.push((key, r.fid));
                }
                None => {
                    // the winner re-claims AFTER this module's renumber
                    // exists: the stored slot must be the post-skip
                    // position (a module's own dropped mirrors compact
                    // the table, so the raw fid would overshoot into
                    // whatever appends there)
                    won_claims.push((key, r.fid));
                }
            }
        }
        // the template window (v22) dies with the module: the merged
        // program never consults it (the templates serve the PRE-link
        // owner mount), and every window fid is append-only — nothing
        // outside the window references in
        if !m.templates.is_empty() {
            let end = m.template_end_fid.min(m.funcs.len() as u32);
            for fi in m.template_first_fid..end {
                plan.skip_fns.insert(fi);
            }
        }
        let mut next = 0u32;
        for fi in 0..m.funcs.len() as u32 {
            if plan.skip_fns.contains(&fi) {
                continue;
            }
            plan.renumber.insert(fi, next);
            next += 1;
        }
        for (key, fid) in won_claims {
            let slot = plan.renumber.get(&fid).copied().unwrap_or(fid);
            claim_fn.insert(key, slot + func_off_plan);
        }
        deferred_all
            .last_mut()
            .expect("pushed")
            .extend(deferred_claims);
        plan.appended = m.funcs.len() - plan.skip_fns.len();
        func_off_plan += plan.appended as u32;
        plans.push(plan);
    }

    // the deferred stubs resolve now: a key a later unit claimed
    // redirects the stub's callers onto the real body; a key NOTHING
    // claimed keeps the stub (the empty fn — the loud trap naming the
    // missing body)
    for (mi, plan) in plans.iter_mut().enumerate() {
        for (key, fid) in &deferred_all[mi] {
            if let Some(&g) = claim_fn.get(key) {
                plan.fn_redirect.insert(*fid, g);
            }
        }
    }

    // Every scope's final linked FUNCTION base, from the settled plans
    // (the same forward-reference law as the type bases above: a
    // reseeded owner's seed-impl calls aim at the requesters' fns).
    let mut final_func_base: std::collections::HashMap<rut_ir::id::ScopeId, u32> =
        std::collections::HashMap::new();
    final_func_base.insert(rut_ir::id::BOOT_SCOPE, 0);
    {
        let mut cursor = 0u32;
        for (m, plan) in modules.iter().zip(plans.iter()) {
            final_func_base.insert(m.scope, cursor);
            cursor += plan.appended as u32;
        }
    }
    // the global fn position map: `(scope, local)` → the SURVIVING fn's
    // global slot. A dropped mirror closes the gap (the owner module's
    // renumber), and a foreign export row's scope-qualified fn id must land
    // on the compacted position — the raw local would aim past it.
    let mut final_fn_pos: std::collections::HashMap<(rut_ir::id::ScopeId, u32), u32> =
        std::collections::HashMap::new();
    for (m, plan) in modules.iter().zip(plans.iter()) {
        let base = final_func_base[&m.scope];
        for (local, pos) in &plan.renumber {
            final_fn_pos.insert((m.scope, *local), base + *pos);
        }
    }

    let mut func_off: u32 = 0;
    let mut const_off: u32 = 0;

    // ---- the global interface table (hoisted before the block mounts:
    // every carried row's `IfaceObj` leaves re-key through it) ----
    // Mapped trait name -> global trait id. A trait bound as an extern
    // and declared in its owner are ONE trait — dedup by name keeps
    // every module's `IfaceObj` ids and slots pointing at the same
    // global trait.
    let mut global_trait: std::collections::HashMap<IdentId, u32> =
        std::collections::HashMap::new();
    // global slot index: (global trait id, method) -> global slot
    let mut global_slot: std::collections::HashMap<(u32, u32), u32> =
        std::collections::HashMap::new();
    let mut tmaps: Vec<Vec<u32>> = Vec::with_capacity(modules.len());
    for (mi, m) in modules.iter().enumerate() {
        let name_map = &name_maps[mi];
        let nm = |id: IdentId| -> IdentId { name_map.get(id.0 as usize).copied().unwrap_or(id) };
        // method signatures carry type pairs: the claim redirect applies
        // (a mirror row's spelling lands on the claim), everything else
        // is already its global pair
        let cmap = |id: TypeId| -> TypeId {
            if id == HOST_BOX_TID {
                return id;
            }
            plans[mi].ty_redirect.get(&id).copied().unwrap_or(id)
        };
        let mut tmap: Vec<u32> = Vec::with_capacity(m.ifaces.len());
        for tr in m.ifaces.iter() {
            let key = nm(tr.name);
            let gid = match global_trait.get(&key) {
                Some(&g) => {
                    // one trait everywhere: the copies must agree on the
                    // member set (the slot layout hangs off it). Method
                    // SIGNATURES may differ in packed-id spelling (a
                    // consumer's copy normalizes trait-object types), so
                    // the check is count + names.
                    let prev = &out.ifaces[g as usize];
                    let same = prev.methods.len() == tr.methods.len()
                        && prev
                            .methods
                            .iter()
                            .zip(tr.methods.iter())
                            .all(|(a, b)| a.name == nm(b.name) && a.is_async == b.is_async);
                    if !same {
                        return Err(LinkError(format!(
                            "link: interface `{}` has different members across modules",
                            out.interner.name(key)
                        )));
                    }
                    g
                }
                None => {
                    let g = out.ifaces.len() as u32;
                    let methods: Vec<IfaceMethod> = tr
                        .methods
                        .iter()
                        .map(|tm| IfaceMethod {
                            name: nm(tm.name),
                            params: tm.params.iter().map(|&p| cmap(p)).collect(),
                            ret: cmap(tm.ret),
                            is_async: tm.is_async,
                        })
                        .collect();
                    for meth in 0..methods.len() as u32 {
                        global_slot.insert((g, meth), out.iface_slots.len() as u32);
                        out.iface_slots.push((g, meth));
                    }
                    out.ifaces.push(IfaceDesc { name: key, methods });
                    global_trait.insert(key, g);
                    g
                }
            };
            tmap.push(gid);
        }
        tmaps.push(tmap);
    }

    // ---- block mounting: a scope number is ONE unit per walk ----
    //
    // Pass A mounts every module's OWN block: the unit that owns the
    // scope speaks for it — its re-derived rows are the truth, and any
    // copy carried in another table loses. A re-emitted own block (the
    // same unit compiled twice — the clean and the re-seeded copies a
    // resolution round leaves) must agree row for row: a disagreeing
    // re-emission is a link error.
    //
    // Pass B mounts the carried copies (used exports, seed stages):
    // first writer wins, a scope already mounted keeps its block.
    // Copies never error: a used copy re-ships the owner's exports
    // verbatim (equal by construction), and a seed copy is the SPARSE
    // closure of a recompile request — padded Nil shells beside the
    // owner's fuller block, the padding existing exactly because the
    // two shapes may differ (the link claim unifies the rows that
    // matter).
    //
    // The rows re-intern (names), re-key (`IfaceObj` leaves through the
    // global trait table), and follow the one claim redirect — a
    // mirror's spelling maps to the claiming row's pair — and land
    // verbatim otherwise: a module's ids ARE the linked program's ids.
    for own_pass in [true, false] {
        for (mi, m) in modules.iter().enumerate() {
            let name_map = &name_maps[mi];
            let nm =
                |id: IdentId| -> IdentId { name_map.get(id.0 as usize).copied().unwrap_or(id) };
            let tm = |id: u32| -> u32 { tmaps[mi].get(id as usize).copied().unwrap_or(id) };
            let plan = &plans[mi];
            let map = |id: TypeId| -> TypeId {
                if id == HOST_BOX_TID {
                    return id; // TY_ANY sentinel — never a real type
                }
                plan.ty_redirect.get(&id).copied().unwrap_or(id)
            };
            for (s, block) in m.types.blocks.iter().enumerate() {
                let Some(block) = block else { continue };
                let is_own = s == m.types.scope as usize;
                if s == rut_ir::id::BOOT_SCOPE as usize || own_pass != is_own {
                    // the boot block rides `out`'s own construction (the
                    // fixed rows, global ids); pass A takes own blocks,
                    // pass B the copies
                    continue;
                }
                let mapped: Vec<RutType> = block
                    .rows
                    .iter()
                    .map(|t| RutType {
                        name: nm(t.name),
                        kind: remap_kind(&t.kind, &map, &nm, &tm),
                    })
                    .collect();
                let i = s;
                if i < out.types.blocks.len() && out.types.blocks[i].is_some() {
                    // the one-block-per-scope law: first writer wins
                    if own_pass {
                        let prev = out.types.blocks[i].as_ref().expect("mounted");
                        if prev.rows != mapped {
                            return Err(LinkError(format!(
                                "scope {s} re-emitted with different rows"
                            )));
                        }
                    }
                    continue;
                }
                if out.types.blocks.len() <= i {
                    out.types.blocks.resize_with(i + 1, || None);
                }
                out.types.blocks[i] = Some(Block {
                    rows: mapped,
                    seed: false,
                });
            }
        }
    }
    // the dispatch tables grow to the mounted shape: one vtable row and
    // one disposal row per mounted type
    out.vtables.resize(out.types.blocks.len(), Vec::new());
    out.disposal_impls
        .resize(out.types.blocks.len(), Vec::new());
    for s in 0..out.types.blocks.len() {
        let n = out.types.blocks[s].as_ref().map_or(0, |b| b.rows.len());
        if out.vtables[s].len() < n {
            out.vtables[s].resize(n, Vec::new());
        }
        if out.disposal_impls[s].len() < n {
            out.disposal_impls[s].resize(n, None);
        }
    }

    // the merged instantiation ledger: every row, with its ids mapped to
    // the global tables — the linked program documents the
    // instantiations it ships, the same wire rows a consumer's requests
    // resolve against
    let mut out_types_ledger = Vec::new();
    let mut out_fns_ledger = Vec::new();

    for (mi, (mut m, plan)) in modules.into_iter().zip(plans).enumerate() {
        let nfuncs = plan.appended as u32;
        let nconsts = m.consts.len() as u32;

        // names: the pre-built rebase (the mounting passes used the same
        // map — interning is idempotent, so the passes agree)
        let name_map = &name_maps[mi];
        let nm = |id: IdentId| -> IdentId { name_map.get(id.0 as usize).copied().unwrap_or(id) };
        // function ids: `0`-scoped are this module's own (dense); other
        // scopes name a used module's block. An instantiation fn that
        // lost the ledger claim redirects to the claiming copy.
        let plan = &plan;
        let map_func = |f: u32| -> u32 {
            if let Some(&g) = plan.fn_redirect.get(&f) {
                return g;
            }
            if fid_scope(f) == rut_ir::id::BOOT_SCOPE {
                plan.renumber.get(&f).copied().unwrap_or(f) + func_off
            } else {
                let scope = fid_scope(f);
                let local = fid_local(f);
                if let Some(&g) = final_fn_pos.get(&(scope, local)) {
                    return g;
                }
                let base = *final_func_base.get(&scope).unwrap_or_else(|| {
                    panic!(
                        "link: no function base for scope {} (module {})",
                        scope, m.name
                    )
                });
                base + local
            }
        };
        // the module's ids ARE the linked program's ids: the only
        // rewrite is the mirror claim (pair -> pair), the sentinel
        // short-circuits
        let map = |id: TypeId| -> TypeId {
            if id == HOST_BOX_TID {
                return id; // TY_ANY sentinel — never a real type
            }
            plan.ty_redirect.get(&id).copied().unwrap_or(id)
        };

        // ifaces: the global table and this module's re-keying were laid
        // in the hoisted pass above; the slot re-lay reads them
        let tmap = &tmaps[mi];
        let tm = |id: u32| -> u32 { tmap.get(id as usize).copied().unwrap_or(id) };

        // trait-method slots: re-laid through the global enumeration — a
        // module's slot `s` names `(trait, method)` in ITS table, which
        // maps to the global trait and the global slot
        let mut slot_map: Vec<u32> = Vec::with_capacity(m.iface_slots.len());
        for (t, meth) in m.iface_slots.iter() {
            let g = tmap.get(*t as usize).copied().unwrap_or(*t);
            match global_slot.get(&(g, *meth)) {
                Some(&s) => slot_map.push(s),
                None => {
                    return Err(LinkError(format!(
                        "link: module `{}` names interface slot ({t}, {meth}) outside its interface table",
                        m.name
                    )));
                }
            }
        }
        // every compiler-emitted slot indexes its own table; the fallback
        // is unreachable for well-formed programs
        let sm = |slot: u32| -> u32 { slot_map.get(slot as usize).copied().unwrap_or(slot) };

        // per-type vtables: keyed by type, slot-indexed, value = func id.
        // Rows for this module's OWN types are assigned; rows for types
        // this module only USES merge — an impl may live in a different
        // module than the type, and its fills must reach
        // the global row the owner module laid down. A mirrored
        // instantiation row's fills land on the CLAIMING row (the claim
        // redirect; every other id is already its global pair).
        for (s, per_ty) in m.vtables.into_iter().enumerate() {
            for (l, vt) in per_ty.into_iter().enumerate() {
                let tid = TypeId::pack(s as rut_ir::ScopeId, l as u32);
                let g = plan.ty_redirect.get(&tid).copied().unwrap_or(tid);
                let (gs, gl) = (g.scope_id() as usize, g.local_id() as usize);
                let Some(row) = out.vtables.get_mut(gs).and_then(|rows| rows.get_mut(gl)) else {
                    // no mounted block under the row's pair: nothing to
                    // fill (the mounts above carry every scope this
                    // module's table named — this arm is unreachable for
                    // well-formed programs)
                    continue;
                };
                if row.len() < out.iface_slots.len() {
                    row.resize(out.iface_slots.len(), None);
                }
                for (si, f) in vt.into_iter().enumerate() {
                    if let Some(fid) = f {
                        row[sm(si as u32) as usize] = Some(map_func(fid));
                    }
                }
            }
        }

        // per-type disposal rows: `(target type, dispose func id)` — the
        // same remap the vtable loop applies, func ids rebased like every
        // other func ref; mirrored instantiation rows land on the claim.
        for (s, per_ty) in std::mem::take(&mut m.disposal_impls)
            .into_iter()
            .enumerate()
        {
            for (l, fid) in per_ty.into_iter().enumerate() {
                let Some(fid) = fid else { continue };
                let tid = TypeId::pack(s as rut_ir::ScopeId, l as u32);
                let g = plan.ty_redirect.get(&tid).copied().unwrap_or(tid);
                let (gs, gl) = (g.scope_id() as usize, g.local_id() as usize);
                if let Some(row) = out
                    .disposal_impls
                    .get_mut(gs)
                    .and_then(|rows| rows.get_mut(gl))
                {
                    *row = Some(map_func(fid));
                }
            }
        }

        // declared-conformance pairs: the type half follows the SAME
        // pair->row path the vtable/disposal rows take (fill ≡
        // declaration: the pair and its fill must land on ONE row, or
        // the completeness check at the tail verifies a row dispatch
        // never reads); the iface half re-lays through the global
        // interface table
        for (ty, iface) in std::mem::take(&mut m.type_impls) {
            // the ROW's pair resolves through the claim redirect (a
            // claimed mirror lands on the claim) — one mapping for the
            // pair and the fill alike
            let gi = plan.ty_redirect.get(&ty).copied().unwrap_or(ty);
            let pair = (gi, tm(iface));
            if !out.type_impls.contains(&pair) {
                out.type_impls.push(pair);
            }
        }

        // the async-row registry: the rows ride the ids (the no-rebase
        // law — a module's ids ARE the linked program's ids), so the
        // merge is a first-writer-wins concat — the blocks' rule. A
        // (kind, key) minted by several units (each compiled the same
        // composite) keeps the first module's row; a frame's yield slot
        // keeps the first writer's slot.
        for r in &m.async_rows {
            if !out
                .async_rows
                .iter()
                .any(|o| o.kind == r.kind && o.key == r.key)
            {
                out.async_rows.push(r.clone());
            }
        }
        for &(ty, slot) in &m.frame_yield_slots {
            // the slot is NOT a type id — it indexes the module's OWN
            // iface enumeration, the vocabulary link re-lays everywhere
            // else (the vtable fills above, the CallI operands): aim it
            // at the global slot, or the merged table disagrees with
            // the merged vtable rows
            let slot = sm(slot);
            if !out.frame_yield_slots.iter().any(|&(t, _)| t == ty) {
                out.frame_yield_slots.push((ty, slot));
            }
        }

        // consts: `type_id` entries are rebased
        for c in m.consts {
            out.consts.push(match c {
                ConstVal::TypeId(t) => ConstVal::TypeId(map(t)),
                other => other,
            });
        }

        // funcs: signatures, register types and every op operand.
        // Instantiation functions that lost the ledger claim are DROPPED —
        // the claiming module's copy serves every reference (each was
        // compiled from the same spliced body, so the surviving copy is
        // the instantiation).
        for (fi, f) in m.funcs.into_iter().enumerate() {
            if plan.skip_fns.contains(&(fi as u32)) {
                continue;
            }
            out.funcs.push(FuncCode {
                name: nm(f.name),
                params: f.params.into_iter().map(&map).collect(),
                ret: map(f.ret),
                n_captures: f.n_captures,
                regs: f.regs.into_iter().map(&map).collect(),
                // pools are function-local: spans move verbatim, untouched
                argv: f.argv,
                labels: f.labels,
                code: f
                    .code
                    .into_iter()
                    .map(|op| remap_op(op, &map, &map_func, &sm, const_off))
                    .collect(),
                spans: f.spans,
                pos: f.pos,
                host_id: f.host_id.map(nm),
            });
        }

        for r in m.inst_types {
            // a mirror row that lost the claim remaps onto the claiming
            // copy — re-emitting it would duplicate the row (same key,
            // same id), and a later pass over this binary would treat
            // the pair as a fresh collision. One instantiation, one row.
            if plan.ty_redirect.contains_key(&r.ty) {
                continue;
            }
            // the template window's rows (v22) die here too: their
            // arguments spell `#<param>` placeholder rows — inert keys
            // that would otherwise ride the merged ledger
            if m.templates.iter().any(|t| {
                t.param_rows
                    .contains(&r.args.first().copied().unwrap_or(HOST_BOX_TID))
            }) {
                continue;
            }
            out_types_ledger.push(InstTy {
                owner: nm(r.owner),
                decl: nm(r.decl),
                args: r.args.iter().map(|&a| map(a)).collect(),
                ty: map(r.ty),
            });
        }
        for r in m.inst_fns {
            // dropped mirrors stay dropped (see the inst_types note);
            // the template window's rows (v22) die here too — they are
            // the placeholder compilations' inert keys, never claims
            if plan.skip_fns.contains(&r.fid) {
                continue;
            }
            if !m.templates.is_empty() && r.fid >= m.template_first_fid {
                continue;
            }
            let kind = match r.kind {
                InstFnKind::Free {
                    name,
                    subst,
                    origins,
                } => InstFnKind::Free {
                    name: nm(name),
                    subst: subst.iter().map(|&t| map(t)).collect(),
                    origins: origins.iter().map(|&t| map(t)).collect(),
                },
                InstFnKind::Method {
                    data,
                    name,
                    subst,
                    origins,
                } => InstFnKind::Method {
                    data: nm(data),
                    name: nm(name),
                    subst: subst.iter().map(|&t| map(t)).collect(),
                    origins: origins.iter().map(|&t| map(t)).collect(),
                },
                InstFnKind::HostThunk { name } => InstFnKind::HostThunk { name: nm(name) },
            };
            out_fns_ledger.push(InstFn {
                owner: nm(r.owner),
                kind,
                fid: map_func(r.fid),
            });
        }

        // the merged exports (the honest record): every unit's exported
        // rows ride the merge, in link order, no dedup — the entry
        // table keeps two units' shared name, and so do the exports.
        // Each family rebases into the record's own vocabulary: names
        // re-intern into the merged interner; fn locals rebase into the
        // merged func table (a v27 re-export row's declaring-unit pair
        // is consumed by the rebase — the row spells the global id, no
        // scope); the carried type blocks ride VERBATIM — the ids
        // inside are the linked program's pairs already, and a scope
        // re-shipped by several units' exports mounts once (first
        // writer wins, the same one-block-per-scope law the table
        // speaks). Inherent method locals ride
        // verbatim: a generic struct's rows spell 0 by law (bodies ride
        // the request machinery), and the rebase must not mistake the
        // placeholder for a fn id.
        for (s, rows) in &m.exports.type_blocks {
            if out
                .exports
                .type_blocks
                .iter()
                .any(|(carried, _)| carried == s)
            {
                // one block per scope: the first carrier's copy stands
                // (every copy is the same unit's exports verbatim)
                continue;
            }
            out.exports.type_blocks.push((
                *s,
                rows.iter()
                    .map(|t| RutType {
                        name: nm(t.name),
                        // names re-intern; the pair ids inside ride
                        // verbatim. `IfaceObj` refs are the exception:
                        // they re-lay through the global iface table
                        // (`tm`), the table the merged iface rows are
                        // re-keyed to
                        kind: remap_kind(&t.kind, &|t: TypeId| t, &nm, &tm),
                    })
                    .collect(),
            ));
        }
        for f in &m.exports.funcs {
            let local = match f.scope {
                Some(s) => map_func(pack_fid(s, f.local)),
                None => map_func(f.local),
            };
            out.exports.funcs.push(ExportedFn {
                name: nm(f.name),
                params: f.params.clone(),
                ret: f.ret,
                local,
                scope: None,
                is_async: f.is_async,
                host: f.host.map(nm),
                type_params: f.type_params,
                gated_origin: f.gated_origin,
                linkage: f.linkage,
            });
        }
        for c in &m.exports.consts {
            out.exports.consts.push(ExportedConst {
                name: nm(c.name),
                ty: c.ty,
                bits: c.bits,
            });
        }
        for t in &m.exports.type_exports {
            // the (scope, local) pair is the row's packed identity: an
            // ordinary row's `None` reads as "the exporter's own
            // scope", which a union of units leaves ambiguous — the
            // unit's own scope is spelled out, and the pair resolves
            // through the merged blocks exactly like a re-export row's
            out.exports.type_exports.push(ExportedType {
                name: nm(t.name),
                local: t.local,
                is_generic: t.is_generic,
                params: t.params.iter().map(|&p| nm(p)).collect(),
                scope: Some(t.scope.unwrap_or(m.scope)),
                owner: t.owner.map(nm),
                impls: t.impls.clone(),
                gated_origin: t.gated_origin,
                linkage: t.linkage,
            });
        }
        for g in &m.exports.fn_generics {
            out.exports.fn_generics.push(ExportedGenericFn {
                name: nm(g.name),
                params: g.params.iter().map(|&p| nm(p)).collect(),
                args: g.args.clone(),
                ret: g.ret,
                owner: g.owner.map(nm),
                gated_origin: g.gated_origin,
            });
        }
        for t in &m.exports.ifaces {
            out.exports.ifaces.push(ExportedIface {
                // the row re-keys onto the GLOBAL iface table (`tm`: the
                // unit's trait index -> the dedup'd global id) — the
                // merged table collapses duplicate-name inst descriptors
                // (a staged copy and its own copy are one row), so the
                // unit-local index would dangle past it
                local: tm(t.local),
                name: nm(t.name),
                generics: t.generics,
                methods: t
                    .methods
                    .iter()
                    .map(|meth| IfaceMethod {
                        name: nm(meth.name),
                        params: meth.params.clone(),
                        ret: meth.ret,
                        is_async: meth.is_async,
                    })
                    .collect(),
            });
        }
        for ih in &m.exports.inherents {
            out.exports.inherents.push(ExportedInherent {
                target: ih.target,
                methods: ih
                    .methods
                    .iter()
                    .map(|meth| ExportedMethod {
                        name: nm(meth.name),
                        params: meth.params.clone(),
                        ret: meth.ret,
                        local: meth.local,
                        generics: meth.generics.clone(),
                        marker: meth.marker,
                    })
                    .collect(),
            });
        }
        // entry points: function ids
        for (n, fid) in m.entry_points {
            out.entry_points.push((nm(n), map_func(fid)));
        }

        func_off += nfuncs;
        const_off += nconsts;
    }

    // the declared-conformance pairs are sorted and deduped in the
    // merged program (the doc's invariant, deterministic across link
    // order)
    out.type_impls.sort_unstable();
    out.type_impls.dedup();

    // the shipped vtable rows settle to the decode shape: every mounted
    // row carries a slot row of Nones at the merged slot count (the
    // encode skips the unfilled rows, the decode rebuilds them — the
    // in-memory shape matches byte for byte)
    let nslots = out.iface_slots.len();
    for rows in out.vtables.iter_mut() {
        for row in rows.iter_mut() {
            if row.len() < nslots {
                row.resize(nslots, None);
            }
        }
    }

    // the declared-fill law's completeness check: every declared
    // (type × interface) pair answers EVERY slot of that interface.
    // The fill is declaration-driven (build_vtables walks the same
    // pairs), so a `None` slot under a surviving pair is drift between
    // the declaration and the fill — it dies here at boot, loudly,
    // never at the first dispatch.
    for &(ty, iface) in &out.type_impls {
        for (slot, &(row, _)) in out.iface_slots.iter().enumerate() {
            if row != iface {
                continue;
            }
            let filled = out
                .vtables
                .get(ty.scope_id() as usize)
                .and_then(|rows| rows.get(ty.local_id() as usize))
                .and_then(|r| r.get(slot))
                .is_some_and(|f| f.is_some());
            if !filled {
                let tname = if out.types.try_type_at(ty).is_some() {
                    out.type_name(ty).to_string()
                } else {
                    format!("#{ty}")
                };
                let iname = out
                    .ifaces
                    .get(iface as usize)
                    .map(|d| out.name_of(d.name).to_string())
                    .unwrap_or_else(|| format!("#{iface}"));
                let mname = out
                    .iface_slots
                    .get(slot)
                    .and_then(|&(_, m)| {
                        out.ifaces
                            .get(iface as usize)
                            .and_then(|d| d.methods.get(m as usize).map(|mm| out.name_of(mm.name)))
                    })
                    .unwrap_or("?");
                return Err(LinkError(format!(
                    "declared `{tname}` as `{iname}`, but the fill for member `{mname}` (slot {slot}) is missing — the fill and the declaration must agree; recompile the unit"
                )));
            }
        }
    }

    // the merged exports' name context: the producer law (the
    // compiler mounts a clone of the program interner; decode rebuilds
    // the same) — every export id is an id into the one table
    out.exports.names = out.interner.clone();
    out.inst_types = out_types_ledger;
    out.inst_fns = out_fns_ledger;

    Ok(out)
}

/// Remap the `TypeId`s and names inside a type descriptor. `tm` maps a
/// module-local trait id to the global one (`TyKind::IfaceObj` carries a
/// trait id, not a `TypeId`).
fn remap_kind(
    kind: &TyKind,
    map: &impl Fn(TypeId) -> TypeId,
    nm: &impl Fn(IdentId) -> IdentId,
    tm: &impl Fn(u32) -> u32,
) -> TyKind {
    match kind {
        TyKind::Nil | TyKind::Prim(_) | TyKind::Str | TyKind::Bytes | TyKind::Opaque => {
            kind.clone()
        }
        TyKind::Array { elem } => TyKind::Array { elem: map(*elem) },
        TyKind::Map { key, val } => TyKind::Map {
            key: map(*key),
            val: map(*val),
        },
        TyKind::Enum { members } => TyKind::Enum {
            members: members.iter().map(|(n, v)| (nm(*n), *v)).collect(),
        },
        TyKind::Struct { fields } => TyKind::Struct {
            fields: fields
                .iter()
                .map(|f| rut_ir::types::FieldInfo {
                    name: nm(f.name),
                    ty: map(f.ty),
                    vis: f.vis,
                    is_const: f.is_const,
                })
                .collect(),
        },
        // a frame is a record cell — its rows cross units the same way
        // (the crossed async law: the exporter's surface carries its
        // frame rows, the await's field ops verify against them)
        TyKind::AsyncFrame { fields, host } => TyKind::AsyncFrame {
            host: *host,
            fields: fields
                .iter()
                .map(|f| rut_ir::types::FieldInfo {
                    name: nm(f.name),
                    ty: map(f.ty),
                    vis: f.vis,
                    is_const: f.is_const,
                })
                .collect(),
        },
        TyKind::IfaceObj { iface_id } => TyKind::IfaceObj {
            iface_id: tm(*iface_id),
        },
        TyKind::Fn { params, ret } => TyKind::Fn {
            params: params.iter().map(|&p| map(p)).collect(),
            ret: map(*ret),
        },
        TyKind::Opt { elem } => TyKind::Opt { elem: map(*elem) },
        // the poison row (unreachable in clean runs — nothing mints
        // `Err` yet): carries no ids or names, it rides the rebase verbatim
        TyKind::Err => TyKind::Err,
    }
}

/// Remap every id-bearing operand of an op. Ops without ids fall through.
/// `sm` re-lays trait-method slots through the global enumeration.
fn remap_op(
    op: Op,
    map: &impl Fn(TypeId) -> TypeId,
    map_func: &impl Fn(u32) -> u32,
    sm: &impl Fn(u32) -> u32,
    const_off: u32,
) -> Op {
    match op {
        Op::Const { dst, k } => Op::Const {
            dst,
            k: k + const_off,
        },
        Op::NewCell { dst, ty } => Op::NewCell { dst, ty: map(ty) },
        Op::MakeRecord {
            dst,
            ty,
            argv_off,
            argc,
        } => Op::MakeRecord {
            dst,
            ty: map(ty),
            argv_off,
            argc,
        },
        Op::Own { dst, src, ty } => Op::Own {
            dst,
            src,
            ty: map(ty),
        },
        Op::MakeOpt { dst, src, ty } => Op::MakeOpt {
            dst,
            src,
            ty: map(ty),
        },
        Op::WeakNew { dst, src, ty } => Op::WeakNew {
            dst,
            src,
            ty: map(ty),
        },
        Op::WeakUpgrade { recv, dst, ty } => Op::WeakUpgrade {
            recv,
            dst,
            ty: map(ty),
        },
        Op::DecodeUtf8 { dst, src, ty } => Op::DecodeUtf8 {
            dst,
            src,
            ty: map(ty),
        },
        Op::ArrNew { dst, ty, len, repr } => Op::ArrNew {
            dst,
            ty: map(ty),
            len,
            repr,
        },
        Op::ArrLit {
            dst,
            ty,
            argv_off,
            argc,
        } => Op::ArrLit {
            dst,
            ty: map(ty),
            argv_off,
            argc,
        },
        Op::EnumNew { dst, ty, member } => Op::EnumNew {
            dst,
            ty: map(ty),
            member,
        },
        Op::Unbox { dst, box_, ty } => Op::Unbox {
            dst,
            box_,
            ty: map(ty),
        },
        Op::Box { dst, val, ty } => Op::Box {
            dst,
            val,
            ty: map(ty),
        },
        Op::Call {
            func,
            argv_off,
            argc,
            dst,
        } => Op::Call {
            func: map_func(func),
            argv_off,
            argc,
            dst,
        },
        Op::CallI {
            slot,
            argv_off,
            argc,
            dst,
        } => Op::CallI {
            slot: sm(slot),
            argv_off,
            argc,
            dst,
        },
        Op::MakeClosure {
            dst,
            func,
            argv_off,
            argc,
        } => Op::MakeClosure {
            dst,
            func: map_func(func),
            argv_off,
            argc,
        },
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rut_ir::ops::Op;
    use rut_ir::program::FuncCode;
    use rut_ir::types::{FieldInfo, FieldVis, TY_I32};

    fn module(name: &str, scope: rut_ir::ScopeId, with_point: bool) -> Program {
        let mut p = Program {
            name: name.to_string(),
            scope,
            types: TypeTable::new_module(scope),
            ..Program::default()
        };
        if with_point {
            let point = p.interner.intern("Point");
            let x = p.interner.intern("x");
            let pid = p.types.intern_own(RutType {
                name: point,
                kind: TyKind::Struct {
                    fields: vec![FieldInfo {
                        name: x,
                        ty: TY_I32,
                        vis: FieldVis::Pub,
                        is_const: false,
                    }],
                },
            });
            p.consts.push(ConstVal::TypeId(pid));
        }
        let main = p.interner.intern("main");
        p.funcs.push(FuncCode {
            name: main,
            params: vec![],
            ret: TY_I32,
            n_captures: 0,
            regs: vec![TY_I32],
            argv: vec![],
            labels: vec![],
            code: vec![Op::Const { dst: 0, k: 0 }, Op::Ret { val: Some(0) }],
            spans: vec![],
            pos: vec![],
            host_id: None,
        });
        p.entry_points.push((main, 0));
        // the dispatch tables ride the blocks (one row per mounted type)
        p.vtables = p
            .types
            .blocks
            .iter()
            .map(|b| vec![Vec::new(); b.as_ref().map_or(0, |b| b.rows.len())])
            .collect();
        p.disposal_impls = p
            .types
            .blocks
            .iter()
            .map(|b| vec![None; b.as_ref().map_or(0, |b| b.rows.len())])
            .collect();
        p
    }

    #[test]
    fn links_and_mounts_types_and_funcs() {
        let a = module("a", 1, true);
        let b = module("b", 2, true);
        let out = link(vec![a, b]).expect("link");

        // each unit's own block mounted under its scope — the pairs ARE
        // the linked ids, nothing appended or rebased
        let pa = TypeId::pack(1, 0);
        let pb = TypeId::pack(2, 0);
        assert_eq!(out.type_name(pa), "Point");
        assert_eq!(out.type_name(pb), "Point");
        assert_eq!(out.types.blocks.len(), 3, "boot + the two units");
        // type_id consts ride the pairs: a's Point -> (1, 0), b's -> (2, 0)
        assert_eq!(out.consts[0], ConstVal::TypeId(pa));
        assert_eq!(out.consts[1], ConstVal::TypeId(pb));
        // func/const ids offset per module
        assert_eq!(out.funcs.len(), 2);
        let main = out.interner.lookup("main").unwrap();
        assert_eq!(out.entry_points, vec![(main, 0), (main, 1)]);
        assert_eq!(out.funcs[1].code[0], Op::Const { dst: 0, k: 1 });
        // boot block is not duplicated
        assert_eq!(out.type_name(TY_I32), "i32");
        // the name rebase merged both interners: both Points resolve,
        // and each module's "x" field name is one shared symbol
        let fields = match &out.types.type_at(pa).kind {
            TyKind::Struct { fields } => fields.clone(),
            _ => panic!("expected a record"),
        };
        assert_eq!(out.name_of(fields[0].name), "x");
    }

    #[test]
    fn duplicate_module_is_an_error() {
        let err = link(vec![module("a", 1, false), module("a", 1, false)]).unwrap_err();
        assert!(err.to_string().contains("duplicate module `a`"), "{err}");
    }

    /// A scope re-emitted with different rows is a link error — the
    /// one-block-per-scope law's loud arm (here: two units claiming one
    /// scope with different own rows; an agreeing re-emission mounts
    /// once, silently).
    #[test]
    fn a_scope_re_emitted_with_different_rows_is_an_error() {
        let a = module("a", 3, true);
        let mut b = module("b", 3, false);
        // b claims the same scope with a different own row
        let other = b.interner.intern("Other");
        b.types.intern_own(RutType {
            name: other,
            kind: TyKind::Nil,
        });
        let err = link(vec![a, b]).unwrap_err();
        assert!(
            err.to_string()
                .contains("scope 3 re-emitted with different rows"),
            "{err}"
        );
    }

    /// A module carrying one trait `Shape` (1 method) and naming it from
    /// an op. `slot` is a module-local id; both copies declare the
    /// "same" trait, so link must dedup them into ONE global trait.
    fn trait_module(name: &str) -> Program {
        let mut p = Program {
            name: name.to_string(),
            types: TypeTable::boot(),
            ..Program::default()
        };
        let shape = p.interner.intern("Shape");
        let area = p.interner.intern("area");
        p.ifaces.push(IfaceDesc {
            name: shape,
            methods: vec![IfaceMethod {
                name: area,
                params: vec![],
                ret: TY_I32,
                is_async: false,
            }],
        });
        p.iface_slots.push((0, 0));
        let main = p.interner.intern("main");
        p.funcs.push(FuncCode {
            name: main,
            params: vec![],
            ret: TY_I32,
            n_captures: 0,
            regs: vec![TY_I32],
            argv: vec![],
            labels: vec![],
            code: vec![
                Op::CallI {
                    slot: 0,
                    argv_off: 0,
                    argc: 0,
                    dst: 0,
                },
                Op::Ret { val: Some(0) },
            ],
            spans: vec![],
            pos: vec![],
            host_id: None,
        });
        p.entry_points.push((main, 0));
        p
    }

    #[test]
    fn same_iface_across_modules_merges_into_one_global_iface() {
        // a: declares the interface; b: binds it as an extern (its own
        // copy of the descriptor) and calls through a slot
        let a = trait_module("a");
        let b = trait_module("b");
        let out = link(vec![a, b]).expect("link");
        assert_eq!(out.ifaces.len(), 1, "one global Shape");
        assert_eq!(out.iface_slots, vec![(0, 0)], "one global slot");
        for f in &out.funcs {
            assert!(
                f.code.iter().all(|op| match op {
                    Op::CallI { slot, .. } => *slot == 0,
                    _ => true,
                }),
                "slots land on the global interface: {f:?}"
            );
        }
    }

    /// Two modules minting the same `(kind, key)` weave merge to ONE
    /// row — the first writer's (the blocks' rule). A module's ids ARE
    /// the linked ids (the no-rebase law), so the row rides verbatim;
    /// the yield-slot table dedups by frame type the same way and the
    /// cx is the first `Some`. The slot itself re-lays: it indexes the
    /// module's own iface enumeration, the vocabulary every vtable fill
    /// remaps through.
    #[test]
    fn async_rows_merge_first_writer_wins() {
        let mut a = module("a", 1, false);
        let mut b = module("b", 2, false);
        // one iface per unit (distinct names): b's local slot 0 is its
        // own iface, which lands on GLOBAL slot 1
        for (p, name) in [(&mut a, "A1"), (&mut b, "B1")] {
            let i = p.interner.intern(name);
            p.ifaces.push(IfaceDesc {
                name: i,
                methods: vec![IfaceMethod {
                    name: p.interner.intern("m"),
                    params: vec![],
                    ret: TY_I32,
                    is_async: false,
                }],
            });
            p.iface_slots.push((0, 0));
        }
        let row = rut_ir::program::AsyncRow {
            kind: rut_ir::program::AsyncKind::Select2,
            key: vec![TY_I32, TY_I32],
            frame_ty: TypeId::pack(1, 3),
            ckpt_ty: TypeId::pack(0, 4),
            fut_ty: TypeId::pack(1, 5),
        };
        a.async_rows.push(row.clone());
        // b's copy re-derives the same weave (a different frame pair) —
        // dropped for the first writer's row
        b.async_rows.push(rut_ir::program::AsyncRow {
            frame_ty: TypeId::pack(2, 3),
            ..row.clone()
        });
        // the dedup entry: two rows for one frame type, first wins
        b.frame_yield_slots.push((TypeId::pack(1, 3), 2));
        b.frame_yield_slots.push((TypeId::pack(1, 3), 7));
        // the re-lay entry: b's local slot 0 aims at its own iface —
        // global slot 1 after the enumeration
        b.frame_yield_slots.push((TypeId::pack(2, 9), 0));
        let out = link(vec![a, b]).expect("link");
        assert_eq!(
            out.async_rows.len(),
            1,
            "one row for the shared (kind, key)"
        );
        assert_eq!(out.async_rows[0], row, "the first writer's row");
        assert_eq!(
            out.frame_yield_slots,
            vec![(TypeId::pack(1, 3), 2), (TypeId::pack(2, 9), 1)],
            "the slots dedup by frame type (first writer wins) and re-lay \
             through the global iface enumeration"
        );
    }
}
// (the duplicate-(trait, type)-impl link error died with the old
// registrations — conformance is declared now, a type's head carries
// its impl list once)
