//! The one symmetric opaque-handle owner: global handle dedupe/refcount over
//! provider-local handles and in-process Rust payloads, plus the queued
//! last-drop release list.

use std::any::Any;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, OnceLock};

use crate::Trap;

/// The one shared opaque-table owner: `ProviderDriver` and `HostOpaque`
/// payload/nil tokens all use this table, so provider-local handles and
/// in-process Rust payloads share one allocation sequence and generation.
pub(crate) fn shared_opaque_table() -> Arc<Mutex<OpaqueTable>> {
    static SHARED: OnceLock<Arc<Mutex<OpaqueTable>>> = OnceLock::new();
    SHARED
        .get_or_init(|| Arc::new(Mutex::new(OpaqueTable::new())))
        .clone()
}

enum EntryKind {
    Local { provider: usize, local: u32 },
    Payload(Arc<dyn Any + Send + Sync>),
}

struct Entry {
    kind: EntryKind,
    refcount: u32,
}

impl fmt::Debug for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            EntryKind::Local { provider, local } => f
                .debug_struct("Local")
                .field("provider", provider)
                .field("local", local)
                .field("refcount", &self.refcount)
                .finish(),
            EntryKind::Payload(_) => f
                .debug_struct("Payload")
                .field("refcount", &self.refcount)
                .finish(),
        }
    }
}

/// Shared opaque table owner held by `HostOpaque` tokens and `ProviderDriver`.
pub(crate) struct OpaqueOwner {
    pub(crate) table: Arc<Mutex<OpaqueTable>>,
}

#[derive(Debug)]
pub(crate) struct OpaqueTable {
    pub(crate) generation: u64,
    next_global: u32,
    entries: BTreeMap<u32, Entry>,
    local_to_global: BTreeMap<(usize, u32), u32>,
    release_queue: Vec<(usize, u32)>,
}

impl OpaqueTable {
    pub(crate) fn new() -> OpaqueTable {
        OpaqueTable {
            generation: 1,
            next_global: 1,
            entries: BTreeMap::new(),
            local_to_global: BTreeMap::new(),
            release_queue: Vec::new(),
        }
    }

    fn alloc_global(&mut self) -> u32 {
        let global = self.next_global;
        self.next_global = self.next_global.wrapping_add(1).max(1);
        global
    }

    /// Mint an in-process Rust payload behind a fresh global handle.
    pub(crate) fn mint_payload(&mut self, payload: Arc<dyn Any + Send + Sync>) -> u32 {
        let global = self.alloc_global();
        self.entries.insert(
            global,
            Entry {
                kind: EntryKind::Payload(payload),
                refcount: 1,
            },
        );
        global
    }

    /// Read the in-process payload behind a current token; nil, stale, and
    /// non-payload (provider-local) handles are Invalid traps.
    pub(crate) fn payload(
        &self,
        generation: u64,
        global: u32,
    ) -> Result<Arc<dyn Any + Send + Sync>, Trap> {
        if global == 0 {
            return Err(Trap::new(
                rut_abi::TrapKind::Invalid,
                "nil host opaque has no in-process payload",
            ));
        }
        self.token_current(generation, global)?;
        let entry = self
            .entries
            .get(&global)
            .ok_or_else(|| Trap::new(rut_abi::TrapKind::Invalid, "stale host opaque token"))?;
        match &entry.kind {
            EntryKind::Payload(payload) => Ok(payload.clone()),
            EntryKind::Local { .. } => Err(Trap::new(
                rut_abi::TrapKind::Invalid,
                "host opaque handle has no Rust-hosted payload",
            )),
        }
    }

    /// Intern a provider-local handle into the global table, deduping to one
    /// global handle per `(provider, local)` and adding one refcount pin.
    pub(crate) fn intern_local(&mut self, provider: usize, local: u32) -> u32 {
        if local == 0 {
            return 0;
        }
        if let Some(&global) = self.local_to_global.get(&(provider, local)) {
            if let Some(e) = self.entries.get_mut(&global) {
                e.refcount = e.refcount.saturating_add(1);
                return global;
            }
        }
        let global = self.alloc_global();
        self.entries.insert(
            global,
            Entry {
                kind: EntryKind::Local { provider, local },
                refcount: 1,
            },
        );
        self.local_to_global.insert((provider, local), global);
        global
    }

