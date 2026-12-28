use rut_fixture_behavior::record;
use rut_provider::{opaque, provider, sync_row, Opaque, RowOutcome};

pub fn id_i8(x: i8) -> RowOutcome<i8> {
    RowOutcome::Ok(x)
}
pub fn id_i64(x: i64) -> RowOutcome<i64> {
    RowOutcome::Ok(x)
}
pub fn id_u64(x: u64) -> RowOutcome<u64> {
    RowOutcome::Ok(x)
}
pub fn id_f64(x: f64) -> RowOutcome<f64> {
    RowOutcome::Ok(x)
}
pub fn id_bool(b: bool) -> RowOutcome<bool> {
    RowOutcome::Ok(b)
}
pub fn len_str(s: String) -> RowOutcome<i64> {
    RowOutcome::Ok(s.len() as i64)
}
pub fn sum_bytes(b: Vec<u8>) -> RowOutcome<i64> {
    RowOutcome::Ok(b.iter().map(|&x| x as i64).sum())
}
pub fn keep_str(s: String) -> RowOutcome<i64> {
    record(s.clone());
    RowOutcome::Ok(s.len() as i64)
}
pub fn keep_bytes(b: Vec<u8>) -> RowOutcome<i64> {
    RowOutcome::Ok(b.len() as i64)
}
pub fn make_ref() -> RowOutcome<Opaque> {
    RowOutcome::Ok(opaque())
}

provider!(
    package = "fastlane",
    rows = [
        sync_row!(module = "index.rut", id_i8: (i8) -> i8),
        sync_row!(module = "index.rut", id_i64: (i64) -> i64),
        sync_row!(module = "index.rut", id_u64: (u64) -> u64),
        sync_row!(module = "index.rut", id_f64: (f64) -> f64),
        sync_row!(module = "index.rut", id_bool: (bool) -> bool),
        sync_row!(module = "index.rut", len_str: (str) -> i64),
        sync_row!(module = "index.rut", sum_bytes: (bytes) -> i64),
        sync_row!(module = "index.rut", keep_str: (str) -> i64),
        sync_row!(module = "index.rut", keep_bytes: (bytes) -> i64),
        sync_row!(module = "index.rut", make_ref: () -> opaque),
    ]
);
