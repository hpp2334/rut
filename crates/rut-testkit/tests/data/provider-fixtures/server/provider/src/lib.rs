use rut_provider::{provider, sync_row, Opaque, RowOutcome};

pub fn subscribe(_bus: Opaque, _topic: String, _handler: String) -> RowOutcome<()> {
    RowOutcome::Ok(())
}
pub fn emit(_bus: Opaque, _topic: String, _handler: String) -> RowOutcome<()> {
    RowOutcome::Ok(())
}

provider!(
    package = "server",
    rows = [
        sync_row!(module = "index.rut", subscribe: (opaque, str, str) -> ()),
        sync_row!(module = "index.rut", emit: (opaque, str, str) -> ()),
    ]
);
