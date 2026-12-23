//! The type rows: identity, layout, instantiations — Law 2's `Types`.
//! A scope maps names to declarations ([`PkgScope`](crate::pkg::scope::PkgScope));
//! the types map structure to identity — the type-keyed and
//! structure-keyed tables live here, behind private fields and doors
//! named for their job. Body compilation (fused typecheck + codegen —
//! see `pkg::body`, the body compiler's surface) runs over what the
//! declare pass collected. Errors are Diags; a module with any diag
//! stops before emit.

use rut_ast::lexer::token::{FloatSuffix, IntSuffix};
use rut_ast::*;
use rut_ir::program::{canon, Canon, IfaceDesc};
use rut_ir::types::*;
use rut_ir::{sym, IdentId, Interner, ScopeId};

use crate::filed::InFile;
use crate::identity::Spec;
use crate::module_tree::ModuleId;
use crate::pkg::body::asyncfn::AsyncMint;
use crate::pkg::build::Build;
use crate::session::files::{ModuleFileSpan, PkgFiles};
use crate::session::Pkg;

mod composing;
mod conformance;
mod mono;
mod types;

// The surface's re-exports (the stage-tree law): every item the owner files
// define that is named outside `state/` — the list the compiler produced —
// plus the record's own internal names. The name-world records live with
// the scope that keys them (`pkg::scope`); the type side imports them
// beside its own.
use crate::pkg::scope::{AliasTarget, ForeignInherent, InherentRow};
pub(crate) use composing::TypeComposing;
pub(crate) use mono::{FnKey, Inst};
pub(crate) use types::SigKey;
pub(crate) use types::{float_suffix_ty, int_suffix_ty, numeric_prim};

// The label doors (a row's label by id — the label law) answer from the
// scope's tables: they are `impl PkgScope`, beside the fields they read
// (the capsule law — a capsule's state is private to its own file).

/// The assemble's consuming hand: the tables that move onto the linked
/// `Program` — the type rows, the descriptors, the mint registry's
/// drained async rows and their extra vtable fills.
pub(crate) type ProgramParts = (
    TypeTable,
    Vec<IfaceDesc>,
    Vec<rut_ir::program::AsyncRow>,
    Vec<Vec<Option<u32>>>,
);

