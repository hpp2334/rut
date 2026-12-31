//! The type rows: identity, layout, instantiations — Law 2's `Types`.
//! A scope maps names to declarations ([`PkgScope`](crate::pkg::scope::PkgScope));
//! the types map structure to identity — the type-keyed and
//! structure-keyed tables live here, behind private fields and doors
//! named for their job. Body compilation (fused typecheck + codegen —
//! see `pkg::body`, the body compiler's surface) runs over what the
//! declare pass collected. Errors are Diags; a module with any diag
//! stops before emit.

use crate::vocab::types::*;
use rut_ast::lexer::token::{FloatSuffix, IntSuffix};
use rut_ast::sym;
use rut_ast::IdentId;
use rut_ast::Interner;
use rut_ast::*;

use crate::filed::{InFile, PkgFiled};
use crate::identity::Spec;
use crate::keyed::{GenericParamKey, IfaceDesc, IfaceKey, TypeKey};
use crate::module_tree::ModuleId;
use crate::session::files::ModuleFileSpan;

mod composing;
mod conformance;
mod keys;
mod types;

// The surface's re-exports (the stage-tree law): every item the owner files
// define that is named outside `state/` — the list the compiler produced —
// plus the record's own internal names. The name-world records live with
// the scope that keys them (`pkg::scope`); the type side imports them
// beside its own.
use crate::pkg::scope::InherentRow;
pub(crate) use composing::TypeComposing;
use keys::Keys;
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
/// key).
pub(crate) const IFACE_DECL_BASE: u32 = u32::MAX;

pub(crate) struct Types {
    /// the type-key memo: row id <-> key, boot-seeded; the one home of
    /// a row's identity
    keys: Keys,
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
    /// the generic-body check's foreign scratch rows — they stay; the
    /// check runs after every real compile, so no later compile reads
    /// them
    foreign_type_impls: std::collections::HashMap<TypeId, Vec<u32>>,
    /// intrinsic types bound from imported modules' exports (the v36
    /// linkage flag): the literal ban and the hidden-slot law read this
    /// set (a local intrinsic decl is answered by [`DeclSpec::Struct`](crate::keyed::DeclSpec) linkage).
    intrinsic_types: std::collections::HashSet<TypeId>,
    /// instantiated generic types: id -> (decl, type args)
    inst_data: std::collections::HashMap<TypeId, (IdentId, Vec<TypeId>)>,
    /// monomorphization cache: (the generic's declaration slot, type
    /// args) -> id — the key names the declaration (L7), never its
    /// spelling
    type_inst: std::collections::HashMap<(PkgFiled<AnyHandle>, Vec<TypeId>), TypeId>,
    /// The generic declarations' parameter placeholder rows, keyed by
    /// (the decl's own AST slot, the parameter's ident) — Law 5's
    /// parameter clause: a parameter has ONE row, laid when its
    /// declaration first spells it, and every later ask of the same
    /// declaration reads it. Two generics' `A` are two types.
    param_rows: std::collections::HashMap<GenericParamKey, TypeId>,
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
    /// the stored labels of `CaptureCell`/`Derived` rows, maintained with
    /// their row names so label contexts read a map, never rescan rows.
    stored_labels: std::collections::HashMap<TypeKey, crate::vocab::Name>,
    /// the package compile's label memo: each key label derives once.
    label_memo: std::cell::RefCell<crate::keyed::LabelMemo>,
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

impl Types {
    /// The program's ONE type world, empty: the boot rows and nothing
    /// else. The walk mints it once per program compile and lends it to
    /// every package compile and every emission (L1); the compile's
    /// table (a copy of the package's) is not a field (two compiles
    /// intern at once during a nested emission) — the doors that intern
    /// or look a name up take it as a parameter.
    pub(crate) fn new() -> Types {
        let types = TypeTable::boot();
        let keys = Keys::boot(&types);
        Types {
            keys,
            types,
            ifaces: Vec::new(),
            iface_inst: std::collections::HashMap::new(),
            type_impls: Vec::new(),
            vtables: Vec::new(),
            disposal: Vec::new(),
            foreign_type_impls: std::collections::HashMap::new(),
            intrinsic_types: std::collections::HashSet::new(),
            inst_data: std::collections::HashMap::new(),
            type_inst: std::collections::HashMap::new(),
            param_rows: std::collections::HashMap::new(),
            sig_memo: std::collections::HashMap::new(),
            map_key_instantiation: None,
            stored_labels: std::collections::HashMap::new(),
            label_memo: std::cell::RefCell::new(crate::keyed::LabelMemo::new()),
        }
    }

    /// Look a key up to its row id (the lowering's key -> row door).
    pub(crate) fn lookup_key(&self, key: &TypeKey) -> Option<TypeId> {
        if let TypeKey::Fixed(id) = key {
            return Some(*id);
        }
        self.keys.lookup(key)
    }

