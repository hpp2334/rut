//! Link — merge module binaries into one program.
//!
//! At rest every module's `TypeId`s, function ids, trait ids and trait
//! slots are module-local. Linking rebases them into the global tables:
//! all modules share the same fixed **boot type prefix** (`TypeTable::boot`),
//! and each module's remaining types are appended after it. Function ids
//! and const-pool indices are offset; every `TypeId` reachable from a
//! type, trait, const, function or op is remapped ("`typeid T`
//! constants are re-based with everything else").
//!
//! **Interface ids are global, not offset**: an interface bound as an
//! extern in one module and declared in another is ONE interface — the merged
//! table dedups by (mapped) name, so every module's `IfaceObj` ids and
//! interface-method slots land on the same global interface.
//! Interface-method slots re-lay through the merged table's enumeration.
//!
//! Impl registrations (`surface.impls`) merge here too: a duplicate
//! `(trait, type)` pair — unobservable per-module, since trait impls may
//! live in any module — is a link error. Vtable fills for
//! types a module merely *uses* merge into the owner module's row, so an
//! impl registered in any module reaches every call site.
//!
//! This pass is pure data — nothing runs — and is the compile/link half;
//! cyclic uses stay the loader's concern.
//!
//! The stage split: this module is the mechanical `link` half — scope
//! resolution (`rebase`), relocation and merge (arithmetic only, no type
//! knowledge, no codegen). The semantic work — template
//! monomorphization, the instantiation-ledger lookups, the
//! repr-dependent refolds — is the `instantiate` stage's (the driver's
//! consumer-side codegen, `rut-driver`'s graph lane), and the final
//! sanity pass after link is the `verify` stage (the load gate,
//! `rut-vm`'s `verify`).

use crate::binary::{
    ConstVal, FuncCode, IfaceDesc, IfaceMethod, InstFn, InstFnKind, InstTy, Program, SurfaceConst,
    SurfaceFn, SurfaceGenericFn, SurfaceIface, SurfaceInherent, SurfaceMethod, SurfaceType,
};
use crate::ops::Op;
use crate::sym::IdentId;
use crate::types::{RutType, TyKind, TypeId, TypeTable};

/// A link failure — a load error, never a runtime trap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkError(pub String);

impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl std::error::Error for LinkError {}

/// Flatten a single module's packed `(scope, local)` ids into dense global
/// ids — the form the VM and the binary carry. Infallible: with one module
/// there is nothing to resolve across scopes.
pub fn flatten(prog: Program) -> Program {
    link(vec![prog]).expect("flatten: single-module link cannot fail")
}

// ---- load-time rebase (the compiled-bundle mount) ----
//
// A decoded `.rutc` carries its compiler-emitted packed `(scope, local)`
// ids verbatim, but NOT the type table's scope bookkeeping (`packed`,
// `scope`, `scope_base` — the wire's surface section carries the same
// blocks, so the loader rebuilds the bookkeeping from it). A mount
// assigns the program a fresh scope and rewrites every scope half
// through a map; boot ids are global by construction and pass through.

/// Walk every packed `TypeId` a program carries: the type table's
/// descriptors, trait methods, consts, function signatures and op
/// operands, the surface rows, and the instantiation ledger. The scope
/// halves of these ids are the foreign references a rebase must rewrite.
fn walk_type_ids(prog: &Program, f: &mut impl FnMut(TypeId)) {
    fn kind(kind: &TyKind, f: &mut impl FnMut(TypeId)) {
        match kind {
            TyKind::Nil
            | TyKind::Prim(_)
            | TyKind::Str
            | TyKind::Bytes
            | TyKind::Opaque
            | TyKind::Enum { .. }
            | TyKind::IfaceObj { .. } => {}
            // the poison row (unreachable in clean runs — nothing mints
            // `Err` yet): carries no ids, nothing to walk
            TyKind::Err => {}
            TyKind::Array { elem } | TyKind::Opt { elem } => f(*elem),
            TyKind::Map { key, val } => {
                f(*key);
                f(*val);
            }
            TyKind::Data { fields } => {
                for fl in fields {
                    f(fl.ty);
                }
            }
            TyKind::Fn { params, ret } => {
                for p in params {
                    f(*p);
                }
                f(*ret);
            }
        }
    }
    // op operands that carry a TypeId — the read-only twin of `remap_op`'s
    // type arms (func ids are walked separately below)
    fn op_tys(op: &Op, f: &mut impl FnMut(TypeId)) {
        match op {
            Op::NewCell { ty, .. }
            | Op::MakeRecord { ty, .. }
            | Op::Own { ty, .. }
            | Op::MakeOpt { ty, .. }
            | Op::WeakNew { ty, .. }
            | Op::DecodeUtf8 { ty, .. }
            | Op::ArrNew { ty, .. }
            | Op::ArrLit { ty, .. }
            | Op::EnumNew { ty, .. }
            | Op::Unbox { ty, .. }
            | Op::Box { ty, .. } => f(*ty),
            _ => {}
        }
    }
    let mut id = |t: TypeId| f(t);
    for t in &prog.types.types {
        kind(&t.kind, &mut id);
    }
    for tr in &prog.ifaces {
        for m in &tr.methods {
            for &p in &m.params {
                id(p);
            }
            id(m.ret);
        }
    }
    for c in &prog.consts {
        if let ConstVal::TypeId(t) = c {
            id(*t);
        }
    }
    for fc in &prog.funcs {
        for &p in &fc.params {
            id(p);
        }
        id(fc.ret);
        for &r in &fc.regs {
            id(r);
        }
        for op in &fc.code {
            op_tys(op, &mut id);
        }
    }
    let s = &prog.surface;
    for f in &s.funcs {
        for &p in &f.params {
            id(p);
        }
        id(f.ret);
    }
    for c in &s.consts {
        id(c.ty);
    }
    for t in &s.types {
        kind(&t.kind, &mut id);
    }
    for t in &s.type_exports {
        for &imp in &t.impls {
            id(imp);
        }
    }
    for &(ty, _) in &prog.type_impls {
        id(ty);
    }
    for ih in &s.inherents {
        id(ih.target);
        for m in &ih.methods {
            for &p in &m.params {
                id(p);
            }
            id(m.ret);
        }
    }
    for t in &s.ifaces {
        for m in &t.methods {
            for &p in &m.params {
                id(p);
            }
            id(m.ret);
        }
    }
    for g in &s.fn_generics {
        for &a in &g.args {
            id(a);
        }
        id(g.ret);
    }
    for r in &prog.inst_types {
        for &a in &r.args {
            id(a);
        }
        id(r.ty);
    }
    for r in &prog.inst_fns {
        match &r.kind {
            InstFnKind::Free { subst, origins, .. } | InstFnKind::Method { subst, origins, .. } => {
                for v in [subst, origins] {
                    for &t in v {
                        id(t);
                    }
                }
            }
            InstFnKind::HostThunk { .. } => {}
        }
    }
    // the template window (v22): the placeholder param rows spell the
    // exporter's own scope exactly like every other carried id — a
    // rebase that misses them leaves the rows dangling in the merged
    // world, and the materialization's substitution then matches
    // nothing (every body materializes unsubstituted)
    for t in &prog.templates {
        for &p in &t.param_rows {
            id(p);
        }
    }
    for s in &prog.template_stubs {
        id(s.param);
    }
}

