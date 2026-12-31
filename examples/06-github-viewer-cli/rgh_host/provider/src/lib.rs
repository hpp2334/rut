//! Example 06's CLI-I/O provider rows. Tests observe output through env
//! sink files (`RUT_RGH_OUT`, `RUT_RGH_ERR`, `RUT_RGH_EXIT`); the real
//! binary writes stdout/stderr and exits with the brain's code.

use rut_abi::shape::TY_STR;
use rut_fixture_behavior::{emit_line, record_exit};
use rut_provider::{
    encode_outcome, provider, sync_row, Cursor, RowDef, RowOutcome, RutBytesHandle, RutStrHandle,
    Shape, Trap, TrapKind, Wire,
};

pub fn out(s: RutStrHandle) -> RowOutcome<()> {
    emit_line("RUT_RGH_OUT", s.as_str(), false);
    if std::env::var_os("RUT_RGH_OUT").is_none() {
        use std::io::Write as _;
        let _ = std::io::stdout().flush();
    }
    RowOutcome::Ok(())
}

pub fn eprint(s: RutStrHandle) -> RowOutcome<()> {
    emit_line("RUT_RGH_ERR", s.as_str(), true);
    if std::env::var_os("RUT_RGH_ERR").is_none() {
        use std::io::Write as _;
        let _ = std::io::stderr().flush();
    }
    RowOutcome::Ok(())
}

pub fn write_file(path: RutStrHandle, data: RutBytesHandle) -> RowOutcome<Option<RutStrHandle>> {
    match std::fs::write(path.as_str(), data.as_slice()) {
        Ok(()) => RowOutcome::Ok(None),
        Err(e) => RowOutcome::Ok(Some(RutStrHandle::from(e.to_string()))),
    }
}

pub fn append_file(path: RutStrHandle, data: RutBytesHandle) -> RowOutcome<Option<RutStrHandle>> {
    use std::io::Write as _;
    let mut f = match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path.as_str())
    {
        Ok(f) => f,
        Err(e) => return RowOutcome::Ok(Some(RutStrHandle::from(e.to_string()))),
    };
    match f.write_all(data.as_slice()).and_then(|_| f.flush()) {
        Ok(()) => RowOutcome::Ok(None),
        Err(e) => RowOutcome::Ok(Some(RutStrHandle::from(e.to_string()))),
    }
}

pub fn exit(code: i32) -> RowOutcome<()> {
    if !record_exit("RUT_RGH_EXIT", code) {
        std::process::exit(code);
    }
    RowOutcome::Ok(())
}

fn call_write(bytes: &[u8]) -> rut_provider::RowCallResult {
    let mut cur = Cursor::new(bytes);
    let path = match <RutStrHandle as Wire>::decode(&mut cur) {
        Ok(v) => v,
        Err(t) => return encode_outcome::<Option<RutStrHandle>>(RowOutcome::Failed(t)),
    };
    let data = match <RutBytesHandle as Wire>::decode(&mut cur) {
        Ok(v) => v,
        Err(t) => return encode_outcome::<Option<RutStrHandle>>(RowOutcome::Failed(t)),
    };
    if cur.finish().is_err() {
        return encode_outcome::<Option<RutStrHandle>>(RowOutcome::Failed(Trap::new(
            TrapKind::Invalid,
            "trailing row args",
        )));
    }
    encode_outcome::<Option<RutStrHandle>>(write_file(path, data))
}

fn call_append(bytes: &[u8]) -> rut_provider::RowCallResult {
    let mut cur = Cursor::new(bytes);
    let path = match <RutStrHandle as Wire>::decode(&mut cur) {
        Ok(v) => v,
        Err(t) => return encode_outcome::<Option<RutStrHandle>>(RowOutcome::Failed(t)),
    };
    let data = match <RutBytesHandle as Wire>::decode(&mut cur) {
        Ok(v) => v,
        Err(t) => return encode_outcome::<Option<RutStrHandle>>(RowOutcome::Failed(t)),
    };
    if cur.finish().is_err() {
        return encode_outcome::<Option<RutStrHandle>>(RowOutcome::Failed(Trap::new(
            TrapKind::Invalid,
            "trailing row args",
        )));
    }
    encode_outcome::<Option<RutStrHandle>>(append_file(path, data))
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