pub(crate) struct Types<'a> {
    /// the package the rows belong to — the tree its declaration rows
    /// point into
    pkg: &'a Pkg,
    /// the type table: rows, identity, layout
    types: TypeTable,
    /// the interface descriptor table — trait rows and their methods,
    /// indexed by the descriptor id the vtables and the carried rows
    /// name
    ifaces: Vec<IfaceDesc>,
    /// generic-trait instantiation cache: (trait, type args) -> trait id
    iface_inst: std::collections::HashMap<(IdentId, Vec<TypeId>), u32>,
    /// the emitted (type, interface) declaration pairs — the ONE table
    /// the vtable fill reads (`build_vtables` walks it wholesale, so a
    /// declared pair fills its row even when no site ever boxes the
    /// value as that interface)
    type_impls: Vec<(TypeId, u32)>,
    /// used types' crossable declared impls (consumer-side iface ids)
    foreign_type_impls: std::collections::HashMap<TypeId, Vec<u32>>,
    /// the per-type memo behind [`Types::impls_of`]
    decl_impls_cache: std::collections::HashMap<TypeId, Option<Vec<u32>>>,
    /// the carried rows' home spec, keyed by the row's canonical
    /// structural identity; the carried rows themselves are the table's
    /// carried blocks — the block index IS the attribution on the
    /// crossing door.
    carried_names: std::collections::HashMap<Canon, Spec>,
    /// the carried declared-conformance rows: canonical type key →
    /// interface ids (mapped into THIS unit's table when the carried
    /// rows cross).
    /// A carried row with a visible proof may cross an interface
    /// boundary; a carried row with none is refused, never admitted into
    /// an empty fill.
    carried_impls: std::collections::HashMap<Canon, Vec<u32>>,
    /// the owner override for the next mirrored method inst (the
    /// carried-type law: the mirror's ledger row names the type's HOME
    /// unit, so link unifies it with the real body)
    pending_mirror_owner: Option<Spec>,
    /// The async weave's mint registry — the first stage capsule (the
    /// stage-capsule law): the minted machinery's ONE home, its fields
    /// private to [`AsyncMint`](crate::pkg::body::asyncfn::AsyncMint); the
    /// module answers outside questions through its three doors
    /// (`drain`, `vtable_fills`, `frame_of_fut`).
    mint: AsyncMint,
    /// intrinsic types bound from used modules' exports (the v36
    /// linkage flag): the literal ban and the hidden-slot law read this
    /// set (a local intrinsic decl is answered by [`DataDecl::linkage`]).
    intrinsic_types: std::collections::HashSet<TypeId>,
    /// inherent-method rows bound from used modules' exports: the
    /// struct-method rows a consumer's
    /// `b.append(..)` / `Logger.new(..)` resolve through — keyed by the
    /// struct's own type row
    foreign_inherents: Vec<ForeignInherent>,
    /// instantiated generic types: id -> (decl, type args)
    inst_data: std::collections::HashMap<TypeId, (IdentId, Vec<TypeId>)>,
    /// monomorphization cache: (decl, type args) -> id
    type_inst: std::collections::HashMap<(IdentId, Vec<TypeId>), TypeId>,
    /// The generic declarations' parameter placeholder rows, keyed by
    /// (the decl's own AST slot, the parameter's ident) — Law 5's
    /// parameter clause: a parameter has ONE row, laid when its
    /// declaration first spells it, and every later ask of the same
    /// declaration reads it. Two generics' `A` are two types.
    param_rows: std::collections::HashMap<(InFile<AnyHandle>, IdentId), TypeId>,
    /// the async handle's closed vocabulary: the prelude's `Future<T>`
    /// struct
    /// instantiation → its element (the `h` box erases the frame, so the
    /// element has no structural home in the struct row).
    future_elems: std::collections::HashMap<TypeId, TypeId>,
    /// the await shell: a canonical five-field frame view keyed by the
    /// answer element. `await` unwraps the struct's `h` box and types the
    /// result with this row (the engine frame's fixed prefix; the
    /// engine's field indexing needs the static shape).
    future_frames: std::collections::HashMap<TypeId, TypeId>,
    /// The one-resolution law's memo: a signature annotation resolves
    /// once per fn (per context — node × substitution × `Self` ×
    /// module) and every consumer reads the remembered answer — the
    /// dead-roots trait-object question, the body compile, and a call
    /// site's expected-type read. A failed resolution therefore
    /// diagnoses once, at its declaration, however many lanes consult
    /// the signature.
    sig_memo: std::collections::HashMap<SigKey, TypeId>,
    /// The alias verdicts' memo (the one-resolution law's twin):
    /// `validate_alias` settles each declared alias's target once —
    /// pass 1b, at the declaration — and every later reader (a field,
    /// a bound, a body's spelling) reads the remembered answer. Keyed
    /// by the alias's name id (one decl per name — the conservative
    /// cross-module duplicate law).
    alias_targets: std::collections::HashMap<IdentId, AliasTarget>,
    /// The instantiation span currently resolving a generic record's
    /// template fields (the map key-admission deferral): while set, a
    /// concrete `map<bad-key, V>` is MINTED without diagnosing so
    /// `check_map_field_keys` reports once at the instantiation that
    /// created it, never at the field's declaration spelling.
    map_key_instantiation: Option<ModuleFileSpan>,
}

/// The compiler-pass result: `Err(())` means a diag has already been
/// recorded in the shared table — the diags ARE the report; the unit
/// is the contract, never a missing error type. `TyKind::Err` rides
/// beside them as the in-table poison: minted by every failing type
/// resolution (the failure's own diag emitted at the mint), quiet in
/// every later lane — no diagnostic is ever minted FROM it — and
/// never checked as a real type (`widens` accepts it unconditionally,
/// the verdict lanes skip it).
pub(crate) type TcResult<T> = Result<T, ()>;

