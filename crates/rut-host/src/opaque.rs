//! The one symmetric opaque-handle owner: global handle dedupe/refcount over
//! provider-local handles plus the queued last-drop release list.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use crate::Trap;

#[derive(Clone, Copy, Debug)]
struct Entry {
    provider: usize,
    local: u32,
    refcount: u32,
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
        let global = self.next_global;
        self.next_global = self.next_global.wrapping_add(1).max(1);
        self.entries.insert(
            global,
            Entry {
                provider,
                local,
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
        if entry.provider != provider {
            return Err(Trap::new(
                rut_abi::TrapKind::Invalid,
                "foreign provider opaque handle",
            ));
        }
        Ok(entry.local)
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
        self.local_to_global.remove(&(entry.provider, entry.local));
        self.release_queue.push((entry.provider, entry.local));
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
    /// queued releases and all remaining live handles once per deduped local.
    pub(crate) fn bump_generation_and_drain(&mut self) -> Vec<(usize, u32)> {
        self.generation = self.generation.wrapping_add(1).max(1);
        let mut out = std::mem::take(&mut self.release_queue);
        let mut seen: Vec<(usize, u32)> = Vec::new();
        for (g, e) in std::mem::take(&mut self.entries) {
            let _ = g;
            let key = (e.provider, e.local);
            if !seen.contains(&key) {
                seen.push(key);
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