    /// The stored labels of `CaptureCell`/`Derived` rows, keyed for O(1)
    /// lookup by every compile-side label context.
    pub(crate) fn stored_labels(&self) -> &std::collections::HashMap<TypeKey, crate::vocab::Name> {
        &self.stored_labels
    }

    /// The compile's shared label memo, borrowed for one derivation pass.
    pub(crate) fn label_memo(&self) -> std::cell::RefMut<'_, crate::keyed::LabelMemo> {
        self.label_memo.borrow_mut()
    }

    fn record_stored_label(&mut self, key: &TypeKey, name: &crate::vocab::Name) {
        if matches!(key, TypeKey::CaptureCell { .. } | TypeKey::Derived { .. }) {
            self.stored_labels.insert(key.clone(), name.clone());
            self.label_memo.get_mut().clear();
        }
    }

    /// Set a row's stored name, keeping the stored-label map and label
    /// memo coherent for `CaptureCell`/`Derived` rows.
    pub(crate) fn set_row_name(&mut self, ty: TypeId, name: crate::vocab::Name) {
        if let Some(key) = self.keys.id_key(ty).cloned() {
            self.record_stored_label(&key, &name);
        }
        self.types.row_mut(ty).name = name;
    }

    pub(crate) fn forget_key(&mut self, key: &crate::keyed::TypeKey) {
        self.keys.forget(key);
        if self.stored_labels.remove(key).is_some() {
            self.label_memo.get_mut().clear();
        }
    }

    // ---- the package's read doors ----

    // ---- the name table's doors are free functions over the compile's
    // table (a copy of the package's; Decision 12: no `Types` holds the
    // table — two compiles intern at once during a nested emission) ----

    // ---- the table's read doors ----

    /// the type rows, read — `TypeTable`'s own doors (`kind`, `type_at`)
    /// answer through it
    pub(crate) fn table(&self) -> &TypeTable {
        &self.types
    }