/// The one door a package compile holds on the graph, as the type side
/// sees it: a type ask and a body ask. The graph's `Emitter` implements
/// it; naming the trait here keeps the state lanes from naming the
/// graph module itself.
pub(crate) struct EmittedRows {
    pub(crate) ty: TypeId,
    pub(crate) rows: Vec<(ScopeId, Vec<RutType>)>,
    pub(crate) ifaces: Vec<IfaceDesc>,
}

pub(crate) trait TyEmitter {
    fn ask_ty(
        &mut self,
        names: &mut Interner,
        consumer: &Types<'_>,
        owner: &Spec,
        decl: IdentId,
        args: Vec<TypeId>,
    ) -> TcResult<EmittedRows>;
}

/// The generic-body check's rollback mark (Law 4): the check
/// compiles bodies against its `#<param>` placeholders and mints
/// rows, instantiations and memos while it does — and nothing it
/// emits ships. Every table a check may write is captured here and
/// put back after the check (`Types::rollback`), on both the Ok and
/// the Err path; no memo or index left behind points at a row the
/// check minted. The interner is the session's ONE table and is not
/// rolled back (names interned stay interned).
pub(crate) struct TypesMark {
    types: TypeTable,
    ifaces: Vec<IfaceDesc>,
    iface_inst: std::collections::HashMap<(IdentId, Vec<TypeId>), u32>,
    type_impls: Vec<(TypeId, u32)>,
    foreign_type_impls: std::collections::HashMap<TypeId, Vec<u32>>,
    decl_impls_cache: std::collections::HashMap<TypeId, Option<Vec<u32>>>,
    carried_names: std::collections::HashMap<Canon, Spec>,
    carried_impls: std::collections::HashMap<Canon, Vec<u32>>,
    pending_mirror_owner: Option<Spec>,
    mint: AsyncMint,
    intrinsic_types: std::collections::HashSet<TypeId>,
    foreign_inherents: Vec<ForeignInherent>,
    inst_data: std::collections::HashMap<TypeId, (IdentId, Vec<TypeId>)>,
    type_inst: std::collections::HashMap<(IdentId, Vec<TypeId>), TypeId>,
    param_rows: std::collections::HashMap<(InFile<AnyHandle>, IdentId), TypeId>,
    future_elems: std::collections::HashMap<TypeId, TypeId>,
    future_frames: std::collections::HashMap<TypeId, TypeId>,
    sig_memo: std::collections::HashMap<SigKey, TypeId>,
    alias_targets: std::collections::HashMap<IdentId, AliasTarget>,
    map_key_instantiation: Option<ModuleFileSpan>,
}

