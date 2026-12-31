use rut_provider::{provider, sync_row, RowOutcome};

pub fn fixture_ping() -> RowOutcome<bool> {
    RowOutcome::Ok(true)
}

provider!(
    package = "sse_fixture",
    rows = [sync_row!(module = "index.rut", fixture_ping: () -> boolean)]
);
