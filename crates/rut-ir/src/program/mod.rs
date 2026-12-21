//! The program IR — what one compiled unit IS: the [`Program`] and the
//! row vocabulary it stores (function and constant code, the export
//! rows, the instantiation ledger and generic templates).

mod async_rows;
mod code;
mod exports;
mod finish;
mod inst;
mod walk;

pub use async_rows::{AsyncKind, AsyncRow};
pub use code::{ConstVal, FuncCode, IfaceDesc, IfaceMethod};
pub use exports::{
    ExportedConst, ExportedFn, ExportedGenericFn, ExportedIface, ExportedInherent, ExportedMethod,
    ExportedType, Linkage, ModuleExports, MARKER_DISPOSAL, MARKER_NONE,
};
pub use inst::{
    canon, Canon, InstFn, InstFnKind, InstKey, InstTy, TemplateKind, TemplateRow, TemplateStub,
};
pub use walk::TypeSite;

use crate::types::{Repr, TypeId, TypeTable};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    pub name: String,
    /// the module's stable scope; `0` if unset
    pub scope: crate::id::ScopeId,
    /// the module's exports, for using modules — each row carries its
    /// `Name` label and id. A `Program` is one compiled unit and these
    /// are that unit's exports; the linked program carries the merged
    /// exports of every unit (`link.rs`).
    pub exports: ModuleExports,
    pub types: TypeTable,
    pub ifaces: Vec<IfaceDesc>,
    /// global trait-method slots: (trait id, method index)
    pub iface_slots: Vec<(u32, u32)>,
    /// the declared-conformance pairs: (type, interface instantiation),
    /// sorted. A type implements an interface only by being in this table.
    /// The ids are the packed `(scope, local)` bits (the v41 id law).
    pub type_impls: Vec<(TypeId, u32)>,
    /// per-scope vtables (the v41 id law): scope → type local → slot →
    /// func id — `vtables[t.scope_id()][t.local_id()]` is type `t`'s
    /// table, one entry per row of the mounted block. A scope this
    /// program never mounted carries an empty vec.
    pub vtables: Vec<Vec<Vec<Option<u32>>>>,
    /// per-scope disposal rows (the v41 id law): scope → type local →
    /// `Some(dispose func id)` when the type implements `Disposal` —
    /// the release path's table (the engine calls `dispose` at refcount
    /// zero; never a vtable slot). Module-local ids pre-link, global after.
    pub disposal_impls: Vec<Vec<Option<u32>>>,
    /// the engine-minted async rows (the registry law): the compiler's
    /// mints, id-keyed — one [`AsyncRow`] per weave, so the engine side
    /// looks the family up by (kind, key) and never re-derives a name.
    /// The ids are the LINKED program's: link moves a minting unit's
    /// losing instantiation mirrors onto their claims, like every
    /// other row.
    pub async_rows: Vec<AsyncRow>,
    /// per-scope Future::yield slots (the v41 id law): scope → type
    /// local → `Some(slot)` for a drivable frame type, `None` for
    /// every other mounted type row — drive's table. Born at the unit
    /// (the unit's own iface-slot index), merged at link
    /// first-writer-wins (the slot re-lays to the global iface
    /// enumeration; see [`Self::async_rows`]).
    pub yield_slot: Vec<Vec<Option<u32>>>,
    /// `type_repr[scope][local]` — the baked representation of the type
    /// `TypeId::pack(scope, local)` names (the id law: the machine nests
    /// by scope). Filled by [`Self::finish`]; empty on a unit's program.
    pub type_repr: Vec<Vec<Repr>>,
    /// per-function indices of reference-typed registers — the release
    /// path skips the type-table lookup per slot. Filled by
    /// [`Self::finish`]; empty on a unit's program.
    pub ref_regs: Vec<Vec<u16>>,
    /// per-type indices of reference-typed fields, for fused
    /// construction — nested like `type_repr`: scope → local → field
    /// indices. Filled by [`Self::finish`]; empty on a unit's program.
    pub data_ref_fields: Vec<Vec<Vec<u16>>>,
    /// per-function dispatch tags for `rut-vm-threaded` (one per op).
    /// Filled by [`Self::finish`]; empty on a unit's program.
    pub op_tags: Vec<Vec<u8>>,
    pub consts: Vec<ConstVal>,
    pub funcs: Vec<FuncCode>,
    /// the offers: the `offer fn`s, as `(name, fn id)` — the
    /// names the host calls by string. Offers face the host;
    /// `exports` face using modules.
    pub offers: Vec<(Box<str>, u32)>,
    /// the owner-anchored instantiation ledger (see [`InstTy`])
    pub inst_types: Vec<InstTy>,
    /// the owner-anchored instantiation fn ledger (see [`InstFn`])
    pub inst_fns: Vec<InstFn>,
    /// the generic-body templates (v22): placeholder compilations of
    /// every exported generic decl, appended after `funcs` — the index
    /// the link lane monomorphizes from (see [`TemplateRow`]). Empty on
    /// the linked program: templates serve the pre-link owner mount.
    pub templates: Vec<TemplateRow>,
    /// the template window's bound-member stubs (see [`TemplateStub`])
    pub template_stubs: Vec<TemplateStub>,
    /// the first fid of the template window (v22): every func at or
    /// above it is template-derived (an exported template, a nested
    /// instantiation the template pass cascaded to, or a lambda minted
    /// inside one) — the link lane's materialization rematerializes
    /// each against the request's arguments. `funcs.len()` when the
    /// module ships no templates.
    pub template_first_fid: u32,
    /// the template window's END (exclusive): the func count the
    /// module's own compilation ended at. Bodies the link lane
    /// materializes append BEYOND it
    /// — they are real instantiations, not window entries — so link's
    /// window drop stops here. `funcs.len()` on a fresh compile.
    pub template_end_fid: u32,
}

impl Program {
    /// A type's name — the display form of [`RutType::name`](crate::types::RutType):
    /// the row's own label, no lookup context.
    pub fn type_name(&self, id: TypeId) -> &str {
        &self.types.type_at(id).name.text
    }

    /// The function an offered name binds, if any. Linear over the
    /// (few) offers — the host calls by string, the table stores the
    /// text keys it was minted with.
    pub fn offer(&self, name: &str) -> Option<u32> {
        self.offers
            .iter()
            .find(|(n, _)| n.as_ref() == name)
            .map(|(_, f)| *f)
    }

    /// The async-row registry's door: the first row matching
    /// `(kind, key)`. Linear over the (few) rows — the
    /// [`Program::offer`] precedent: the consumer asks by ids,
    /// the table stores them.
    pub fn async_row(&self, kind: AsyncKind, key: &[TypeId]) -> Option<&AsyncRow> {
        self.async_rows
            .iter()
            .find(|r| r.kind == kind && r.key.as_slice() == key)
    }

    pub fn slot_of(&self, iface_id: u32, method: u32) -> Option<u32> {
        self.iface_slots
            .iter()
            .position(|&(t, m)| t == iface_id && m == method)
            .map(|i| i as u32)
    }
}
