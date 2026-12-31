use rut_provider::{provider, sync_row, Opaque, RowOutcome, RutStringHandle};

pub fn subscribe(
    _bus: Opaque,
    _topic: RutStringHandle,
    _handler: RutStringHandle,
) -> RowOutcome<()> {
    RowOutcome::Ok(())
}
pub fn emit(_bus: Opaque, _topic: RutStringHandle, _handler: RutStringHandle) -> RowOutcome<()> {
    RowOutcome::Ok(())
}

provider!(
    package = "server",
    rows = [
        sync_row!(module = "index.rut", subscribe: (opaque, string, string) -> ()),
        sync_row!(module = "index.rut", emit: (opaque, string, string) -> ()),
    ]
);
