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
use rut_ir::program::IfaceDesc;
use rut_ir::types::*;
use rut_ir::{sym, IdentId, Interner};

use crate::filed::{InFile, InPkg};
use crate::identity::Spec;
use crate::module_tree::ModuleId;
use crate::pkg::body::asyncfn::AsyncMint;
use crate::pkg::build::Build;
use crate::session::files::ModuleFileSpan;

mod composing;
mod conformance;
mod mono;
mod types;

// The surface's re-exports (the stage-tree law): every item the owner files
// define that is named outside `state/` — the list the compiler produced —
// plus the record's own internal names. The name-world records live with
// the scope that keys them (`pkg::scope`); the type side imports them
// beside its own.
use crate::pkg::scope::InherentRow;
pub(crate) use composing::TypeComposing;
pub(crate) use mono::{FnKey, Inst, InstKey};
pub(crate) use types::SigKey;
pub(crate) use types::{float_suffix_ty, int_suffix_ty, numeric_prim};

// The label doors (a row's label by id — the label law) answer from the
// scope's tables: they are `impl PkgScope`, beside the fields they read
// (the capsule law — a capsule's state is private to its own file).

/// The synthetic base-descriptor keys of the two synthesized iface
/// families (L7: a trait instantiation keys by its base descriptor's
/// id; these families have no declaration descriptor — their base is a
/// reserved id no descriptor row can carry, so the keys cannot collide
/// with a real base).
/// [`IFACE_DECL_BASE`] keys a LOCAL GENERIC trait's declaration
/// descriptor (the placeholder instantiation — the scope's own
/// `u32::MAX` sentinel for "no single id", carried here as the cache
/// key); [`FUTURE_BASE`] keys the engine's `Future<T>` family.
pub(crate) const IFACE_DECL_BASE: u32 = u32::MAX;
pub(crate) const FUTURE_BASE: u32 = u32::MAX - 1;