    /// Translate a global handle back to the provider-local handle of
    /// `provider`. A nil handle maps to local 0; a foreign/unknown handle is
    /// an Invalid fault.
    pub(crate) fn local_of(&self, provider: usize, global: u32) -> Result<u32, Trap> {
        if global == 0 {
            return Ok(0);
        }
        let entry = self.entries.get(&global).ok_or_else(|| {
            Trap::new(
                rut_abi::TrapKind::Invalid,
                "unknown/stale global opaque handle",
            )
        })?;
        match &entry.kind {
            EntryKind::Local { provider: p, local } => {
                if *p != provider {
                    return Err(Trap::new(
                        rut_abi::TrapKind::Invalid,
                        "foreign provider opaque handle",
                    ));
                }
                Ok(*local)
            }
            EntryKind::Payload(_) => Err(Trap::new(
                rut_abi::TrapKind::Invalid,
                "opaque handle is not a provider-local handle",
            )),
        }
    }

    pub(crate) fn retain(&mut self, global: u32) -> i32 {
        if global == 0 {
            return -1;
        }
        match self.entries.get_mut(&global) {
            Some(e) => {
                e.refcount = e.refcount.saturating_add(1);
                0
            }
            None => -1,
        }
    }

    /// Drop one pin; unknown positive handles are an idempotent no-op (0),
    /// malformed `<= 0` returns -1.
    pub(crate) fn drop_handle(&mut self, global: u32) -> i32 {
        if global == 0 {
            return -1;
        }
        let Some(e) = self.entries.get_mut(&global) else {
            return 0;
        };
        if e.refcount > 1 {
            e.refcount -= 1;
            return 0;
        }
        let entry = self.entries.remove(&global).expect("just read");
        if let EntryKind::Local { provider, local } = entry.kind {
            self.local_to_global.remove(&(provider, local));
            self.release_queue.push((provider, local));
        }
        0
    }

    pub(crate) fn drop_token(&mut self, generation: u64, global: u32) {
        if global == 0 || generation != self.generation {
            return;
        }
        let _ = self.drop_handle(global);
    }

    pub(crate) fn retain_token(&mut self, generation: u64, global: u32) {
        if global == 0 || generation != self.generation {
            return;
        }
        let _ = self.retain(global);
    }

    pub(crate) fn token_current(&self, generation: u64, global: u32) -> Result<(), Trap> {
        if global == 0 {
            return Ok(());
        }
        if generation != self.generation || !self.entries.contains_key(&global) {
            return Err(Trap::new(
                rut_abi::TrapKind::Invalid,
                "stale host opaque token",
            ));
        }
        Ok(())
    }

    pub(crate) fn take_release_queue(&mut self) -> Vec<(usize, u32)> {
        std::mem::take(&mut self.release_queue)
    }

    /// Terminal-reset release authority: atomically bump generation, drain
    /// queued releases and all remaining live handles once per deduped local;
    /// remaining in-process payloads drop once as their entries are removed.
    pub(crate) fn bump_generation_and_drain(&mut self) -> Vec<(usize, u32)> {
        self.generation = self.generation.wrapping_add(1).max(1);
        let mut out = std::mem::take(&mut self.release_queue);
        let mut seen: Vec<(usize, u32)> = Vec::new();
        for (g, e) in std::mem::take(&mut self.entries) {
            let _ = g;
            if let EntryKind::Local { provider, local } = e.kind {
                let key = (provider, local);
                if !seen.contains(&key) {
                    seen.push(key);
                }
            }
        }
        self.local_to_global.clear();
        for key in seen {
            if !out.contains(&key) {
                out.push(key);
            }
        }
        out
    }
}