impl<'a> Types<'a> {
    /// The type rows, built whole over the package the load parsed.
    /// The session's interner is not a field (Decision 12: two compiles
    /// intern at once during a nested emission); the doors that intern
    /// or look a name up take it as a parameter.
    pub(crate) fn new(pkg: &'a Pkg, scope: rut_ir::ScopeId) -> Types<'a> {
        Types {
            pkg,
            types: TypeTable::new_module(scope),
            ifaces: Vec::new(),
            iface_inst: std::collections::HashMap::new(),
            type_impls: Vec::new(),
            foreign_type_impls: std::collections::HashMap::new(),
            decl_impls_cache: std::collections::HashMap::new(),
            carried_names: std::collections::HashMap::new(),
            carried_impls: std::collections::HashMap::new(),
            pending_mirror_owner: None,
            mint: AsyncMint::new(),
            intrinsic_types: std::collections::HashSet::new(),
            foreign_inherents: Vec::new(),
            inst_data: std::collections::HashMap::new(),
            type_inst: std::collections::HashMap::new(),
            param_rows: std::collections::HashMap::new(),
            future_elems: std::collections::HashMap::new(),
            future_frames: std::collections::HashMap::new(),
            sig_memo: std::collections::HashMap::new(),
            alias_targets: std::collections::HashMap::new(),
            map_key_instantiation: None,
        }
    }

    /// Capture the pre-check rows and memos (see [`TypesMark`]).
    pub(crate) fn mark(&self) -> TypesMark {
        TypesMark {
            types: self.types.clone(),
            ifaces: self.ifaces.clone(),
            iface_inst: self.iface_inst.clone(),
            type_impls: self.type_impls.clone(),
            foreign_type_impls: self.foreign_type_impls.clone(),
            decl_impls_cache: self.decl_impls_cache.clone(),
            carried_names: self.carried_names.clone(),
            carried_impls: self.carried_impls.clone(),
            pending_mirror_owner: self.pending_mirror_owner.clone(),
            mint: self.mint.clone(),
            intrinsic_types: self.intrinsic_types.clone(),
            foreign_inherents: self.foreign_inherents.clone(),
            inst_data: self.inst_data.clone(),
            type_inst: self.type_inst.clone(),
            param_rows: self.param_rows.clone(),
            future_elems: self.future_elems.clone(),
            future_frames: self.future_frames.clone(),
            sig_memo: self.sig_memo.clone(),
            alias_targets: self.alias_targets.clone(),
            map_key_instantiation: self.map_key_instantiation,
        }
    }

    /// Put the rows and memos back to `mark` — the check's rows die
    /// with the check.
    pub(crate) fn rollback(&mut self, mark: TypesMark) {
        self.types = mark.types;
        self.ifaces = mark.ifaces;
        self.iface_inst = mark.iface_inst;
        self.type_impls = mark.type_impls;
        self.foreign_type_impls = mark.foreign_type_impls;
        self.decl_impls_cache = mark.decl_impls_cache;
        self.carried_names = mark.carried_names;
        self.carried_impls = mark.carried_impls;
        self.pending_mirror_owner = mark.pending_mirror_owner;
        self.mint = mark.mint;
        self.intrinsic_types = mark.intrinsic_types;
        self.foreign_inherents = mark.foreign_inherents;
        self.inst_data = mark.inst_data;
        self.type_inst = mark.type_inst;
        self.param_rows = mark.param_rows;
        self.future_elems = mark.future_elems;
        self.future_frames = mark.future_frames;
        self.sig_memo = mark.sig_memo;
        self.alias_targets = mark.alias_targets;
        self.map_key_instantiation = mark.map_key_instantiation;
    }

    // ---- the package's read doors ----

    /// the package's module-file map
    pub(crate) fn files(&self) -> &'a PkgFiles {
        &self.pkg.files
    }

    // ---- the name table's doors are free functions over the session
    // interner (Decision 12: no `Types` holds the table — two compiles
    // intern at once during a nested emission) ----

    // ---- the table's read doors ----

    /// the type rows, read — `TypeTable`'s own doors (`kind`,
    /// `repr_of`, `type_at`, `is_ref`, `elem_of`) answer through it
    pub(crate) fn table(&self) -> &TypeTable {
        &self.types
    }

    /// the interface descriptor table, read
    pub(crate) fn ifaces(&self) -> &[IfaceDesc] {
        &self.ifaces
    }

    /// The trait-method slot table enumerates the FINAL trait table —
    /// after the final drain: bodies compiled since the snapshot may
    /// mint trait instantiations (a `Readable<T>` dispatch inside a
    /// generic `get`), and a table snapshotted before them truncates
    /// their slots.
    pub(crate) fn iface_slots(&self) -> Vec<(u32, u32)> {
        let mut slots = Vec::new();
        for (i, t) in self.ifaces.iter().enumerate() {
            for m in 0..t.methods.len() {
                slots.push((i as u32, m as u32));
            }
        }
        slots
    }

    // ---- the descriptor table's write doors (the mint lanes) ----