pub(crate) struct Types {
    /// the type table: rows, identity, layout — the program's ONE
    /// table; an id is a row's index (L5)
    types: TypeTable,
    /// the interface descriptor table — trait rows and their methods,
    /// indexed by the descriptor id the vtables and the export rows
    /// name
    ifaces: Vec<IfaceDesc>,
    /// generic-trait instantiation cache: (the BASE DESCRIPTOR's id,
    /// type args) -> trait id (L7 — a key names its declaration; two
    /// packages' same-named traits stay two descriptors)
    iface_inst: std::collections::HashMap<(u32, Vec<TypeId>), u32>,
    /// the declared-conformance pairs: (type, interface) — the ONE
    /// table the vtable fill reads; the owner recorded each pair when
    /// it laid the row, and every package reads it here (one table,
    /// no copy)
    type_impls: Vec<(TypeId, u32)>,
    /// the per-type vtable rows: `vtables[t.as_bits()][slot]` —
    /// `Some(fid)` when the type fills that member slot. Kept the type
    /// table's length by [`Types::intern_row`]/[`Types::push_row`];
    /// grown to the final slot count by the walk's finish.
    vtables: Vec<Vec<Option<u32>>>,
    /// per-type disposal rows: `disposal[t.as_bits()]` —
    /// `Some(dispose func id)` when the type carries a `[disposal]`
    /// member (the release path's table)
    disposal: Vec<Option<u32>>,
    /// per-type Future::yield slots: `yield_slot[t.as_bits()]` —
    /// `Some(slot)` for a drivable frame type (drive's table)
    yield_slot: Vec<Option<u32>>,
    /// the generic-body check's scratch substitution rows: the check's
    /// own writes, dying with its mark/rollback (G7 — its one writer)
    foreign_type_impls: std::collections::HashMap<TypeId, Vec<u32>>,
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
    /// instantiated generic types: id -> (decl, type args)
    inst_data: std::collections::HashMap<TypeId, (IdentId, Vec<TypeId>)>,
    /// monomorphization cache: (the generic's declaration slot, type
    /// args) -> id — the key names the declaration (L7), never its
    /// spelling
    type_inst: std::collections::HashMap<(InPkg<AnyHandle>, Vec<TypeId>), TypeId>,
    /// The generic declarations' parameter placeholder rows, keyed by
    /// (the decl's own AST slot, the parameter's ident) — Law 5's
    /// parameter clause: a parameter has ONE row, laid when its
    /// declaration first spells it, and every later ask of the same
    /// declaration reads it. Two generics' `A` are two types.
    param_rows: std::collections::HashMap<(InPkg<AnyHandle>, IdentId), TypeId>,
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
/// sees it: a type ask. The graph's `Emitter` implements it; naming the
/// trait here keeps the state lanes from naming the graph module
/// itself. The ask rides the ONE table (`types`) and the ONE program
/// sink (`build.program`) — the emission borrows both and the row's id
/// is final at its mint (L1).
pub(crate) trait TyEmitter {
    fn ask_ty(
        &mut self,
        names: &mut Interner,
        types: &mut Types,
        build: &mut Build<'_, '_>,
        owner: &Spec,
        decl: IdentId,
        args: Vec<TypeId>,
    ) -> TcResult<TypeId>;
}

/// The generic-body check's rollback mark (Law 4): the check
/// compiles bodies against its `#<param>` placeholders and mints
/// rows, instantiations and memos while it does — and nothing it
/// emits ships. Every table a check may write is captured here and
/// put back after the check (`Types::rollback`), on both the Ok and
/// the Err path; no memo or index left behind points at a row the
/// check minted. The interner is the session's ONE table and is not
/// rolled back (names interned stay interned). The three dispatch
/// rows are not cloned — the mark carries the row count, and
/// [`Types::truncate_types`] trims them back with the rows.
pub(crate) struct TypesMark {
    types: TypeTable,
    ifaces: Vec<IfaceDesc>,
    iface_inst: std::collections::HashMap<(u32, Vec<TypeId>), u32>,
    type_impls: Vec<(TypeId, u32)>,
    foreign_type_impls: std::collections::HashMap<TypeId, Vec<u32>>,
    mint: AsyncMint,
    intrinsic_types: std::collections::HashSet<TypeId>,
    inst_data: std::collections::HashMap<TypeId, (IdentId, Vec<TypeId>)>,
    type_inst: std::collections::HashMap<(InPkg<AnyHandle>, Vec<TypeId>), TypeId>,
    param_rows: std::collections::HashMap<(InPkg<AnyHandle>, IdentId), TypeId>,
    future_elems: std::collections::HashMap<TypeId, TypeId>,
    future_frames: std::collections::HashMap<TypeId, TypeId>,
    sig_memo: std::collections::HashMap<SigKey, TypeId>,
    map_key_instantiation: Option<ModuleFileSpan>,
    /// the row count at the mark — `truncate_types`' target (the three
    /// dispatch rows follow it)
    rows_len: u32,
}

impl TypesMark {
    /// The declared-conformance pairs at the mark — the dispatch
    /// fill's delta read (`build_vtables` fills the pairs gained since).
    pub(crate) fn type_impls(&self) -> &[(TypeId, u32)] {
        &self.type_impls
    }
}

/// The program's tables, moved out by the walk's finish — the ONE
/// table, the descriptors, the declared pairs, and the three dispatch
/// rows (L1: the tables are the walk's, moved onto the `Program` at
/// the end).
pub(crate) type ProgramTables = (
    TypeTable,
    Vec<IfaceDesc>,
    Vec<(TypeId, u32)>,
    Vec<Vec<Option<u32>>>,
    Vec<Option<u32>>,
    Vec<Option<u32>>,
);

impl Types {
    /// The program's ONE type world, empty: the boot rows and nothing
    /// else. The walk mints it once per program compile and lends it to
    /// every package compile and every emission (L1); the session's
    /// interner is not a field (two compiles intern at once during a
    /// nested emission) — the doors that intern or look a name up take
    /// it as a parameter.
    pub(crate) fn new() -> Types {
        Types {
            types: TypeTable::boot(),
            ifaces: Vec::new(),
            iface_inst: std::collections::HashMap::new(),
            type_impls: Vec::new(),
            vtables: Vec::new(),
            disposal: Vec::new(),
            yield_slot: Vec::new(),
            foreign_type_impls: std::collections::HashMap::new(),
            mint: AsyncMint::new(),
            intrinsic_types: std::collections::HashSet::new(),
            inst_data: std::collections::HashMap::new(),
            type_inst: std::collections::HashMap::new(),
            param_rows: std::collections::HashMap::new(),
            future_elems: std::collections::HashMap::new(),
            future_frames: std::collections::HashMap::new(),
            sig_memo: std::collections::HashMap::new(),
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
            mint: self.mint.clone(),
            intrinsic_types: self.intrinsic_types.clone(),
            inst_data: self.inst_data.clone(),
            type_inst: self.type_inst.clone(),
            param_rows: self.param_rows.clone(),
            future_elems: self.future_elems.clone(),
            future_frames: self.future_frames.clone(),
            sig_memo: self.sig_memo.clone(),
            map_key_instantiation: self.map_key_instantiation,
            rows_len: self.types.len(),
        }
    }

