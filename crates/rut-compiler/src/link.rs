//! Link — merge module binaries into one program.
//!
//! At rest every module's `TypeId`s, function ids, trait ids and trait
//! slots are module-local — the `(scope, local)` pairs spell the
//! module's own tables. Linking mounts the modules' type BLOCKS into
//! the merged table first-writer-wins: **a scope number is ONE unit
//! per walk**, so a module's ids ARE the linked program's ids — there
//! is no type rebase and no relocation cursor (the one rewrite is the
//! instantiation-mirror claim, pair → pair, below). Function ids
//! and const-pool indices are offset; NAMES pass through untouched —
//! one session interner interned every unit, so the same spelling is
//! the same id everywhere and nothing re-interns.
//!
//! **Interface ids are global, not offset**: an interface bound as an
//! foreign in one module and declared in another is ONE interface — the merged
//! table dedups by id, so every module's `IfaceObj` ids and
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
//! graph lane's `instantiate`), and the merge ends by finishing the
//! program (`Program::finish` — the machine's tables, computed once).

use rut_ir::ops::Op;
use rut_ir::program::{
    canon, AsyncRow, Canon, ConstVal, ExportedConst, ExportedFn, ExportedGenericFn, ExportedIface,
    ExportedInherent, ExportedMethod, ExportedType, FuncCode, IfaceDesc, IfaceMethod, InstFn,
    InstFnKind, InstKey, InstTy, Program,
};
use rut_ir::sym;
use rut_ir::types::{Block, RutType, TyKind, TypeId, TypeTable, BOOT_LEN};

/// A link failure — a load error, never a runtime trap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkError(String);

impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl std::error::Error for LinkError {}

/// The mechanical link pass — merge module binaries into one program.
pub struct Linker;

/// The FUNCTION-id packing — the same `(scope, local)` bit layout a
/// [`TypeId`] rides, but a different vocabulary (function ids, not type
/// ids): rut-ir ships no public fn packing, so the link side spells its
/// own. One home for every fn-id spell (export rows, offers).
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

/// The structural instantiation-type ledger key: owner package spec,
/// declared head ident, canonical argument list.
pub(crate) fn inst_ty_key(types: &TypeTable, r: &InstTy) -> InstKey {
    InstKey {
        owner: r.owner.clone(),
        decl: r.decl.id,
        args: r.args.iter().map(|&a| canon(types, a)).collect(),
        methods: Vec::new(),
        is_fn: false,
    }
}

/// The structural instantiation-fn ledger key: owner package spec,
/// fn/method head, canonical subst + origins (wrapped in tagged family
/// groups so the two lists never blur), method-owner data ident for a
/// method row. Host thunk rows key on their registration string.
pub(crate) fn inst_fn_key(types: &TypeTable, r: &InstFn) -> InstKey {
    let canons = |vs: &[TypeId]| -> Vec<Canon> { vs.iter().map(|&t| canon(types, t)).collect() };
    match &r.kind {
        InstFnKind::Free {
            name,
            subst,
            origins,
        } => InstKey {
            owner: r.owner.clone(),
            decl: name.id,
            args: vec![
                Canon::Fam(sym::TUPLE, canons(subst)),
                Canon::Fam(sym::VALUE, canons(origins)),
            ],
            methods: Vec::new(),
            is_fn: true,
        },
        InstFnKind::Method {
            data,
            name,
            subst,
            origins,
        } => InstKey {
            owner: r.owner.clone(),
            decl: name.id,
            args: vec![
                Canon::Fam(sym::TUPLE, canons(subst)),
                Canon::Fam(sym::VALUE, canons(origins)),
            ],
            methods: vec![data.id],
            is_fn: true,
        },
        InstFnKind::HostThunk { name } => InstKey {
            owner: format!("{}#h#{}", r.owner, name).into(),
            decl: sym::NIL,
            args: Vec::new(),
            methods: Vec::new(),
            is_fn: true,
        },
    }
}

