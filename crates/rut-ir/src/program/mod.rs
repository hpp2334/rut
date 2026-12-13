//! The program IR — what one compiled unit IS: the [`Program`] and the
//! row vocabulary it stores (function and constant code, the export
//! rows, the instantiation ledger and generic templates).

mod async_rows;
mod code;
mod exports;
mod inst;

pub use async_rows::{AsyncKind, AsyncRow};
pub use code::{ConstVal, FuncCode, IfaceDesc, IfaceMethod};
pub use exports::{
    ExportedConst, ExportedFn, ExportedGenericFn, ExportedIface, ExportedInherent, ExportedMethod,
    ExportedType, Linkage, ModuleExports, MARKER_DISPOSAL, MARKER_NONE,
};
pub use inst::{InstFn, InstFnKind, InstTy, TemplateKind, TemplateRow, TemplateStub};

use crate::sym::{IdentId, Interner};
use crate::types::{TypeId, TypeTable};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    pub name: String,
    /// the module's stable scope; `0` if unset
    pub scope: crate::id::ScopeId,
    /// the name context for every [`IdentId`] in this program — type
    /// names, field names, trait/method names, function names, entry
    /// points, and the in-memory [`ModuleExports`]. Self-contained:
    /// every name the program uses is interned here.
    pub interner: Interner,
    /// the module's exports, for using modules — names are ids into
    /// this program's interner. A `Program` is one compiled unit and
    /// these are that unit's exports; the linked program carries the
    /// merged exports of every unit (`link.rs`).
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
    /// looks the family up by (kind, key) and never re-derives a name
    pub async_rows: Vec<AsyncRow>,
    /// the per-frame-type Future::yield slot (the drain of the
    /// compiler's `frame_yield_slot` map): `(frame row, slot)` —
    /// drive's table, precomputed by the image
    pub frame_yield_slots: Vec<(TypeId, u32)>,
    pub consts: Vec<ConstVal>,
    pub funcs: Vec<FuncCode>,
    /// the entry points: the `entry fn`s, as `(name, fn id)` — the
    /// names the host calls by string. Entry points face the host;
    /// `exports` face using modules.
    pub entry_points: Vec<(IdentId, u32)>,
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
    /// The text of an interned name in this program.
    pub fn name_of(&self, id: IdentId) -> &str {
        self.interner.name(id)
    }

    /// A type's name — the display form of [`RutType::name`](crate::types::RutType).
    pub fn type_name(&self, id: TypeId) -> &str {
        self.interner.name(self.types.type_at(id).name)
    }

    /// A function's name.
    pub fn func_name(&self, f: &FuncCode) -> &str {
        self.interner.name(f.name)
    }

    /// The function an entry-point name binds, if any. Linear over the
    /// (few) entry points — the host calls by string, the table stores
    /// ids.
    pub fn entry_point(&self, name: &str) -> Option<u32> {
        self.entry_points
            .iter()
            .find(|(n, _)| self.interner.name(*n) == name)
            .map(|(_, f)| *f)
    }

    /// The async-row registry's door: the first row matching
    /// `(kind, key)`. Linear over the (few) rows — the
    /// [`Program::entry_point`] precedent: the consumer asks by ids,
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