    /// Put the rows and memos back to `mark` — the check's rows die
    /// with it (a row the check minted dies by truncation, which is
    /// sound because the check's sink is scratch and it asks nothing of
    /// the graph).
    pub(crate) fn rollback(&mut self, mark: TypesMark) {
        self.types = mark.types;
        self.ifaces = mark.ifaces;
        self.iface_inst = mark.iface_inst;
        self.type_impls = mark.type_impls;
        self.foreign_type_impls = mark.foreign_type_impls;
        self.mint = mark.mint;
        self.intrinsic_types = mark.intrinsic_types;
        self.inst_data = mark.inst_data;
        self.type_inst = mark.type_inst;
        self.param_rows = mark.param_rows;
        self.future_elems = mark.future_elems;
        self.future_frames = mark.future_frames;
        self.sig_memo = mark.sig_memo;
        self.map_key_instantiation = mark.map_key_instantiation;
        self.truncate_types(mark.rows_len);
    }

    /// Trim the type rows and the three dispatch rows back to `len` —
    /// the three dispatch rows follow the rows.
    pub(crate) fn truncate_types(&mut self, len: u32) {
        self.types.rows.truncate(len as usize);
        self.vtables.truncate(len as usize);
        self.disposal.truncate(len as usize);
        self.yield_slot.truncate(len as usize);
    }

    // ---- the package's read doors ----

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

    /// The cached descriptor id for `(the base descriptor's id, args)`,
    /// if minted (L7: the key names the declaration — the base
    /// descriptor — never its spelling).
    pub(crate) fn find_iface_inst(&self, base: u32, args: &[TypeId]) -> Option<u32> {
        self.iface_inst.get(&(base, args.to_vec())).copied()
    }

    /// Cache a descriptor id under its `(base descriptor's id, args)`
    /// key.
    pub(crate) fn record_iface_inst(&mut self, base: u32, args: Vec<TypeId>, id: u32) {
        self.iface_inst.insert((base, args), id);
    }

    /// The `(base descriptor's id, args)` key a minted descriptor id
    /// was cached under — the substitution lane's reverse read (one id,
    /// one key).
    pub(crate) fn iface_inst_key_of(&self, id: u32) -> Option<(u32, Vec<TypeId>)> {
        self.iface_inst
            .iter()
            .find(|(_, &i)| i == id)
            .map(|(k, _)| k.clone())
    }

    /// The cached instantiation row for a generic's declaration slot
    /// and arguments, if minted.
    pub(crate) fn find_inst(&self, decl: &InPkg<AnyHandle>, args: &[TypeId]) -> Option<TypeId> {
        self.type_inst.get(&(decl.clone(), args.to_vec())).copied()
    }

    /// Cache an instantiation row under its `(declaration slot, args)`
    /// key.
    pub(crate) fn record_inst(&mut self, decl: InPkg<AnyHandle>, args: Vec<TypeId>, ty: TypeId) {
        self.type_inst.insert((decl, args), ty);
    }

