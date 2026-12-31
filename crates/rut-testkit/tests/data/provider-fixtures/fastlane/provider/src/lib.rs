use rut_fixture_behavior::record;
use rut_provider::{
    opaque, provider, sync_row, Opaque, RowOutcome, RutBytesHandle, RutStringHandle,
};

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
pub fn len_str(s: RutStringHandle) -> RowOutcome<i64> {
    RowOutcome::Ok(s.len() as i64)
}
pub fn sum_bytes(b: RutBytesHandle) -> RowOutcome<i64> {
    RowOutcome::Ok(b.as_slice().iter().map(|&x| x as i64).sum())
}
pub fn keep_str(s: RutStringHandle) -> RowOutcome<i64> {
    record(s.to_string());
    RowOutcome::Ok(s.len() as i64)
}
pub fn keep_bytes(b: RutBytesHandle) -> RowOutcome<i64> {
    RowOutcome::Ok(b.len() as i64)
}
pub fn make_ref() -> RowOutcome<Opaque> {
    RowOutcome::Ok(opaque())
}

provider!(
    package = "fastlane",
    rows = [
        sync_row!(module = "index.rut", id_i8: (int8) -> int8),
        sync_row!(module = "index.rut", id_i64: (int64) -> int64),
        sync_row!(module = "index.rut", id_u64: (uint64) -> uint64),
        sync_row!(module = "index.rut", id_f64: (float64) -> float64),
        sync_row!(module = "index.rut", id_bool: (boolean) -> boolean),
        sync_row!(module = "index.rut", len_str: (string) -> int64),
        sync_row!(module = "index.rut", sum_bytes: (bytes) -> int64),
        sync_row!(module = "index.rut", keep_str: (string) -> int64),
        sync_row!(module = "index.rut", keep_bytes: (bytes) -> int64),
        sync_row!(module = "index.rut", make_ref: () -> opaque),
    ]
);