    /// Register a descriptor — the mint lanes' push. Answers the id.
    pub(crate) fn push_iface(&mut self, desc: IfaceDesc) -> u32 {
        let id = self.ifaces.len() as u32;
        self.ifaces.push(desc);
        id
    }

    /// Fill a reserved descriptor's row wholesale (the local trait
    /// mint's second half).
    pub(crate) fn set_iface(&mut self, id: u32, desc: IfaceDesc) {
        self.ifaces[id as usize] = desc;
    }

    /// Fill a reserved descriptor's methods (the substitution halves).
    pub(crate) fn set_iface_methods(
        &mut self,
        id: u32,
        methods: Vec<rut_ir::program::IfaceMethod>,
    ) {
        self.ifaces[id as usize].methods = methods;
    }

    /// The cached descriptor id for `(base, args)`, if minted.
    pub(crate) fn find_iface_inst(&self, base: IdentId, args: &[TypeId]) -> Option<u32> {
        self.iface_inst.get(&(base, args.to_vec())).copied()
    }

    /// Cache a descriptor id under its `(base, args)` key.
    pub(crate) fn record_iface_inst(&mut self, base: IdentId, args: Vec<TypeId>, id: u32) {
        self.iface_inst.insert((base, args), id);
    }

    /// The `(base, args)` key a minted descriptor id was cached under —
    /// the widening lane's reverse read (one id, one key).
    pub(crate) fn iface_inst_key_of(&self, id: u32) -> Option<(IdentId, Vec<TypeId>)> {
        self.iface_inst
            .iter()
            .find(|(_, &i)| i == id)
            .map(|(k, _)| k.clone())
    }

    /// The cached instantiation row for `(decl, args)`, if minted.
    pub(crate) fn find_inst(&self, decl: IdentId, args: &[TypeId]) -> Option<TypeId> {
        self.type_inst.get(&(decl, args.to_vec())).copied()
    }

    /// Cache an instantiation row under its `(decl, args)` key.
    pub(crate) fn record_inst(&mut self, decl: IdentId, args: Vec<TypeId>, ty: TypeId) {
        self.type_inst.insert((decl, args), ty);
    }

    /// Every instantiation minted so far for `decl` — the member walk's
    /// deferred-pair substitution reads them, sorted on the row id by
    /// its caller.
    pub(crate) fn insts_of(&self, decl: IdentId) -> Vec<(TypeId, Vec<TypeId>)> {
        self.type_inst
            .iter()
            .filter(|((n, _), _)| *n == decl)
            .map(|((_, args), &ty)| (ty, args.clone()))
            .collect()
    }

    /// Register an instantiation's `(decl, args)` beside its row — the
    /// method/dispatch route's read.
    pub(crate) fn record_inst_data(&mut self, ty: TypeId, decl: IdentId, args: Vec<TypeId>) {
        self.inst_data.insert(ty, (decl, args));
    }

    /// Open the deferral window at `at`, answering the previous one.
    pub(crate) fn replace_map_key_instantiation(
        &mut self,
        at: ModuleFileSpan,
    ) -> Option<ModuleFileSpan> {
        self.map_key_instantiation.replace(at)
    }

    /// Close the deferral window (the saved value back).
    pub(crate) fn restore_map_key_instantiation(&mut self, saved: Option<ModuleFileSpan>) {
        self.map_key_instantiation = saved;
    }

    /// Record a used type's crossable declared impls beside its row.
    pub(crate) fn record_foreign_type_impls(&mut self, ty: TypeId, ids: Vec<u32>) {
        self.foreign_type_impls.insert(ty, ids);
    }

    /// Is `t`'s row marked intrinsic (the template mark propagated to a
    /// mirror instantiation)?
    pub(crate) fn is_intrinsic_row(&self, t: TypeId) -> bool {
        self.intrinsic_types.contains(&t)
    }

    /// the await shell's row for `elem`, if minted
    pub(crate) fn future_frame(&self, elem: TypeId) -> Option<TypeId> {
        self.future_frames.get(&elem).copied()
    }