    /// Every instantiation minted so far for a declaration slot — the
    /// member walk's deferred-pair substitution reads them, sorted on
    /// the row id by its caller.
    pub(crate) fn insts_of(&self, decl: &InPkg<AnyHandle>) -> Vec<(TypeId, Vec<TypeId>)> {
        self.type_inst
            .iter()
            .filter(|((n, _), _)| n == decl)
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

    /// Record a used type's crossable declared impls beside its row —
    /// the generic-body check's scratch substitution (its one writer;
    /// dies with the check's mark).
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

    /// the mirrored instantiations' `inst_data`, read
    pub(crate) fn inst_data(&self) -> &std::collections::HashMap<TypeId, (IdentId, Vec<TypeId>)> {
        &self.inst_data
    }

    /// Has the row been routed already (its `(decl, args)` record
    /// laid)? The ask lane's once-only gate.
    pub(crate) fn routed(&self, t: TypeId) -> bool {
        self.inst_data.contains_key(&t)
    }

    /// the `Future` element map, read — the async lanes' closed
    /// vocabulary
    pub(crate) fn future_elems(&self) -> &std::collections::HashMap<TypeId, TypeId> {
        &self.future_elems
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
    /// interned; the composing door calls it at every node). The three
    /// dispatch rows follow the rows.
    pub(crate) fn intern_row(&mut self, row: RutType) -> TypeId {
        let ty = self.types.intern(row);
        self.grow_dispatch(ty);
        ty
    }

    /// Create the row unconditionally — the per-site rows (frames,
    /// checkpoint enums, capture cells) keep `push` (Law 6: what stays
    /// outside the composing door). The three dispatch rows follow the
    /// rows.
    pub(crate) fn push_row(&mut self, row: RutType) -> TypeId {
        let ty = self.types.push(row);
        self.grow_dispatch(ty);
        ty
    }

    /// Keep the three dispatch rows as long as the type table after a
    /// mint — a fresh row starts empty (`None` everywhere).
    fn grow_dispatch(&mut self, ty: TypeId) {
        let i = ty.as_bits() as usize;
        while self.vtables.len() <= i {
            self.vtables.push(Vec::new());
        }
        while self.disposal.len() <= i {
            self.disposal.push(None);
        }
        while self.yield_slot.len() <= i {
            self.yield_slot.push(None);
        }
    }

    /// Fill a vtable slot — the dispatch fill's one write (the
    /// schedule's `build_vtables` and the mint's engine fills).
    pub(crate) fn fill_vtable(&mut self, ty: TypeId, slot: u32, fid: u32) {
        let i = ty.as_bits() as usize;
        while self.vtables.len() <= i {
            self.vtables.push(Vec::new());
        }
        let row = &mut self.vtables[i];
        while row.len() <= slot as usize {
            row.push(None);
        }
        row[slot as usize] = Some(fid);
    }

    /// Fill a type's disposal row — the `[disposal]` member's one
    /// write (the schedule's `disposal_impls`).
    pub(crate) fn set_disposal(&mut self, ty: TypeId, fid: u32) {
        let i = ty.as_bits() as usize;
        while self.disposal.len() <= i {
            self.disposal.push(None);
        }
        self.disposal[i] = Some(fid);
    }

    // ---- the finish doors (the walk's last act) ----

    /// Every vtable row grows to the final slot count — the shape the
    /// wire decode rebuilds, so encode → decode round-trips the table
    /// exactly.
    pub(crate) fn grow_vtables(&mut self, total_slots: u32) {
        for row in &mut self.vtables {
            if (row.len() as u32) < total_slots {
                row.resize(total_slots as usize, None);
            }
        }
    }

    /// The declared pairs: sorted and deduped — the wire and the pack
    /// must be byte-deterministic for the same source.
    pub(crate) fn sort_type_impls(&mut self) {
        #[allow(clippy::unnecessary_sort_by)]
        // the plan's grep gate forbids the key-sorting method spelling here
        self.type_impls.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
        self.type_impls.dedup();
    }

    /// Lay the mint registry's drained yield-slot table (the walk's
    /// finish; the drain answers the whole row-keyed table).
    pub(crate) fn set_yield_slots(&mut self, rows: Vec<Option<u32>>) {
        self.yield_slot = rows;
    }

    /// The program's tables, moved out — the walk's finish consumes
    /// them onto the `Program` (L1: the tables are the walk's, moved at
    /// the end).
    pub(crate) fn into_parts(self) -> ProgramTables {
        (
            self.types,
            self.ifaces,
            self.type_impls,
            self.vtables,
            self.disposal,
            self.yield_slot,
        )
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
