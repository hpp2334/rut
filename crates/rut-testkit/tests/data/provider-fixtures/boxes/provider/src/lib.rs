use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use rut_provider::{opaque, provider, sync_row, Opaque, RowOutcome, RutStringHandle};

fn stores() -> &'static Mutex<BTreeMap<u32, BTreeMap<String, i64>>> {
    static S: OnceLock<Mutex<BTreeMap<u32, BTreeMap<String, i64>>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(BTreeMap::new()))
}

pub fn store_new() -> RowOutcome<Opaque> {
    let h = opaque();
    stores().lock().unwrap().insert(h.local(), BTreeMap::new());
    RowOutcome::Ok(h)
}
pub fn store_set(b: Opaque, k: RutStringHandle, v: i64) -> RowOutcome<()> {
    stores()
        .lock()
        .unwrap()
        .entry(b.local())
        .or_default()
        .insert(k.to_string(), v);
    RowOutcome::Ok(())
}
pub fn store_get(b: Opaque, k: RutStringHandle) -> RowOutcome<i64> {
    RowOutcome::Ok(
        stores()
            .lock()
            .unwrap()
            .get(&b.local())
            .and_then(|m| m.get(k.as_str()).copied())
            .unwrap_or(0),
    )
}
pub fn store_size(b: Opaque) -> RowOutcome<i64> {
    RowOutcome::Ok(
        stores()
            .lock()
            .unwrap()
            .get(&b.local())
            .map(|m| m.len() as i64)
            .unwrap_or(0),
    )
}

provider!(
    package = "boxes",
    rows = [
        sync_row!(module = "index.rut", store_new: () -> opaque),
        sync_row!(module = "index.rut", store_set: (opaque, string, int64) -> ()),
        sync_row!(module = "index.rut", store_get: (opaque, string) -> int64),
        sync_row!(module = "index.rut", store_size: (opaque) -> int64),
    ]
);
