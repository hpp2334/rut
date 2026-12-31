use rut_fixture_behavior::{last_effect, record};
use rut_provider::{opaque, provider, sync_row, Opaque, RowOutcome};

pub fn make_box(n: i64) -> RowOutcome<Opaque> {
    record(n.to_string());
    RowOutcome::Ok(opaque())
}
pub fn effect() -> RowOutcome<i64> {
    RowOutcome::Ok(last_effect().parse::<i64>().unwrap_or(0))
}

provider!(
    package = "weak_host",
    rows = [
        sync_row!(module = "index.rut", make_box: (int64) -> opaque),
        sync_row!(module = "index.rut", effect: () -> int64),
    ]
);