/// The scope ids a program's packed ids reference, boot excluded: its
/// own block plus every used (foreign) block. `types` and the surface
/// carry the block keys directly; ops and descriptors carry them in id
/// halves — including function references, whose scope half names the
/// exporting module.
pub fn foreign_scopes(prog: &Program) -> std::collections::BTreeSet<crate::id::ScopeId> {
    let mut out = std::collections::BTreeSet::new();
    let mut push = |t: TypeId| {
        let s = crate::id::scope_of(t);
        if s != crate::id::BOOT_SCOPE {
            out.insert(s);
        }
    };
    walk_type_ids(prog, &mut push);
    for &(s, _) in &prog.surface.scope_blocks {
        if s != crate::id::BOOT_SCOPE {
            out.insert(s);
        }
    }
    for t in &prog.surface.type_exports {
        if let Some(s) = t.scope {
            if s != crate::id::BOOT_SCOPE {
                out.insert(s);
            }
        }
    }
    // v27: a `pub use` re-export fn row names its DECLARING unit's
    // scope — the bundle must carry (and the consumer must ensure) that
    // unit even when no type block or call operand of this program
    // references it
    for f in &prog.surface.funcs {
        if let Some(s) = f.scope {
            if s != crate::id::BOOT_SCOPE {
                out.insert(s);
            }
        }
    }
    for fc in &prog.funcs {
        for op in &fc.code {
            match op {
                Op::Call { func, .. } | Op::MakeClosure { func, .. } => {
                    let s = crate::id::scope_of(*func);
                    if s != crate::id::BOOT_SCOPE {
                        out.insert(s);
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// The scope a (packed) program interns its own types into: the LAST
/// scope block the surface carries — the own block always closes the
/// list (the surface builder appends it after every used block), which
/// stays unambiguous even when blocks are empty (a pkg with no own
/// types ties every offset at the boot line, where an offset rule
/// could only guess).
pub fn own_scope(prog: &Program) -> Option<crate::id::ScopeId> {
    prog.surface
        .scope_blocks
        .iter()
        .rev()
        .find(|&&(s, _)| s != crate::id::BOOT_SCOPE)
        .map(|&(s, _)| s)
}

/// Rewrite every packed `(scope, local)` id's scope half through `map`
/// (boot ids pass through — they are global by construction), and
/// rebuild the type table's packed bookkeeping from the carried surface
/// blocks: `packed = true`, the program's scope, and each block's dense
/// base. A decoded program needs exactly this — the wire carries the
/// ids and the blocks but not the bookkeeping — and a mount calls it
/// once with the pack-time → load-time scope map. Dense (post-link)
/// programs must not be rebased: their ids are not scope-qualified.
pub fn rebase(
    mut prog: Program,
    map: &impl Fn(crate::id::ScopeId) -> crate::id::ScopeId,
) -> Program {
    // the own scope, read from the PACK-TIME blocks before any rewrite:
    // the block ids remap below, and the own scope must map exactly once
    let own_pack = own_scope(&prog);
    let rb_t = |t: TypeId| -> TypeId {
        let s = crate::id::scope_of(t);
        if s == crate::id::BOOT_SCOPE {
            t
        } else {
            crate::id::pack(map(s), crate::id::local_of(t))
        }
    };
    let rb_f = |fid: u32| -> u32 {
        let s = crate::id::scope_of(fid);
        if s == crate::id::BOOT_SCOPE {
            fid
        } else {
            crate::id::pack(map(s), crate::id::local_of(fid))
        }
    };
    let nm = |n: IdentId| n;
    let tm = |t: u32| t;
    for t in prog.types.types.iter_mut() {
        t.kind = remap_kind(&t.kind, &rb_t, &nm, &tm);
    }
    for tr in prog.ifaces.iter_mut() {
        for m in tr.methods.iter_mut() {
            m.params = m.params.iter().map(|&p| rb_t(p)).collect();
            m.ret = rb_t(m.ret);
        }
    }
    for c in prog.consts.iter_mut() {
        if let ConstVal::TypeId(t) = c {
            *t = rb_t(*t);
        }
    }
    for fc in prog.funcs.iter_mut() {
        fc.params = fc.params.iter().map(|&p| rb_t(p)).collect();
        fc.ret = rb_t(fc.ret);
        fc.regs = fc.regs.iter().map(|&r| rb_t(r)).collect();
        fc.code = std::mem::take(&mut fc.code)
            .into_iter()
            .map(|op| remap_op(op, &rb_t, &rb_f, &tm, 0))
            .collect();
    }
    // dense module-local tables (vtables, disposal rows, exports, trait
    // slots) carry no scope halves — link rebases them by position
    let s = &mut prog.surface;
    for f in s.funcs.iter_mut() {
        f.params = f.params.iter().map(|&p| rb_t(p)).collect();
        f.ret = rb_t(f.ret);
        // v27: a re-export row's declaring-unit scope rebases like every
        // carried id — an un-remapped scope would resolve against the
        // wrong unit's function base at link
        f.scope = f.scope.map(&map);
    }
    for c in s.consts.iter_mut() {
        c.ty = rb_t(c.ty);
    }
    for t in s.types.iter_mut() {
        t.kind = remap_kind(&t.kind, &rb_t, &nm, &tm);
    }
    // the bookkeeping REBUILDS from the (remapped) blocks: clear any
    // rows an earlier rebase left behind first — a program can rebase
    // twice (a mount-time namespace shift, then the graph's load-time
    // map), and a stale row above the final blocks would change the
    // encoded shape without changing a single id
    prog.types.scope_base.clear();
    for &(scope, off) in &s.scope_blocks {
        let mapped = if scope == crate::id::BOOT_SCOPE {
            scope
        } else {
            map(scope)
        };
        set_scope_base(&mut prog.types, mapped, off);
    } // the surface's own block ids rewrite to the load-time scopes: a
      // consumer registers the carried descriptors under THESE scopes and
      // binds exports at `(its dep scope, local)` — the halves must agree
    let remapped: Vec<(crate::id::ScopeId, u32)> = s
        .scope_blocks
        .iter()
        .map(|&(scope, off)| {
            (
                if scope == crate::id::BOOT_SCOPE {
                    scope
                } else {
                    map(scope)
                },
                off,
            )
        })
        .collect();
    s.scope_blocks = remapped;
    // the inherent rows rebase like every surface row: targets and method
    // signatures are scope-qualified ids — a decoded program's carried
    // rows spell their PACK-time scopes, and an un-remapped target
    // would densify against whatever program happens to own that
    // number at load (the consumer's own block, most confusingly)
    for ih in s.inherents.iter_mut() {
        ih.target = rb_t(ih.target);
        for m in ih.methods.iter_mut() {
            m.params = m.params.iter().map(|&p| rb_t(p)).collect();
            m.ret = rb_t(m.ret);
        }
    }
    // interface decls and exported generic fns: same law — their carried
    // signatures are scope-qualified ids the consumer's table must
    // densify through THIS program's load-time scopes
    for t in s.ifaces.iter_mut() {
        for m in t.methods.iter_mut() {
            m.params = m.params.iter().map(|&p| rb_t(p)).collect();
            m.ret = rb_t(m.ret);
        }
    }
    for g in s.fn_generics.iter_mut() {
        g.args = g.args.iter().map(|&a| rb_t(a)).collect();
        g.ret = rb_t(g.ret);
    }
    for t in s.type_exports.iter_mut() {
        t.scope = t.scope.map(&map);
        for imp in t.impls.iter_mut() {
            *imp = rb_t(*imp);
        }
    }
    for pair in prog.type_impls.iter_mut() {
        pair.0 = rb_t(pair.0);
    }
    for r in prog.inst_types.iter_mut() {
        r.args = r.args.iter().map(|&a| rb_t(a)).collect();
        r.ty = rb_t(r.ty);
    }
    for r in prog.inst_fns.iter_mut() {
        match &mut r.kind {
            InstFnKind::Free { subst, origins, .. } | InstFnKind::Method { subst, origins, .. } => {
                for v in [subst, origins] {
                    for t in v.iter_mut() {
                        *t = rb_t(*t);
                    }
                }
            }
            InstFnKind::HostThunk { .. } => {}
        }
    }
    // the template window (v22): the placeholder param rows and the
    // bound-member stubs' param rows are scope-qualified carried ids —
    // an un-remapped row dangles in the merged world and the
    // materialization's substitution matches nothing (see
    // `walk_type_ids`' template arm)
    for t in prog.templates.iter_mut() {
        for p in t.param_rows.iter_mut() {
            *p = rb_t(*p);
        }
    }
    for s in prog.template_stubs.iter_mut() {
        s.param = rb_t(s.param);
    }
    // a decoded program's `scope` field is unset (the wire carries the
    // ids and the blocks, not the field) — the own scope came from the
    // carried blocks, read before the block ids rewrote
    let own = own_pack.unwrap_or(prog.scope);
    prog.scope = map(own);
    // the packed bookkeeping: the carried blocks are local offsets from
    // the boot prefix, so each block's dense base is boot_len + offset
    let boot_len = crate::types::TypeTable::boot().types.len() as u32;
    prog.types.packed = true;
    prog.types.boot_len = boot_len;
    prog.types.scope = prog.scope;
    prog
}

/// Grow `scope_base` to fit `scope` and record the block's dense base.
fn set_scope_base(tt: &mut TypeTable, scope: crate::id::ScopeId, off: u32) {
    let boot_len = TypeTable::boot().types.len() as u32;
    let need = scope as usize + 1;
    if tt.scope_base.len() < need {
        tt.scope_base.resize(need, 0);
    }
    tt.scope_base[scope as usize] = boot_len + off;
}

/// Merge `modules` (in use order) into one [`Program`] — the
/// load/link pass every composed world rides (the run chain's link
/// step, the tests' lane equality probes).
///
/// The merged record carries its SURFACE: every unit's exported rows
/// ride the merge (funcs, consts, type exports, the carried blocks —
/// the whole [`Surface`](crate::binary::Surface)), rebased into the
/// record's own vocabularies and concatenated in link order, no dedup
/// (two units may export one name — `exports` keeps both, so does the
/// surface). Names re-intern into the merged interner; fn locals
/// rebase into the merged func table and interface rows re-key onto
/// the merged iface table (a v27 re-export row's
/// declaring-unit pair is consumed by the rebase — the row spells the
/// global id); type ids keep the units' packed `(scope, local)`
/// spellings, which the carried `scope_blocks` (offsets shifted into
/// the concatenated descriptors) keep resolvable — the one vocabulary
/// the wire validates. A consumer reads a linked program's exported
/// names straight off [`Program::surface`](crate::binary::Program::surface).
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

    let boot = boot_len();
    let mut out = Program {
        types: TypeTable::boot(),
        vtables: vec![Vec::new(); boot],
        disposal_impls: vec![None; boot],
        ..Default::default()
    };
    out.name = modules.first().map(|m| m.name.clone()).unwrap_or_default();

    // ---- planning pass: the owner-anchored instantiation ledger ----
    //
    // Instantiation is owned by the declaring package; the rows each
    // module carries for a foreign-owned instantiation are MIRRORS. The
    // first module in link order claims a key; every later mirror
    // redirects onto the claim — type rows remap to the claimed global
    // id (ONE `Vec<i64>` program-wide), and duplicate instantiation
    // functions are dropped entirely, their references remapped (the
    // binary ships one copy). The pass pre-computes the per-module
    // plans AND the cumulative bases, so the emission pass — which
    // skips dropped functions — offsets every later module correctly.
    // Every scope's FINAL linked type base, known before any claims: a
    // block's position depends only on the tables' own-row counts, so
    // one sweep fixes the map for the whole link — including the
    // FORWARD references a reseeded owner carries (its seeded bodies
    // spell the requesters' `(scope, local)` ids, and post-order emits
    // the owner BEFORE the requesters, whose blocks the incremental
    // walk has not reached yet).
    let mut final_type_base: std::collections::HashMap<crate::id::ScopeId, u32> =
        std::collections::HashMap::new();
    final_type_base.insert(crate::id::BOOT_SCOPE, 0);
    {
        let mut cursor = out.types.types.len() as u32;
        // the scopes a reseed STAGED rows under (the IR lane's phase B
        // pushes the requester's descriptor rows into the owner's table
        // beneath the requester's own scope number): no module owns that
        // scope, so the plain own-scope sweep would leave it baseless
        // and every staged or minted id spelling it would fall back to
        // base 0 — the boot prefix. The staged rows are copied inside
        // the staging module's segment at the staged block's offset; its
        // merged base is that offset.
        let owned: std::collections::HashSet<crate::id::ScopeId> =
            modules.iter().map(|m| m.types.scope).collect();
        let mut staged: Vec<(crate::id::ScopeId, u32)> = Vec::new();
        for m in modules.iter() {
            let packed = m.types.packed;
            let m_boot = if packed {
                m.types.boot_len
            } else {
                boot as u32
            };
            let own_base = if packed {
                m.types
                    .scope_base
                    .get(m.types.scope as usize)
                    .copied()
                    .unwrap_or(m_boot)
            } else {
                m_boot
            };
            if packed {
                final_type_base.insert(m.types.scope, cursor);
                for (s, &b) in m.types.scope_base.iter().enumerate() {
                    let s = s as crate::id::ScopeId;
                    if s == crate::id::BOOT_SCOPE
                        || s == m.types.scope
                        || b == 0
                        || b <= own_base
                        || owned.contains(&s)
                        || final_type_base.contains_key(&s)
                    {
                        continue;
                    }
                    staged.push((s, cursor + (b - own_base)));
                }
            }
            cursor += m.types.types.len().saturating_sub(own_base as usize) as u32;
        }
        for (s, base) in staged {
            final_type_base.entry(s).or_insert(base);
        }
    }

    let mut claim_ty: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
    let mut claim_fn: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
    let mut func_base_plan: std::collections::HashMap<crate::id::ScopeId, u32> =
        std::collections::HashMap::new();
    func_base_plan.insert(crate::id::BOOT_SCOPE, 0);
    let mut func_off_plan: u32 = 0;
    let mut type_cursor = out.types.types.len() as u32;
    #[derive(Default)]
    struct ModulePlan {
        /// packed type id in this module -> the claimed global id
        ty_redirect: std::collections::HashMap<u32, u32>,
        /// module-local dense index -> the claimed global id (the
        /// vtable/disposal walks key dense indices)
        ty_redirect_dense: std::collections::HashMap<u32, u32>,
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
        inst_key_by_ty: std::collections::HashMap<u32, String>,
        appended: usize,
    }

    let mut plans: Vec<ModulePlan> = Vec::with_capacity(modules.len());
    let mut deferred_all: Vec<Vec<(String, u32)>> = Vec::with_capacity(modules.len());
    for m in modules.iter() {
        let m_boot = if m.types.packed {
            m.types.boot_len
        } else {
            boot as u32
        };
        let packed = m.types.packed;
        let own_base = if packed {
            m.types
                .scope_base
                .get(m.types.scope as usize)
                .copied()
                .unwrap_or(m_boot)
        } else {
            m_boot
        };
        let base = type_cursor;
        func_base_plan.insert(m.scope, func_off_plan);
        // the name rebase, exactly as the emission pass spells it —
        // interning is idempotent, so the two passes agree
        let wk = m.interner.well_known_len() as usize;
        let mut name_map: Vec<IdentId> = Vec::with_capacity(m.interner.names().len());
        for (i, n) in m.interner.names().iter().enumerate() {
            name_map.push(if i < wk {
                IdentId(i as u32)
            } else {
                out.interner.intern(n)
            });
        }
        let nm = |id: IdentId| -> IdentId { name_map.get(id.0 as usize).copied().unwrap_or(id) };
        let map = |id: TypeId| -> TypeId {
            if id == u32::MAX {
                return id;
            }
            if packed {
                let s = crate::id::scope_of(id);
                if s == crate::id::BOOT_SCOPE {
                    crate::id::local_of(id)
                } else {
                    final_type_base.get(&s).copied().unwrap_or(0) + crate::id::local_of(id)
                }
            } else if id < m_boot {
                id
            } else {
                base + (id - m_boot)
            }
        };
        // surviving fids renumber compactly (the drop closes the gaps),
        // so references and claims land on the post-skip positions
        let mut renumber: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
        // The instantiation-key canon: boot rows by id (global by
        // construction), everything else by the row's NAME TEXT — the
        // same canon `ir_ledger_hit` speaks. The id spellings
        // (`s{dense}`) differ per copy of a row (the owner's staged
        // copy of a consumer-spelled shape and the consumer's own row
        // are two dense rows for one instantiation), but the TEXTS are
        // identical by the re-intern law (the text crosses, never the
        // id) — the name is what makes instantiation keys comparable
        // across module (and binary) boundaries, and it is what
        // collapses the copies onto the one-row law.
        let canonv = |vs: &[TypeId]| -> String {
            vs.iter()
                .map(|&t| {
                    let g = map(t);
                    if g == u32::MAX {
                        "any".to_string() // TY_ANY sentinel — never a real type
                    } else if (g as usize) < out.types.boot_len as usize {
                        format!("b{g}")
                    } else {
                        // the row's name text, spelled from this module's
                        // tables (the merged table fills during emission —
                        // the planning phase runs first)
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
                    plan.ty_redirect_dense.insert(m.types.dense(r.ty), g);
                }
                None => {
                    claim_ty.insert(key, map(r.ty));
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
            renumber.insert(fi, next);
            next += 1;
        }
        plan.renumber = renumber;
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
        // a host-synth module carries an empty (non-packed) table — the
        // emission loop's `skip(own_base)` appends nothing there
        type_cursor += m.types.types.len().saturating_sub(own_base as usize) as u32;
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
    let mut final_func_base: std::collections::HashMap<crate::id::ScopeId, u32> =
        std::collections::HashMap::new();
    final_func_base.insert(crate::id::BOOT_SCOPE, 0);
    {
        let mut cursor = 0u32;
        for (m, plan) in modules.iter().zip(plans.iter()) {
            final_func_base.insert(m.scope, cursor);
            cursor += plan.appended as u32;
        }
    }
    // the global fn position map: `(scope, local)` → the SURVIVING fn's
    // global slot. A dropped mirror closes the gap (the owner module's
    // renumber), and a foreign surface's scope-qualified fn id must land
    // on the compacted position — the raw local would aim past it.
    let mut final_fn_pos: std::collections::HashMap<(crate::id::ScopeId, u32), u32> =
        std::collections::HashMap::new();
    for (m, plan) in modules.iter().zip(plans.iter()) {
        let base = final_func_base[&m.scope];
        for (local, pos) in &plan.renumber {
            final_fn_pos.insert((m.scope, *local), base + *pos);
        }
    }

    let mut func_off: u32 = 0;
    let mut const_off: u32 = 0;

    // the global trait table: mapped trait name -> global trait id. A
    // trait bound as an extern and declared in its owner are ONE trait —
    // dedup by name keeps every module's `IfaceObj` ids and slots
    // pointing at the same global trait.
    let mut global_trait: std::collections::HashMap<IdentId, u32> =
        std::collections::HashMap::new();
    // global slot index: (global trait id, method) -> global slot
    let mut global_slot: std::collections::HashMap<(u32, u32), u32> =
        std::collections::HashMap::new();
    // (global trait id, dedup target) -> the module that registered
    // the impl — a second registration is the link-time duplicate error
    // (the pair is only detectable here). The target half names an
    // instantiation by its canonical key when the target is an
    // owner-anchored instantiation row: mirrors of one instantiation
    // (compiled once per consuming unit in a spliced closure) are ONE
    // registration once the rows unify.
    // the merged instantiation ledger: every row, with its ids mapped to
    // the global tables — the linked program documents the
    // instantiations it ships, the same wire rows a consumer's requests
    // resolve against
    let mut out_types_ledger = Vec::new();
    let mut out_fns_ledger = Vec::new();

    for (mut m, plan) in modules.into_iter().zip(plans) {
        let nfuncs = plan.appended as u32;
        let nconsts = m.consts.len() as u32;

        // where this module's OWN types land, and where its boot prefix ends
        let base = out.types.types.len() as u32;
        let m_boot = if m.types.packed {
            m.types.boot_len
        } else {
            boot as u32
        };
        let packed = m.types.packed;
        // used blocks carried in the table belong to their own scopes and
        // were appended by those modules — link only this module's own block
        let own_base = if packed {
            m.types
                .scope_base
                .get(m.types.scope as usize)
                .copied()
                .unwrap_or(m_boot)
        } else {
            m_boot
        };

        // names: merge this module's interner into the output's — the name
        // rebase mirrors the type rebase. Well-known ids are
        // the same in every interner and pass through untouched.
        let m_interner = m.interner;
        let wk = m_interner.well_known_len() as usize;
        let mut name_map: Vec<IdentId> = Vec::with_capacity(m_interner.names().len());
        for (i, n) in m_interner.names().iter().enumerate() {
            name_map.push(if i < wk {
                IdentId(i as u32)
            } else {
                out.interner.intern(n)
            });
        }
        let nm = |id: IdentId| -> IdentId { name_map.get(id.0 as usize).copied().unwrap_or(id) };
        // function ids: `0`-scoped are this module's own (dense); other
        // scopes name a used module's block. An instantiation fn that
        // lost the ledger claim redirects to the claiming copy.
        let plan = &plan;
        let map_func = |f: u32| -> u32 {
            if let Some(&g) = plan.fn_redirect.get(&f) {
                return g;
            }
            if crate::id::scope_of(f) == crate::id::BOOT_SCOPE {
                plan.renumber.get(&f).copied().unwrap_or(f) + func_off
            } else {
                let scope = crate::id::scope_of(f);
                let local = crate::id::local_of(f);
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
        // packed `(scope, local)` (compiler) or dense (pre-link) -> global dense.
        // A mirrored instantiation row redirects to the claiming module's row —
        // ONE instantiation program-wide, whoever compiled first.
        let map = |id: TypeId| -> TypeId {
            if id == u32::MAX {
                return id; // TY_ANY sentinel — never a real type
            }
            if let Some(&g) = plan.ty_redirect.get(&id) {
                return g;
            }
            if packed {
                let s = crate::id::scope_of(id);
                if s == crate::id::BOOT_SCOPE {
                    crate::id::local_of(id)
                } else {
                    final_type_base.get(&s).copied().unwrap_or(0) + crate::id::local_of(id)
                }
            } else if id < m_boot {
                id
            } else {
                base + (id - m_boot)
            }
        };

        // ifaces: the GLOBAL table dedups by mapped name (see the module
        // comment) — every trait id this module carries remaps through
        // `tmap`, and its slots re-lay through the merged enumeration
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
                            params: tm.params.iter().map(|&p| map(p)).collect(),
                            ret: map(tm.ret),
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

        for t in m.types.types.iter().skip(own_base as usize) {
            out.types.types.push(RutType {
                name: nm(t.name),
                kind: remap_kind(&t.kind, &map, &nm, &tm),
            });
        }
        out.vtables.resize(out.types.types.len(), Vec::new());
        out.disposal_impls.resize(out.types.types.len(), None);

        // a module-local type index -> its global dense id. Boot-prefix
        // ids are global by construction (a boot id packs to itself); a
        // used block's dense index resolves through its scope's global
        // base; a module's own block offsets by its base. The vtable rows
        // and the disposal rows key the same ids.
        let gi_of = |i: u32| -> Option<u32> {
            if i < own_base {
                if i < m_boot {
                    // boot prefix: global by construction
                    return Some(i);
                }
                // a used block's dense index -> its scope -> global base
                let mut owner: Option<(crate::id::ScopeId, u32)> = None;
                for (s, &b) in m.types.scope_base.iter().enumerate() {
                    if s == crate::id::BOOT_SCOPE as usize || b < m_boot || b > i {
                        continue;
                    }
                    match owner {
                        Some((_, best)) if best > b => {}
                        _ => owner = Some((s as crate::id::ScopeId, b)),
                    }
                }
                let (s, b) = owner?;
                let gb = *final_type_base.get(&s)?;
                Some(gb + (i - b))
            } else {
                Some(base + (i - own_base))
            }
        };

        // per-type vtables: keyed by type, slot-indexed, value = func id.
        // Rows for this module's OWN types are assigned; rows for types
        // this module only USES merge — an impl may live in a different
        // module than the type, and its fills must reach
        // the global row the owner module laid down. A mirrored
        // instantiation row's fills land on the CLAIMING row.
        for (i, vt) in m.vtables.into_iter().enumerate() {
            let gi = plan
                .ty_redirect_dense
                .get(&(i as u32))
                .copied()
                .or_else(|| gi_of(i as u32));
            let Some(gi) = gi else { continue };
            let gi = gi as usize;
            if gi >= out.vtables.len() {
                out.vtables.resize(gi + 1, Vec::new());
            }
            let row = &mut out.vtables[gi];
            if row.len() < out.iface_slots.len() {
                row.resize(out.iface_slots.len(), None);
            }
            for (si, f) in vt.into_iter().enumerate() {
                if let Some(fid) = f {
                    row[sm(si as u32) as usize] = Some(map_func(fid));
                }
            }
        }

        // per-type disposal rows: `(target type, dispose func id)` — the
        // same remap the vtable loop applies, func ids rebased like every
        // other func ref; mirrored instantiation rows land on the claim.
        for (i, fid) in std::mem::take(&mut m.disposal_impls)
            .into_iter()
            .enumerate()
        {
            let Some(fid) = fid else { continue };
            let gi = plan
                .ty_redirect_dense
                .get(&(i as u32))
                .copied()
                .or_else(|| gi_of(i as u32));
            let Some(gi) = gi else { continue };
            if gi as usize >= out.disposal_impls.len() {
                out.disposal_impls.resize(gi as usize + 1, None);
            }
            out.disposal_impls[gi as usize] = Some(map_func(fid));
        }

        // declared-conformance pairs: the type half follows the SAME
        // dense->global path the vtable/disposal rows take (fill ≡
        // declaration: the pair and its fill must land on ONE row, or
        // the completeness check at the tail verifies a row dispatch
        // never reads); the iface half re-lays through the global
        // interface table
        for (ty, iface) in std::mem::take(&mut m.type_impls) {
            // a compiled module's id is packed `(scope, local)`; a
            // decoded binary's is already its own dense index. Either
            // way the ROW's dense index resolves through the redirect
            // (a claimed mirror lands on the claim) or the positional
            // map — one mapping for the pair and the fill alike.
            let dense = m.types.dense(ty);
            let gi = plan
                .ty_redirect_dense
                .get(&dense)
                .copied()
                .or_else(|| gi_of(dense));
            let Some(gi) = gi else { continue };
            let pair = (gi, tm(iface));
            if !out.type_impls.contains(&pair) {
                out.type_impls.push(pair);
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
                    .contains(&r.args.first().copied().unwrap_or(u32::MAX))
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

        // the merged surface (the honest record): every unit's exported
        // rows ride the merge, in link order, no dedup — the exports
        // table keeps two units' shared name, and so does the surface.
        // Each family rebases into the record's own vocabulary: names
        // re-intern into the merged interner; fn locals rebase into the
        // merged func table (a v27 re-export row's declaring-unit pair
        // is consumed by the rebase — the row spells the global id, no
        // scope); type ids keep the units' packed `(scope, local)`
        // spellings, which the carried blocks below (offsets shifted
        // into the concatenated descriptors) keep resolvable — the one
        // vocabulary the wire validates. Inherent method locals ride
        // verbatim: a generic struct's rows spell 0 by law (bodies ride
        // the request machinery), and the rebase must not mistake the
        // placeholder for a fn id.
        let sbase = out.surface.types.len() as u32;
        for t in &m.surface.types {
            out.surface.types.push(RutType {
                name: nm(t.name),
                // names re-intern; the packed `(scope, local)` ids inside
                // ride verbatim — the shifted blocks below keep them
                // resolvable in the merged record. `IfaceObj` refs are
                // the exception: they re-lay through the global iface
                // table (`tm`), the table the merged iface rows below
                // are re-keyed to
                kind: remap_kind(&t.kind, &|t: TypeId| t, &nm, &tm),
            });
        }
        for &(scope, off) in &m.surface.scope_blocks {
            out.surface.scope_blocks.push((scope, sbase + off));
        }
        for f in &m.surface.funcs {
            let local = match f.scope {
                Some(s) => map_func(crate::id::pack(s, f.local)),
                None => map_func(f.local),
            };
            out.surface.funcs.push(SurfaceFn {
                name: nm(f.name),
                params: f.params.clone(),
                ret: f.ret,
                local,
                scope: None,
                is_async: f.is_async,
                host: f.host.map(nm),
                type_params: f.type_params,
                gated_origin: f.gated_origin,
            });
        }
        for c in &m.surface.consts {
            out.surface.consts.push(SurfaceConst {
                name: nm(c.name),
                ty: c.ty,
                bits: c.bits,
            });
        }
        for t in &m.surface.type_exports {
            // the (scope, local) pair is the row's packed identity: an
            // ordinary row's `None` reads as "the exporter's own
            // scope", which a union of units leaves ambiguous — the
            // unit's own scope is spelled out, and the pair resolves
            // through the merged blocks exactly like a re-export row's
            out.surface.type_exports.push(SurfaceType {
                name: nm(t.name),
                local: t.local,
                is_generic: t.is_generic,
                params: t.params.iter().map(|&p| nm(p)).collect(),
                scope: Some(t.scope.unwrap_or(m.scope)),
                owner: t.owner.map(nm),
                impls: t.impls.clone(),
                gated_origin: t.gated_origin,
            });
        }
        for g in &m.surface.fn_generics {
            out.surface.fn_generics.push(SurfaceGenericFn {
                name: nm(g.name),
                params: g.params.iter().map(|&p| nm(p)).collect(),
                args: g.args.clone(),
                ret: g.ret,
                owner: g.owner.map(nm),
                gated_origin: g.gated_origin,
            });
        }
        for t in &m.surface.ifaces {
            out.surface.ifaces.push(SurfaceIface {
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
        for ih in &m.surface.inherents {
            out.surface.inherents.push(SurfaceInherent {
                target: ih.target,
                methods: ih
                    .methods
                    .iter()
                    .map(|meth| SurfaceMethod {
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
        // exports: function ids
        for (n, fid) in m.exports {
            out.exports.push((nm(n), map_func(fid)));
        }

        func_off += nfuncs;
        const_off += nconsts;
    }

    // the declared-conformance pairs are sorted and deduped in the
    // merged program (the doc's invariant, deterministic across link
    // order)
    out.type_impls.sort_unstable();
    out.type_impls.dedup();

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
                .get(ty as usize)
                .and_then(|r| r.get(slot))
                .is_some_and(|f| f.is_some());
            if !filled {
                let tname = if (ty as usize) < out.types.types.len() {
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

    // the merged surface's name context: the producer law (the
    // compiler mounts a clone of the program interner; decode rebuilds
    // the same) — every surface id is an id into the one table
    out.surface.names = out.interner.clone();
    out.inst_types = out_types_ledger;
    out.inst_fns = out_fns_ledger;

    Ok(out)
}

/// Number of shared boot types every module's table starts with.
fn boot_len() -> usize {
    TypeTable::boot().types.len()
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
        TyKind::Data { fields } => TyKind::Data {
            fields: fields
                .iter()
                .map(|f| crate::types::FieldInfo {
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
    use crate::binary::FuncCode;
    use crate::ops::Op;
    use crate::types::{FieldInfo, FieldVis, TY_I32};

    fn module(name: &str, with_point: bool) -> Program {
        let mut p = Program {
            name: name.to_string(),
            types: TypeTable::boot(),
            ..Program::default()
        };
        if with_point {
            let point = p.interner.intern("Point");
            let x = p.interner.intern("x");
            p.types.types.push(RutType {
                name: point,
                kind: TyKind::Data {
                    fields: vec![FieldInfo {
                        name: x,
                        ty: TY_I32,
                        vis: FieldVis::Pub,
                        is_const: false,
                    }],
                },
            });
            let pid = (p.types.types.len() - 1) as u32;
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
        p.exports.push((main, 0));
        p.vtables = vec![Vec::new(); p.types.types.len()];
        p.disposal_impls = vec![None; p.types.types.len()];
        p
    }

    #[test]
    fn links_and_rebases_types_and_funcs() {
        let boot = TypeTable::boot().types.len();
        let a = module("a", true);
        let b = module("b", true);
        let out = link(vec![a, b]).expect("link");

        // two points appended after the shared boot prefix
        assert_eq!(out.types.types.len(), boot + 2);
        // type_id consts rebased: a's Point -> boot, b's Point -> boot + 1
        assert_eq!(out.consts[0], ConstVal::TypeId(boot as u32));
        assert_eq!(out.consts[1], ConstVal::TypeId(boot as u32 + 1));
        // func/const ids offset per module
        assert_eq!(out.funcs.len(), 2);
        let main = out.interner.lookup("main").unwrap();
        assert_eq!(out.exports, vec![(main, 0), (main, 1)]);
        assert_eq!(out.funcs[1].code[0], Op::Const { dst: 0, k: 1 });
        // boot prefix is not duplicated
        assert_eq!(out.type_name(TY_I32), "i32");
        // the name rebase merged both interners: both Points resolve,
        // and each module's "x" field name is one shared symbol
        assert_eq!(out.type_name(boot as u32), "Point");
        let fields = match &out.types.types[boot].kind {
            TyKind::Data { fields } => fields.clone(),
            _ => panic!("expected a record"),
        };
        assert_eq!(out.name_of(fields[0].name), "x");
    }

    #[test]
    fn duplicate_module_is_an_error() {
        let err = link(vec![module("a", false), module("a", false)]).unwrap_err();
        assert!(err.to_string().contains("duplicate module `a`"), "{err}");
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
        p.exports.push((main, 0));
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
}
// (the duplicate-(trait, type)-impl link error died with the old
// registrations — conformance is declared now, a type's head carries
// its impl list once)
