use rut_provider::{provider, sync_row, Opaque, RowOutcome, RutStrHandle};

pub fn subscribe(_bus: Opaque, _topic: RutStrHandle, _handler: RutStrHandle) -> RowOutcome<()> {
    RowOutcome::Ok(())
}
pub fn emit(_bus: Opaque, _topic: RutStrHandle, _handler: RutStrHandle) -> RowOutcome<()> {
    RowOutcome::Ok(())
}

provider!(
    package = "server",
    rows = [
        sync_row!(module = "index.rut", subscribe: (opaque, str, str) -> ()),
        sync_row!(module = "index.rut", emit: (opaque, str, str) -> ()),
    ]
);
