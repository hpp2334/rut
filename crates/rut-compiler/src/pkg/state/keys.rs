//! The Keys capsule: the type rows' keys — one memo from a row id to
//! its key, boot-seeded with the fixed prefix's two shapes.

use crate::vocab::types::{TyKind, TypeId, TypeTable, BOOT_LEN, OPT_ROWS};

use crate::keyed::{IfaceKey, TypeKey};

use super::Types;

#[derive(Clone)]
pub(crate) struct Keys {
    by_id: std::collections::HashMap<TypeId, TypeKey>,
    by_key: std::collections::HashMap<TypeKey, TypeId>,
    iface: std::collections::HashMap<u32, IfaceKey>,
    iface_by_key: std::collections::HashMap<IfaceKey, u32>,
}

impl Keys {
    /// Seed the boot rows: a non-optional boot row is `Fixed(id)`; an
    /// optional boot row is `Opt(Fixed(e))`.
    pub(crate) fn boot(table: &TypeTable) -> Keys {
        let mut keys = Keys {
            by_id: std::collections::HashMap::new(),
            by_key: std::collections::HashMap::new(),
            iface: std::collections::HashMap::new(),
            iface_by_key: std::collections::HashMap::new(),
        };
        for i in 0..BOOT_LEN {
            let id = TypeId::from_bits(i);
            let key = match table.kind(id) {
                TyKind::Opt { elem } => TypeKey::Opt(Box::new(TypeKey::Fixed(*elem))),
                _ => TypeKey::Fixed(id),
            };
            keys.record(id, key);
        }
        keys
    }

    /// The row a key answers, if any.
    pub(crate) fn lookup(&self, key: &TypeKey) -> Option<TypeId> {
        self.by_key.get(key).copied()
    }

    /// The key recorded for a row id.
    pub(crate) fn id_key(&self, ty: TypeId) -> Option<&TypeKey> {
        self.by_id.get(&ty)
    }

    /// Record a row's key at the row-creating door.
    pub(crate) fn record(&mut self, ty: TypeId, key: TypeKey) {
        if let TypeKey::Fixed(id) = &key {
            debug_assert!(!OPT_ROWS.contains(id));
        }
        self.by_key.insert(key.clone(), ty);
        self.by_id.insert(ty, key);
    }

    /// Record an interface descriptor's key at its mint.
    pub(crate) fn record_iface(&mut self, id: u32, key: IfaceKey) {
        self.iface_by_key.insert(key.clone(), id);
        self.iface.insert(id, key);
    }

    /// An interface descriptor's key, read.
    pub(crate) fn iface_key(&self, id: u32) -> Option<&IfaceKey> {
        self.iface.get(&id)
    }

    pub(crate) fn iface_id(&self, key: &IfaceKey) -> Option<u32> {
        self.iface_by_key.get(key).copied()
    }

    /// Roll back a reserved key: drop both directions only.
    pub(crate) fn forget(&mut self, key: &TypeKey) {
        if let Some(id) = self.by_key.remove(key) {
            self.by_id.remove(&id);
        }
    }
}

impl Types {
    /// Every recorded row key, for the bind pass that lays foreign
    /// inherent surfaces for the types a package actually placed.
    pub(crate) fn key_rows(&self) -> impl Iterator<Item = (TypeId, &TypeKey)> + '_ {
        self.keys.by_id.iter().map(|(&id, key)| (id, key))
    }

    /// A row's key, total for every live row: a boot row derives its
    /// fixed-prefix shape, every other row recorded its key at the row
    /// door.
    pub(crate) fn lookup_iface_key(&self, key: &IfaceKey) -> Option<u32> {
        self.keys.iface_id(key)
    }

    pub(crate) fn record_iface_inst_key(&mut self, key: IfaceKey, id: u32) {
        self.keys.record_iface(id, key);
    }

    pub(crate) fn key_of(&self, ty: TypeId) -> TypeKey {
        if ty.as_bits() < BOOT_LEN {
            return match self.types.kind(ty) {
                TyKind::Opt { elem } => TypeKey::Opt(Box::new(TypeKey::Fixed(*elem))),
                _ => TypeKey::Fixed(ty),
            };
        }
        self.keys
            .id_key(ty)
            .cloned()
            .unwrap_or_else(|| panic!("type id {ty} has no recorded key"))
    }
}