    /// Record the await shell's row for `elem`.
    pub(crate) fn record_future_frame(&mut self, elem: TypeId, ty: TypeId) {
        self.future_frames.insert(elem, ty);
    }

    /// Record the `Future<E>` handle's element (the closed vocabulary).
    pub(crate) fn record_future_elem(&mut self, ty: TypeId, elem: TypeId) {
        self.future_elems.insert(ty, elem);
    }

    /// the async weave's mint registry, read (the drain's fill pass)
    pub(crate) fn mint_registry(&self) -> &AsyncMint {
        &self.mint
    }

    /// the mint registry, mutable — the weave's own writes (the
    /// capsule's constructor laid it; only its lanes reach in)
    pub(crate) fn mint_mut(&mut self) -> &mut AsyncMint {
        &mut self.mint
    }

    /// the declared (type, interface) pairs, read — the vtable fill's
    /// one table
    pub(crate) fn type_impls(&self) -> &[(TypeId, u32)] {
        &self.type_impls
    }

    /// Record one declared `(type × interface)` pair the declared-fill
    /// table carries. Idempotent per pair: every
    /// collection point (the head's own clause, an instantiation's
    /// substituted rows, a used type's surface rows, a boundary read)
    /// may run twice for one pair, and the table keeps exactly one row.
    /// Two rows never record: a placeholder-arg instantiation is the
    /// TEMPLATE row (the generic-body check's scratch compilation mints
    /// it; nothing it emits ships).
    pub(crate) fn record_impl(&mut self, ty: TypeId, iface_id: u32) {
        let template_row = self
            .inst_data
            .get(&ty)
            .is_some_and(|(_, args)| args.iter().any(|&a| self.is_placeholder(a)));
        if template_row {
            return;
        }
        if !self
            .type_impls
            .iter()
            .any(|&(t, id)| t == ty && id == iface_id)
        {
            self.type_impls.push((ty, iface_id));
        }
    }

    /// the inherent-method rows bound from used modules' exports, read —
    /// keyed by the struct's own type row
    pub(crate) fn foreign_inherents(&self) -> &[ForeignInherent] {
        &self.foreign_inherents
    }

    /// the mirrored instantiations' `inst_data`, read
    pub(crate) fn inst_data(&self) -> &std::collections::HashMap<TypeId, (IdentId, Vec<TypeId>)> {
        &self.inst_data
    }

    /// Record a carried row's home spec — keyed by its canonical
    /// structural identity when the rows cross
    pub(crate) fn carry_name(&mut self, key: Canon, owner: Spec) {
        self.carried_names.entry(key).or_insert(owner);
    }

    /// A carried declared-conformance row's proof — recorded when the
    /// carried rows cross, one interface id per canonical key
    pub(crate) fn carry_impl(&mut self, key: Canon, iface: u32) {
        let row = self.carried_impls.entry(key).or_default();
        if !row.contains(&iface) {
            row.push(iface);
        }
    }

    /// the `Future` element map, read — the async lanes' closed
    /// vocabulary
    pub(crate) fn future_elems(&self) -> &std::collections::HashMap<TypeId, TypeId> {
        &self.future_elems
    }

    /// the mirror ledger's owner override, read and taken — set by the
    /// mirror site (a carried row's HOME unit), read by the next
    /// mirrored method inst's ledger row
    pub(crate) fn take_pending_mirror_owner(&mut self) -> Option<Spec> {
        self.pending_mirror_owner.take()
    }

    /// Set the mirror ledger's owner override — the carried-type law:
    /// the mirror's ledger row names the type's HOME unit, so link
    /// unifies the stub with the real body there.
    pub(crate) fn set_pending_mirror_owner(&mut self, owner: Option<Spec>) {
        self.pending_mirror_owner = owner;
    }

    /// a type's row, mutated — the two layout mints that fill a
    /// reserved row in place (`instantiate`'s field pass, the frame
    /// mints' shells)
    pub(crate) fn row_mut(&mut self, t: TypeId) -> &mut RutType {
        self.types.row_mut(t)
    }

