//! The program IR — what one compiled program IS: the [`Program`]
//! and the row vocabulary it stores (function and constant code, the
//! export rows).

mod code;
mod exports;
mod finish;
mod walk;

pub use code::{ConstVal, FuncCode, IfaceDesc, IfaceMethod};
pub use exports::{
    ExportedConst, ExportedFn, ExportedGenericFn, ExportedIface, ExportedInherent, ExportedMethod,
    ExportedNamespace, ExportedType, Linkage, ModuleExports, MARKER_DISPOSAL, MARKER_NONE,
};
pub use walk::TypeSite;

use crate::types::{Repr, TypeId, TypeTable};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    pub name: String,
    pub types: TypeTable,
    pub ifaces: Vec<IfaceDesc>,
    /// global trait-method slots: (trait id, method index)
    pub iface_slots: Vec<(u32, u32)>,
    /// the declared-conformance pairs: (type, interface instantiation),
    /// sorted. A type implements an interface only by being in this table.
    pub type_impls: Vec<(TypeId, u32)>,
    /// per-type vtables: type → slot → func id — `vtables[t.as_bits()]`
    /// is type `t`'s table, one entry per slot minted for it.
    pub vtables: Vec<Vec<Option<u32>>>,
    /// per-type disposal rows: type → `Some(dispose func id)` when the
    /// type implements `Disposal` — the release path's table (the engine
    /// calls `dispose` at refcount zero; never a vtable slot).
    pub disposal_impls: Vec<Option<u32>>,
    /// `type_repr[ty.as_bits()]` — the baked representation of the type
    /// id `ty` names. Filled by [`Self::finish`]; empty before it.
    pub type_repr: Vec<Repr>,
    /// per-function indices of reference-typed registers — the release
    /// path skips the type-table lookup per slot. Filled by
    /// [`Self::finish`]; empty before it.
    pub ref_regs: Vec<Vec<u16>>,
    /// per-type indices of reference-typed fields, for fused
    /// construction: `data_ref_fields[t.as_bits()]` — field indices.
    /// Filled by [`Self::finish`]; empty before it.
    pub data_ref_fields: Vec<Vec<u16>>,
    /// per-function dispatch tags for `rut-vm-threaded` (one per op).
    /// Filled by [`Self::finish`]; empty before it.
    pub op_tags: Vec<Vec<u8>>,
    pub consts: Vec<ConstVal>,
    pub funcs: Vec<FuncCode>,
    /// the offers: the `offer fn`s, as `(name, fn id)` — the
    /// names the host calls by string. Offers face the host.
    pub offers: Vec<(Box<str>, u32)>,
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

    pub fn slot_of(&self, iface_id: u32, method: u32) -> Option<u32> {
        self.iface_slots
            .iter()
            .position(|&(t, m)| t == iface_id && m == method)
            .map(|i| i as u32)
    }
}