impl Linker {
    /// Merge `modules` (in use order) into one [`Program`] — the
    /// load/link pass every composed world rides (the run chain's link
    /// step, the tests' lane equality probes). Every unit compiled on the
    /// one session interner, so ids pass through untouched.
    ///
    /// The merged record carries its EXPORTS: every unit's exported rows
    /// ride the merge (funcs, consts, type exports, the carried blocks —
    /// the whole
    /// [`ModuleExports`](rut_ir::program::ModuleExports)), in link order,
    /// no dedup (two units may export one name — `offers` keeps both, so
    /// do the exports). Names pass through (one session, one interner);
    /// fn locals rebase into the merged func table and interface rows
    /// re-key onto the merged iface table (a v27 re-export row's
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
                    .is_some_and(|f| f.code.is_empty() && f.host.is_none())
            })
        };
        let mut modules: Vec<Program> = modules;
        #[allow(clippy::unnecessary_sort_by)]
        // the plan's grep gate forbids the key-sorting method spelling here
        modules.sort_by(|a, b| is_stub_carrier(a).cmp(&is_stub_carrier(b))); // stable: false (bodies) first

        let boot = BOOT_LEN as usize;
        let mut out = Program {
            types: TypeTable::boot(),
            vtables: vec![vec![Vec::new(); boot]],
            disposal_impls: vec![vec![None; boot]],
            yield_slot: vec![vec![None; boot]],
            ..Default::default()
        };
        out.name = modules.first().map(|m| m.name.clone()).unwrap_or_default();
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
        let mut claim_ty: std::collections::HashMap<InstKey, TypeId> =
            std::collections::HashMap::new();
        // the ONE claim table (the claim-is-total law): a losing
        // instantiation mirror's pair → its claim's pair. Built here, in
        // the planning pass, flat — a row competes only under its own
        // canon key and the first claimer wins it, so a loser points
        // DIRECTLY at the winner (never a chain to follow), and the
        // sentinel scope is never a key (no row sits there). Every
        // family that leaves a module rides `redirect`, the table's one
        // lookup; the link's tail walk proves nothing it retired survived.
        let mut dead: std::collections::HashMap<TypeId, TypeId> = std::collections::HashMap::new();
        // the family-claim law's second claim table, beside the mirrors':
        // an anonymous structural row (a tuple, `?T`, `[T]`, `map<K, V>`,
        // `fn(..)`) has no owner, so its key is the ledger CANON alone —
        // equal structure is the whole identity. The same `dead` the
        // mirrors feed serves every reference (`redirect` needs no
        // second door).
        let mut claim_fam: std::collections::HashMap<Canon, TypeId> =
            std::collections::HashMap::new();
        let mut claim_fn: std::collections::HashMap<InstKey, u32> =
            std::collections::HashMap::new();
        let mut func_off_plan: u32 = 0;
        #[derive(Default)]
        struct ModulePlan {
            /// local fn id -> the claimed global fn id
            fn_redirect: std::collections::HashMap<u32, u32>,
            /// local fn ids whose bodies lose the claim and are dropped
            skip_fns: std::collections::HashSet<u32>,
            /// surviving local fn id -> its compacted position (the drop
            /// closes the gaps, so every reference renumbers through this)
            renumber: std::collections::HashMap<u32, u32>,
            appended: usize,
        }

        let mut plans: Vec<ModulePlan> = Vec::with_capacity(modules.len());
        let mut deferred_all: Vec<Vec<(InstKey, u32)>> = Vec::with_capacity(modules.len());
        for m in modules.iter() {
            // the instantiation-key canon is structural (`InstKey`/`Canon`):
            // boot rows by local, declared rows by `(scope, decl)`, mirrors by
            // `(base decl, args)`, family rows by `(tag, parts)` — the local
            // index of a minted row never enters the key, so copies collapse
            // onto the one-row law across modules and recompile rounds.
            let mut plan = ModulePlan::default();
            let mut won_claims: Vec<(InstKey, u32)> = Vec::new();
            let mut deferred_claims: Vec<(InstKey, u32)> = Vec::new();
            deferred_all.push(Vec::new());
            // the deferred claims: BODYLESS mirror stubs (the carried-member
            // law's request rows — an empty code word, where every compiled
            // body carries at least its implicit `Ret`) never steal a key
            // from a unit with the real body; a stub claims only what
            // NOTHING else claimed (checked after the walk)
            for r in &m.inst_types {
                let key = inst_ty_key(&m.types, r);
                match claim_ty.get(&key) {
                    Some(&g) => {
                        // the winner's own pair listed again is LIVE — only a
                        // DIFFERENT pair is a mirror; the pair dies here,
                        // once, for the whole program
                        if g != r.ty {
                            dead.insert(r.ty, g);
                        }
                    }
                    None => {
                        // the winner's pair IS the global pair (the id law:
                        // no rebase) — mirrors redirect onto it
                        claim_ty.insert(key, r.ty);
                    }
                }
            }
            claim_anonymous_rows(m, &mut claim_fam, &mut dead);
            for r in &m.inst_fns {
                let key = inst_fn_key(&m.types, r);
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

        // The claim's ONE lookup: an id leaves a module only through here
        // (the claim-is-total law) — a losing mirror's pair lands on its
        // claim. The table is flat by construction (a row competes only
        // under its own canon key, the first claimer wins it, so a loser
        // points directly at the winner).
        let redirect = |id: TypeId| -> TypeId { dead.get(&id).copied().unwrap_or(id) };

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
        // Mapped trait name -> global trait id. A trait bound as an foreign
        // and declared in its owner are ONE trait — dedup by id keeps
        // every module's `IfaceObj` ids and slots pointing at the same
        // global trait.
        let mut global_trait: std::collections::HashMap<(rut_ir::IdentId, Vec<Canon>), u32> =
            std::collections::HashMap::new();
        // global slot index: (global trait id, method) -> global slot
        let mut global_slot: std::collections::HashMap<(u32, u32), u32> =
            std::collections::HashMap::new();
        let mut tmaps: Vec<Vec<u32>> = Vec::with_capacity(modules.len());
        for m in modules.iter() {
            // method signatures carry type pairs: the claim redirect applies
            // (a mirror row's structural key lands on the claim), everything
            // else is already its global pair
            let cmap = |id: TypeId| -> TypeId { redirect(id) };
            let mut tmap: Vec<u32> = Vec::with_capacity(m.ifaces.len());
            for tr in m.ifaces.iter() {
                let key = (
                    tr.base,
                    tr.args
                        .iter()
                        .map(|&a| canon(&m.types, a))
                        .collect::<Vec<_>>(),
                );
                let gid = match global_trait.get(&key) {
                    Some(&g) => {
                        // one trait everywhere: the copies must agree on the
                        // member set (the slot layout hangs off it). Method
                        // SIGNATURES may differ in packed-id spelling (a
                        // consumer's copy normalizes trait-object types), so
                        // the check is count + names — raw id equality.
                        let prev = &out.ifaces[g as usize];
                        let same = prev.methods.len() == tr.methods.len()
                            && prev
                                .methods
                                .iter()
                                .zip(tr.methods.iter())
                                .all(|(a, b)| a.name == b.name && a.is_async == b.is_async);
                        if !same {
                            return Err(LinkError(format!(
                                "link: interface `{}` has different members across modules",
                                tr.name.text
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
                                name: tm.name.clone(),
                                params: tm.params.iter().map(|&p| cmap(p)).collect(),
                                ret: cmap(tm.ret),
                                is_async: tm.is_async,
                            })
                            .collect();
                        for meth in 0..methods.len() as u32 {
                            global_slot.insert((g, meth), out.iface_slots.len() as u32);
                            out.iface_slots.push((g, meth));
                        }
                        out.ifaces.push(IfaceDesc {
                            name: tr.name.clone(),
                            base: tr.base,
                            args: tr.args.iter().map(|&a| cmap(a)).collect(),
                            generics: tr.generics,
                            methods,
                        });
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
        // The rows mount with their ids (one session interner), re-key
        // their `IfaceObj` leaves through the global trait table, and
        // follow the one claim redirect — a mirror's spelling maps to the
        // claiming row's pair — and land verbatim otherwise: a module's
        // ids ARE the linked program's ids.
        for own_pass in [true, false] {
            for (mi, m) in modules.iter().enumerate() {
                let tm = |id: u32| -> u32 { tmaps[mi].get(id as usize).copied().unwrap_or(id) };
                let map = |id: TypeId| -> TypeId { redirect(id) };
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
                            name: t.name.clone(),
                            inst: t.inst.as_ref().map(|inst| rut_ir::types::Inst {
                                base: map(inst.base),
                                args: inst.args.iter().map(|&a| map(a)).collect(),
                            }),
                            kind: remap_kind(&t.kind, &map, &tm),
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
        // one disposal row per mounted type. The yield table grows the same
        // way, and also to what the units bring (a unit sizes its table to
        // its own mounted rows, so for a real compile the max IS the
        // mounted shape): the merge below aims each carried row at its
        // global spot, dropping what no mounted row receives.
        out.vtables.resize(out.types.blocks.len(), Vec::new());
        out.disposal_impls
            .resize(out.types.blocks.len(), Vec::new());
        out.yield_slot.resize(out.types.blocks.len(), Vec::new());
        for s in 0..out.types.blocks.len() {
            let n = out.types.blocks[s].as_ref().map_or(0, |b| b.rows.len());
            let yield_n = modules
                .iter()
                .filter_map(|m| m.yield_slot.get(s).map(Vec::len))
                .max()
                .unwrap_or(0)
                .max(n);
            if out.vtables[s].len() < n {
                out.vtables[s].resize(n, Vec::new());
            }
            if out.disposal_impls[s].len() < n {
                out.disposal_impls[s].resize(n, None);
            }
            if out.yield_slot[s].len() < yield_n {
                out.yield_slot[s].resize(yield_n, None);
            }
        }

        // the merged instantiation ledger: every row, with its ids mapped to
        // the global tables — the linked program documents the
        // instantiations it ships, the same wire rows a consumer's requests
        // resolve against
        let mut out_types_ledger = Vec::new();
        let mut out_fns_ledger = Vec::new();
        // the merged ledger's one-pair-one-row rule: a pair this link
        // already emitted (the winner's own pair listed again) is the same
        // row twice — skip it, exactly like a losing mirror
        let mut emitted_pairs: std::collections::HashSet<TypeId> = std::collections::HashSet::new();

        for (mi, (mut m, plan)) in modules.into_iter().zip(plans).enumerate() {
            let nfuncs = plan.appended as u32;
            let nconsts = m.consts.len() as u32;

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
            let map = |id: TypeId| -> TypeId { redirect(id) };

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
                    let g = redirect(tid);
                    let (gs, gl) = (g.scope_id() as usize, g.local_id() as usize);
                    let Some(row) = out.vtables.get_mut(gs).and_then(|rows| rows.get_mut(gl))
                    else {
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
                    let g = redirect(tid);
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
                let gi = redirect(ty);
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
                let mapped = AsyncRow {
                    kind: r.kind,
                    key: r.key.iter().map(|&t| map(t)).collect(),
                    frame_ty: map(r.frame_ty),
                    ckpt_ty: map(r.ckpt_ty),
                    fut_ty: map(r.fut_ty),
                };
                if !out
                    .async_rows
                    .iter()
                    .any(|o| o.kind == mapped.kind && o.key == mapped.key)
                {
                    out.async_rows.push(mapped);
                }
            }
            // per-type yield slots — the same per-scope merge the disposal rows take
            // (first writer wins). The slot is NOT a type id — it indexes the module's
            // OWN iface enumeration, the vocabulary link re-lays everywhere else (the
            // vtable fills above, the CallI operands): `sm` aims it at the global
            // slot; the frame type moves through `map`.
            for (s, per_ty) in m.yield_slot.iter().enumerate() {
                for (l, &slot) in per_ty.iter().enumerate() {
                    let Some(slot) = slot else { continue };
                    let ty = map(rut_ir::TypeId::pack(s as rut_ir::ScopeId, l as u32));
                    if let Some(row) = out
                        .yield_slot
                        .get_mut(ty.scope_id() as usize)
                        .and_then(|rows| rows.get_mut(ty.local_id() as usize))
                    {
                        if row.is_none() {
                            *row = Some(sm(slot));
                        }
                    }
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
                    name: f.name,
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
                    host: f.host.clone(),
                });
            }

            for r in m.inst_types {
                // a mirror row that lost the claim remaps onto the claiming
                // copy — re-emitting it would duplicate the row (same key,
                // same id), and a later pass over this binary would treat
                // the pair as a fresh collision. One instantiation, one row.
                if redirect(r.ty) != r.ty {
                    continue;
                }
                // a repeat of a pair this link already emitted is the same
                // row twice (the winner's own pair listed again) — one
                // instantiation, one row, whichever list spelled it
                if !emitted_pairs.insert(r.ty) {
                    continue;
                }
                // the template window's rows (v22) die here too: their
                // arguments spell `#<param>` placeholder rows — inert keys
                // that would otherwise ride the merged ledger
                if m.templates
                    .iter()
                    .any(|t| r.args.first().is_some_and(|&a| t.param_rows.contains(&a)))
                {
                    continue;
                }
                out_types_ledger.push(InstTy {
                    owner: r.owner,
                    decl: r.decl,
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
                        name,
                        subst: subst.iter().map(|&t| map(t)).collect(),
                        origins: origins.iter().map(|&t| map(t)).collect(),
                    },
                    InstFnKind::Method {
                        data,
                        name,
                        subst,
                        origins,
                    } => InstFnKind::Method {
                        data,
                        name,
                        subst: subst.iter().map(|&t| map(t)).collect(),
                        origins: origins.iter().map(|&t| map(t)).collect(),
                    },
                    InstFnKind::HostThunk { name } => InstFnKind::HostThunk { name },
                };
                out_fns_ledger.push(InstFn {
                    owner: r.owner,
                    kind,
                    fid: map_func(r.fid),
                });
            }

            // the merged exports (the honest record): every unit's exported
            // rows ride the merge, in link order, no dedup — the offer
            // table keeps two units' shared name, and so do the exports.
            // Each family rebases its ids into the record's own vocabularies:
            // names pass through (one session, one interner); fn locals
            // rebase into the
            // merged func table (a v27 re-export row's declaring-unit pair
            // is consumed by the rebase — the row spells the global id, no
            // scope); every type id rides the claim table (a losing
            // mirror's pair lands on its claim — the claim-is-total law),
            // and a scope re-shipped by several units' exports mounts once
            // (first writer wins, the same one-block-per-scope law the
            // table speaks). Inherent method locals ride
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
                            name: t.name.clone(),
                            // the instantiation base and arguments ride the
                            // claim table like the kind's ids (a losing
                            // mirror's pair lands on its claim)
                            inst: t.inst.as_ref().map(|inst| rut_ir::types::Inst {
                                base: redirect(inst.base),
                                args: inst.args.iter().map(|&a| redirect(a)).collect(),
                            }),
                            // names ride verbatim; the pair ids inside ride
                            // the claim table (a losing mirror's pair lands
                            // on its claim). `IfaceObj` refs are the
                            // exception: they re-lay through the global
                            // iface table (`tm`), the table the merged iface
                            // rows are re-keyed to
                            kind: remap_kind(&t.kind, &redirect, &tm),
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
                    name: f.name.clone(),
                    module: f.module.clone(),
                    params: f.params.iter().map(|&t| redirect(t)).collect(),
                    ret: redirect(f.ret),
                    local,
                    scope: None,
                    is_async: f.is_async,
                    host: f.host.clone(),
                    type_params: f.type_params,
                    gated: f.gated,
                    linkage: f.linkage,
                });
            }
            for c in &m.exports.consts {
                out.exports.consts.push(ExportedConst {
                    name: c.name.clone(),
                    module: c.module.clone(),
                    ty: redirect(c.ty),
                    bits: c.bits,
                });
            }
            for t in &m.exports.type_exports {
                // the (scope, local) pair is the row's packed identity: an
                // ordinary row's `None` reads as "the exporter's own
                // scope", which a union of units leaves ambiguous — the
                // unit's own scope is spelled out, and the pair rides the
                // claim table like every id, exactly like a re-export row's
                let pair = redirect(TypeId::pack(t.scope.unwrap_or(m.scope), t.local));
                out.exports.type_exports.push(ExportedType {
                    name: t.name.clone(),
                    module: t.module.clone(),
                    local: pair.local_id(),
                    is_generic: t.is_generic,
                    params: t.params.clone(),
                    scope: Some(pair.scope_id()),
                    owner: t.owner.clone(),
                    impls: t.impls.iter().map(|&i| redirect(i)).collect(),
                    gated: t.gated,
                    linkage: t.linkage,
                });
            }
            for g in &m.exports.fn_generics {
                out.exports.fn_generics.push(ExportedGenericFn {
                    name: g.name.clone(),
                    module: g.module.clone(),
                    params: g.params.clone(),
                    args: g.args.iter().map(|&t| redirect(t)).collect(),
                    ret: redirect(g.ret),
                    owner: g.owner.clone(),
                    gated: g.gated,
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
                    name: t.name.clone(),
                    base: t.base,
                    args: t.args.iter().map(|&a| redirect(a)).collect(),
                    generics: t.generics,
                    methods: t
                        .methods
                        .iter()
                        .map(|meth| IfaceMethod {
                            name: meth.name.clone(),
                            params: meth.params.iter().map(|&p| redirect(p)).collect(),
                            ret: redirect(meth.ret),
                            is_async: meth.is_async,
                        })
                        .collect(),
                });
            }
            for ih in &m.exports.inherents {
                out.exports.inherents.push(ExportedInherent {
                    target: redirect(ih.target),
                    methods: ih
                        .methods
                        .iter()
                        .map(|meth| ExportedMethod {
                            name: meth.name.clone(),
                            params: meth.params.iter().map(|&p| redirect(p)).collect(),
                            ret: redirect(meth.ret),
                            local: meth.local,
                            generics: meth.generics.clone(),
                            marker: meth.marker,
                        })
                        .collect(),
                });
            }
            // offers: function ids
            for (n, fid) in m.offers {
                out.offers.push((n, map_func(fid)));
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
                        .map(|d| d.name.text.to_string())
                        .unwrap_or_else(|| format!("#{iface}"));
                    let mname = out
                        .iface_slots
                        .get(slot)
                        .and_then(|&(_, m)| {
                            out.ifaces.get(iface as usize).and_then(|d| {
                                d.methods.get(m as usize).map(|mm| mm.name.text.as_ref())
                            })
                        })
                        .unwrap_or("?");
                    return Err(LinkError(format!(
                    "declared `{tname}` as `{iname}`, but the fill for member `{mname}` (slot {slot}) is missing — the fill and the declaration must agree; recompile the unit"
                )));
                }
            }
        }

        out.inst_types = out_types_ledger;
        out.inst_fns = out_fns_ledger;

        // the claim-is-total law's proof: no pair the claim retired survives
        // in the linked program. The first survivor names its site — the
        // row family that must ride the claim table. It dies here at link,
        // loudly, never at first dispatch (the declared-fill completeness
        // check's shape, one law later).
        claim_is_total(&out, &dead)?;

        // the linked program is the executable artifact — finish it here,
        // at the merge's end (the machine's tables, computed once)
        out.finish();
        Ok(out)
    }
}

/// The family-claim law: every anonymous structural row of the module competes
/// under its ledger canon — the first module in link order claims, a later copy
/// dies into the SAME `dead` the mirrors feed (`redirect` needs no second door).
/// A declared row, an identity-bearing engine row and a template's row never compete.
fn claim_anonymous_rows(
    m: &Program,
    claim: &mut std::collections::HashMap<Canon, TypeId>,
    dead: &mut std::collections::HashMap<TypeId, TypeId>,
) {
    for (s, block) in m.types.blocks.iter().enumerate() {
        let Some(block) = block else { continue };
        if s == rut_ir::id::BOOT_SCOPE as usize {
            continue;
        }
        for l in 0..block.rows.len() as u32 {
            let id = TypeId::pack(s as rut_ir::ScopeId, l);
            let key = canon(&m.types, id);
            if !key.is_anonymous_family() || key.names_placeholder() {
                continue;
            }
            match claim.get(&key) {
                Some(&g) => {
                    if g != id {
                        dead.insert(id, g);
                    }
                }
                None => {
                    claim.insert(key, id);
                }
            }
        }
    }
}

/// The claim-is-total law's tail check: walk every type id the linked
/// program carries; the first one still in the claim's table is a
/// leak — some row family skipped the claim.
pub(crate) fn claim_is_total(
    prog: &Program,
    dead: &std::collections::HashMap<TypeId, TypeId>,
) -> Result<(), LinkError> {
    let mut survivor = None;
    prog.for_each_type_id(&mut |site, id| {
        if survivor.is_none() && dead.contains_key(&id) {
            survivor = Some((site, id));
        }
    });
    match survivor {
        None => Ok(()),
        Some((site, id)) => {
            let name = if prog.types.try_type_at(id).is_some() {
                prog.type_name(id).to_string()
            } else {
                format!("#{id}")
            };
            Err(LinkError(format!(
                "`{site}` carries type id {id} ({name}) — a losing \
                 instantiation mirror's pair survived the claim; the row family \
                 must ride the claim table"
            )))
        }
    }
}

/// Remap the ids inside a type descriptor. Names pass through (one
/// session, one interner); `tm` maps a module-local trait id to the
/// global one (`TyKind::IfaceObj` carries a trait id, not a
/// `TypeId`).
fn remap_kind(kind: &TyKind, map: &impl Fn(TypeId) -> TypeId, tm: &impl Fn(u32) -> u32) -> TyKind {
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
            members: members.clone(),
        },
        TyKind::Struct { fields } => TyKind::Struct {
            fields: fields
                .iter()
                .map(|f| rut_ir::types::FieldInfo {
                    name: f.name.clone(),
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
                    name: f.name.clone(),
                    ty: map(f.ty),
                    vis: f.vis,
                    is_const: f.is_const,
                })
                .collect(),
        },
        TyKind::IfaceObj {
            iface_id,
            base,
            args,
        } => TyKind::IfaceObj {
            iface_id: tm(*iface_id),
            base: *base,
            args: args.iter().map(|&a| map(a)).collect(),
        },
        TyKind::Fn { params, ret } => TyKind::Fn {
            params: params.iter().map(|&p| map(p)).collect(),
            ret: map(*ret),
        },
        TyKind::Opt { elem } => TyKind::Opt { elem: map(*elem) },
        TyKind::Param { name } => TyKind::Param { name: name.clone() },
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
    // the type-id operands ride rut-ir's ONE table of which ops carry
    // one (`Op::map_type_ids`); the fn-id, slot and const-offset
    // vocabularies stay here, and the wildcard covers only id-free ops
    let op = op.map_type_ids(&mut |t| map(t));
    match op {
        Op::Const { dst, k } => Op::Const {
            dst,
            k: k + const_off,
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

// (the duplicate-(trait, type)-impl link error died with the old
// registrations — conformance is declared now, a type's head carries
// its impl list once)