    // ---- the table's write doors ----

    /// Reuse the row for this shape, or create it — `TypeTable::intern`
    /// through the one door (Law 6: a shape is described, then
    /// interned; the composing door calls it at every node).
    pub(crate) fn intern_row(&mut self, row: RutType) -> TypeId {
        self.types.intern(row)
    }

    /// Create the row unconditionally — the per-site rows (frames,
    /// checkpoint enums, capture cells) keep `push` (Law 6: what stays
    /// outside the composing door).
    pub(crate) fn push_row(&mut self, row: RutType) -> TypeId {
        self.types.push(row)
    }

    /// [`Types::intern_row`] forced into the OWN block — the
    /// placeholder lane's mint: carried rows are never reused for a
    /// placeholder in this unit's world.
    pub(crate) fn intern_own_row(&mut self, row: RutType) -> TypeId {
        self.types.intern_own(row)
    }

    /// Place a dependency's type blocks so `(scope, local)` ids
    /// resolve for typechecking and layout — the rows arrive with
    /// their ids (one session interner interned every unit, so the
    /// same spelling IS the same id on both sides and nothing
    /// re-interns). `tmap` maps the exporter's interface-table indices
    /// to THIS module's interface ids: interface-typed descriptors
    /// (`[interface] Shape`) carried across must name the interface
    /// here.
    pub(crate) fn place_blocks(
        &mut self,
        type_blocks: Vec<(rut_ir::ScopeId, Vec<RutType>)>,
        tmap: &std::collections::HashMap<u32, u32>,
    ) {
        let blocks = type_blocks
            .into_iter()
            .map(|(scope, rows)| {
                let rows = rows
                    .into_iter()
                    .map(|mut d| {
                        if let TyKind::IfaceObj { iface_id, .. } = &mut d.kind {
                            if let Some(&g) = tmap.get(iface_id) {
                                *iface_id = g;
                            }
                        }
                        d
                    })
                    .collect();
                (scope, rows)
            })
            .collect();
        self.types.use_block(blocks);
    }

    /// The tables the assemble lays onto the linked `Program`: the type
    /// table, the descriptor table, and the mint registry's drained rows.
    /// Reads `self` without consuming it — `assemble` leaves the owner's
    /// live `Types` beside its parked scope for the units emitted after.
    pub(crate) fn program_parts(&mut self) -> ProgramParts {
        let mint = self.mint.clone();
        let (async_rows, extra_fills) = mint.drain(&self.types);
        (
            self.types.clone(),
            self.ifaces.clone(),
            async_rows,
            extra_fills,
        )
    }

