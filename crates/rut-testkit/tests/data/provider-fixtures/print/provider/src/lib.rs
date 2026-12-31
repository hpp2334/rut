use rut_fixture_behavior::emit_line;
use rut_provider::{provider, sync_row, RowOutcome, RutStringHandle};

pub fn print(line: RutStringHandle) -> RowOutcome<()> {
    emit_line("RUT_PRINT_SINK", line.as_str(), false);
    RowOutcome::Ok(())
}

provider!(
    package = "print",
    rows = [sync_row!(module = "index.rut", print: (string) -> ()),]
);