    /// the interface descriptor table, read
    pub(crate) fn ifaces(&self) -> &[IfaceDesc] {
        &self.ifaces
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
    pub(crate) fn set_iface_methods(&mut self, id: u32, methods: Vec<crate::keyed::IfaceMethod>) {
        self.ifaces[id as usize].methods = methods;
    }

    /// The cached descriptor id for `(the base descriptor's id, args)`,
    /// if minted (L7: the key names the declaration — the base
    /// descriptor — never its spelling).
    pub(crate) fn find_iface_inst(&self, base: u32, args: &[TypeId]) -> Option<u32> {
        self.iface_inst.get(&(base, args.to_vec())).copied()
    }

    /// Cache a descriptor id under its `(base descriptor's id, args)`
    /// key and derive its key from the base descriptor's key.
    pub(crate) fn record_iface_inst(&mut self, base: u32, args: Vec<TypeId>, id: u32) {
        if let Some(IfaceKey::Decl { decl, .. }) = self.keys.iface_key(base).cloned() {
            let type_args: Vec<TypeKey> = args.iter().map(|&a| self.key_of(a)).collect();
            self.keys
                .record_iface(id, IfaceKey::Decl { decl, type_args });
        }
        self.iface_inst.insert((base, args), id);
    }

    /// Record a descriptor's key where its mint has no base key
    /// (a declaration descriptor).
    pub(crate) fn record_iface_key(&mut self, id: u32, key: IfaceKey) {
        self.keys.record_iface(id, key);
    }

    /// A descriptor's key, read.
    pub(crate) fn iface_key(&self, id: u32) -> Option<&IfaceKey> {
        self.keys.iface_key(id)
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
    pub(crate) fn find_inst(&self, decl: &PkgFiled<AnyHandle>, args: &[TypeId]) -> Option<TypeId> {
        self.type_inst.get(&(decl.clone(), args.to_vec())).copied()
    }

    /// Cache an instantiation row under its `(declaration slot, args)`
    /// key.
    pub(crate) fn record_inst(&mut self, decl: PkgFiled<AnyHandle>, args: Vec<TypeId>, ty: TypeId) {
        self.type_inst.insert((decl, args), ty);
    }

    /// Every instantiation minted so far for a declaration slot — the
    /// member walk's deferred-pair substitution reads them, sorted on
    /// the row id by its caller.
    pub(crate) fn insts_of(&self, decl: &PkgFiled<AnyHandle>) -> Vec<(TypeId, Vec<TypeId>)> {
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
    /// it stays safe because the check runs after every real compile).
    pub(crate) fn record_foreign_type_impls(&mut self, ty: TypeId, ids: Vec<u32>) {
        self.foreign_type_impls.insert(ty, ids);
    }

    /// Is `t`'s row marked intrinsic (the template mark propagated to a
    /// mirror instantiation)?
    pub(crate) fn is_intrinsic_row(&self, t: TypeId) -> bool {
        self.intrinsic_types.contains(&t)
    }

    /// the declared (type, interface) pairs, read — the vtable fill's
    /// one table
    pub(crate) fn type_impls(&self) -> &[(TypeId, u32)] {
        &self.type_impls
    }

    /// Record one declared `(type × interface)` pair the declared-fill
    /// table carries. Idempotent per pair: every
    /// collection point (the head's own clause, an instantiation's
    /// substituted rows, an imported type's surface rows, a boundary read)
    /// may run twice for one pair, and the table keeps exactly one row.
    /// The closed-row guard lives at the recording call sites (an open
    /// template row never reaches this table).
    pub(crate) fn record_impl(&mut self, ty: TypeId, iface_id: u32) {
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

    /// a type's row, mutated — the two layout mints that fill a
    /// reserved row in place (`instantiate`'s field pass, the frame
    /// mints' shells)
    pub(crate) fn row_mut(&mut self, t: TypeId) -> &mut RutType {
        self.types.row_mut(t)
    }

    // ---- the table's write doors ----

    /// Reuse the row for this key, or create it — the one structural
    /// door (Law 6: a shape is described, then interned; the composing
    /// door calls it at every node). Reuse is by KEY over `Keys::by_id`,
    /// never the base's `(name.id, inst, kind)` scan. The three dispatch
    /// rows follow the rows.
    pub(crate) fn intern_row(
        &mut self,
        kind: TyKind,
        key: TypeKey,
        name: crate::vocab::Name,
    ) -> TypeId {
        if let Some(ty) = self.keys.lookup(&key) {
            // A row reserved by `Types::place` before its children were
            // laid is an `Err` placeholder keyed at the same key; the
            // composing door fills it in place.
            if matches!(self.types.kind(ty), TyKind::Err) {
                self.record_stored_label(&key, &name);
                let row = self.types.row_mut(ty);
                row.kind = kind;
                row.name = name;
            }
            return ty;
        }
        let ty = self.types.push(RutType {
            name: name.clone(),
            kind,
        });
        self.record_stored_label(&key, &name);
        self.keys.record(ty, key);
        self.grow_dispatch(ty);
        ty
    }

    /// Create the row unconditionally — the per-site rows (`param_rows`)
    /// keep `push` (Law 6: what stays outside the composing door). The
    /// three dispatch rows follow the rows.
    pub(crate) fn push_row(
        &mut self,
        kind: TyKind,
        key: TypeKey,
        name: crate::vocab::Name,
    ) -> TypeId {
        let ty = self.types.push(RutType {
            name: name.clone(),
            kind,
        });
        self.record_stored_label(&key, &name);
        self.keys.record(ty, key);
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
    }

    // ---- the finish doors (the walk's last act) ----
}

// ---- the pre-scope mints ----
// The load's import rows, the graph walk's dep tables, the program check
// and the demand-side host rows run BEFORE a scope exists: they hold
// `&PkgFiles` and answer positions off the map. A position is minted
// FILED at the map's own doors; a file is entered only by a walk,
// never here.

/// Mint a synthesized row label: intern the spelling and carry the text
/// the mint site built — never read a spelling back out of the id.
pub(crate) fn mint(names: &mut Interner, s: &str) -> crate::vocab::Name {
    let id = names.intern(s);
    crate::vocab::Name::new(id, s)
}

pub(crate) fn field_vis_of(fvis: Option<rut_ast::Vis>) -> crate::vocab::types::FieldVis {
    match fvis {
        Some(rut_ast::Vis::Pub) => crate::vocab::types::FieldVis::Pub,
        Some(rut_ast::Vis::Pkg) => crate::vocab::types::FieldVis::Pkg,
        Some(rut_ast::Vis::Self_) | None => crate::vocab::types::FieldVis::Private,
    }
}

// ---- the body keys and instantiations ----

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum BodyNode {
    /// one free fn's declaration, FILED UNDER ITS PACKAGE (L7) —
    /// the key names the declaration, never its spelling
    Free(PkgFiled<Handle<FnNode>>),
    /// one method's declaration, filed under its package
    Method(PkgFiled<Handle<MethodDeclNode>>),
}

/// A monomorphization instantiation: fn key + generic substitution.
/// One body per key — no per-call-site variants.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct BodySpec {
    pub(crate) key: BodyNode,
    /// generic param → concrete type
    pub(crate) subst: Vec<(crate::vocab::Name, TypeId)>,
}

impl BodySpec {
    /// The plain instantiation: no substitution — the shape an eager
    /// root or a table lookup keys.
    pub(crate) fn plain(key: BodyNode) -> BodySpec {
        BodySpec { key, subst: vec![] }
    }
}