    /// The crossing door (Law 5): rows enter this table through
    /// `TypeTable::take_in`; an anonymous row is re-minted into this
    /// table's own block and its id translated. An arriving
    /// interface-object row's descriptor id translates through this
    /// table's interface table (reuse a matching descriptor, or clone
    /// the sender's into this table).
    pub(crate) fn take_in_from(
        &mut self,
        rows: Vec<(ScopeId, Vec<RutType>)>,
        sender_ifaces: &[IfaceDesc],
    ) -> std::collections::HashMap<TypeId, TypeId> {
        let mut iface_map: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
        let mut created: Vec<u32> = Vec::new();
        for (_, block) in &rows {
            for row in block {
                let TyKind::IfaceObj { iface_id, .. } = &row.kind else {
                    continue;
                };
                let sid = *iface_id;
                if iface_map.contains_key(&sid) {
                    continue;
                }
                let Some(sd) = sender_ifaces.get(sid as usize) else {
                    iface_map.insert(sid, sid);
                    continue;
                };
                let found = self.ifaces.iter().position(|d| {
                    d.base == sd.base
                        && d.args.len() == sd.args.len()
                        && d.args.iter().zip(sd.args.iter()).all(|(a, b)| {
                            a == b
                                || (self.types.try_type_at(*a).is_some()
                                    && self.types.try_type_at(*b).is_some()
                                    && canon(&self.types, *a) == canon(&self.types, *b))
                        })
                });
                let rid = if let Some(i) = found {
                    i as u32
                } else {
                    let i = self.ifaces.len() as u32;
                    self.ifaces.push(sd.clone());
                    created.push(i);
                    i
                };
                iface_map.insert(sid, rid);
            }
        }
        let rows: Vec<(ScopeId, Vec<RutType>)> = rows
            .into_iter()
            .map(|(s, block)| {
                let block = block
                    .into_iter()
                    .map(|mut row| {
                        if let TyKind::IfaceObj { iface_id, .. } = &mut row.kind {
                            *iface_id = *iface_map.get(iface_id).unwrap_or(iface_id);
                        }
                        row
                    })
                    .collect();
                (s, block)
            })
            .collect();
        let ids: Vec<TypeId> = rows
            .iter()
            .flat_map(|(s, block)| {
                block
                    .iter()
                    .enumerate()
                    .map(move |(l, _)| TypeId::pack(*s, l as u32))
            })
            .collect();
        let trans = self.types.take_in(rows);
        for i in created {
            let desc = &mut self.ifaces[i as usize];
            for a in &mut desc.args {
                *a = trans.get(a).copied().unwrap_or(*a);
            }
            for m in &mut desc.methods {
                for p in &mut m.params {
                    *p = trans.get(p).copied().unwrap_or(*p);
                }
                m.ret = trans.get(&m.ret).copied().unwrap_or(m.ret);
            }
        }
        // the arriving instantiation rows join this table's routing
        // caches: the row is the unit's, but a consumer still asks the
        // table which `(decl, args)` its id names
        for old in ids {
            let new = trans.get(&old).copied().unwrap_or(old);
            self.note_inst_row(new);
        }
        trans
    }

    /// Register a row's instantiation routing by its own structure: a
    /// row another unit laid (the unit's row, carried into this table)
    /// answers the table's `(decl, args)` caches without a copy in the
    /// own block.
    pub(crate) fn note_inst_row(&mut self, t: TypeId) {
        let Some(row) = self.types.try_type_at(t).cloned() else {
            return;
        };
        let Some(inst) = row.inst else {
            return;
        };
        let decl = self
            .types
            .try_type_at(inst.base)
            .map(|b| b.name.id)
            .unwrap_or(row.name.id);
        self.inst_data.entry(t).or_insert((decl, inst.args.clone()));
        self.type_inst.entry((decl, inst.args)).or_insert(t);
    }
}

// ---- the pre-scope mints ----
// The load's use rows, the graph walk's dep tables, the program check
// and the demand-side host rows run BEFORE a scope exists: they hold
// `&PkgFiles` and answer positions off the map. A position is minted
// FILED at the map's own doors; a file is entered only by a walk,
// never here.

/// Intern a synthesized name in the session's table.
pub(crate) fn intern(names: &mut Interner, s: &str) -> IdentId {
    names.intern(s)
}

/// Look a name up in the session's table.
pub(crate) fn lookup_name(names: &Interner, s: &str) -> Option<IdentId> {
    names.lookup(s)
}

/// Mint a synthesized row label: intern the spelling and carry the text
/// the mint site built — never read a spelling back out of the id.
pub(crate) fn mint(names: &mut Interner, s: &str) -> rut_ir::Name {
    let id = names.intern(s);
    rut_ir::Name::new(id, s)
}

pub(crate) fn field_vis_of(fvis: Option<rut_ast::Vis>) -> rut_ir::types::FieldVis {
    match fvis {
        Some(rut_ast::Vis::Pub) => rut_ir::types::FieldVis::Pub,
        Some(rut_ast::Vis::Pkg) => rut_ir::types::FieldVis::Pkg,
        Some(rut_ast::Vis::Super) => rut_ir::types::FieldVis::Super,
        Some(rut_ast::Vis::Self_) | None => rut_ir::types::FieldVis::Private,
    }
}
