use rut_fixture_behavior::emit_line;
use rut_provider::{provider, sync_row, RowOutcome};

pub fn print(line: String) -> RowOutcome<()> {
    emit_line("RUT_PRINT_SINK", &line, false);
    RowOutcome::Ok(())
}

provider!(
    package = "print",
    rows = [sync_row!(module = "index.rut", print: (str) -> ()),]
);
