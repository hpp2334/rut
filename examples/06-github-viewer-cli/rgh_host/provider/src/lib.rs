//! Example 06's CLI-I/O provider rows. Tests observe output through env
//! sink files (`RUT_RGH_OUT`, `RUT_RGH_ERR`, `RUT_RGH_EXIT`); the real
//! binary writes stdout/stderr and exits with the brain's code.

use rut_abi::shape::TY_STR;
use rut_fixture_behavior::{emit_line, record_exit};
use rut_provider::{
    encode_outcome, provider, sync_row, Cursor, RowDef, RowOutcome, Shape, Trap, TrapKind, Wire,
};

pub fn out(s: String) -> RowOutcome<()> {
    emit_line("RUT_RGH_OUT", &s, false);
    if std::env::var_os("RUT_RGH_OUT").is_none() {
        use std::io::Write as _;
        let _ = std::io::stdout().flush();
    }
    RowOutcome::Ok(())
}

pub fn eprint(s: String) -> RowOutcome<()> {
    emit_line("RUT_RGH_ERR", &s, true);
    if std::env::var_os("RUT_RGH_ERR").is_none() {
        use std::io::Write as _;
        let _ = std::io::stderr().flush();
    }
    RowOutcome::Ok(())
}

pub fn write_file(path: String, data: Vec<u8>) -> RowOutcome<Option<String>> {
    match std::fs::write(&path, &data) {
        Ok(()) => RowOutcome::Ok(None),
        Err(e) => RowOutcome::Ok(Some(e.to_string())),
    }
}

pub fn append_file(path: String, data: Vec<u8>) -> RowOutcome<Option<String>> {
    use std::io::Write as _;
    let mut f = match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        Ok(f) => f,
        Err(e) => return RowOutcome::Ok(Some(e.to_string())),
    };
    match f.write_all(&data).and_then(|_| f.flush()) {
        Ok(()) => RowOutcome::Ok(None),
        Err(e) => RowOutcome::Ok(Some(e.to_string())),
    }
}

pub fn exit(code: i32) -> RowOutcome<()> {
    if !record_exit("RUT_RGH_EXIT", code) {
        std::process::exit(code);
    }
    RowOutcome::Ok(())
}

fn decode_str(cur: &mut Cursor<'_>) -> Result<String, Trap> {
    <String as Wire>::decode(cur)
}
fn decode_bytes(cur: &mut Cursor<'_>) -> Result<Vec<u8>, Trap> {
    <Vec<u8> as Wire>::decode(cur)
}

fn call_write(bytes: &[u8]) -> rut_provider::RowCallResult {
    let mut cur = Cursor::new(bytes);
    let path = match decode_str(&mut cur) {
        Ok(v) => v,
        Err(t) => return encode_outcome::<Option<String>>(RowOutcome::Failed(t)),
    };
    let data = match decode_bytes(&mut cur) {
        Ok(v) => v,
        Err(t) => return encode_outcome::<Option<String>>(RowOutcome::Failed(t)),
    };
    if cur.finish().is_err() {
        return encode_outcome::<Option<String>>(RowOutcome::Failed(Trap::new(
            TrapKind::Invalid,
            "trailing row args",
        )));
    }
    encode_outcome::<Option<String>>(write_file(path, data))
}

fn call_append(bytes: &[u8]) -> rut_provider::RowCallResult {
    let mut cur = Cursor::new(bytes);
    let path = match decode_str(&mut cur) {
        Ok(v) => v,
        Err(t) => return encode_outcome::<Option<String>>(RowOutcome::Failed(t)),
    };
    let data = match decode_bytes(&mut cur) {
        Ok(v) => v,
        Err(t) => return encode_outcome::<Option<String>>(RowOutcome::Failed(t)),
    };
    if cur.finish().is_err() {
        return encode_outcome::<Option<String>>(RowOutcome::Failed(Trap::new(
            TrapKind::Invalid,
            "trailing row args",
        )));
    }
    encode_outcome::<Option<String>>(append_file(path, data))
}

fn sync_only(_fut: u32, _bytes: &[u8]) -> Result<(), Trap> {
    Err(Trap::new(TrapKind::Invalid, "sync row called async"))
}

provider!(
    package = "rgh_host",
    rows = [
        sync_row!(module = "index.rut", out: (str) -> ()),
        sync_row!(module = "index.rut", eprint: (str) -> ()),
        RowDef {
            module: "index.rut",
            leaf: "write_file",
            type_params: 0,
            is_async: false,
            params_shape: || vec![Shape::elem(TY_STR), Shape::elem(rut_abi::shape::TY_BYTES)],
            ret_shape: || Shape::opt(Shape::elem(TY_STR)),
            call_sync: call_write,
            call_async: sync_only,
        },
        RowDef {
            module: "index.rut",
            leaf: "append_file",
            type_params: 0,
            is_async: false,
            params_shape: || vec![Shape::elem(TY_STR), Shape::elem(rut_abi::shape::TY_BYTES)],
            ret_shape: || Shape::opt(Shape::elem(TY_STR)),
            call_sync: call_append,
            call_async: sync_only,
        },
        sync_row!(module = "index.rut", exit: (i32) -> ()),
    ]
);
