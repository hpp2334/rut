//! Example 06's CLI-I/O rows, supplied in-process by this embedding binary
//! (`kind: "rust"`). Tests observe output through env sink files
//! (`RUT_RGH_OUT`, `RUT_RGH_ERR`, `RUT_RGH_EXIT`); the real binary writes
//! stdout/stderr and exits with the brain's code.

use rut_host::rust::RustProvider;
use rut_host::{RutBytesHandle, RutStringHandle};

/// The `rgh_host` package's five typed host rows.
pub fn provider() -> rut_host::rust::RustProvider {
    RustProvider::new("rgh_host")
        .sync_row::<(RutStringHandle,), (), _>("index.rut", "out", |(s,)| {
            emit_line("RUT_RGH_OUT", s.as_str(), false);
            Ok(())
        })
        .sync_row::<(RutStringHandle,), (), _>("index.rut", "eprint", |(s,)| {
            emit_line("RUT_RGH_ERR", s.as_str(), true);
            Ok(())
        })
        .sync_row::<(RutStringHandle, RutBytesHandle), Option<RutStringHandle>, _>(
            "index.rut",
            "write_file",
            |(path, data)| {
                Ok(match std::fs::write(path.as_str(), data.as_slice()) {
                    Ok(()) => None,
                    Err(e) => Some(RutStringHandle::from(e.to_string())),
                })
            },
        )
        .sync_row::<(RutStringHandle, RutBytesHandle), Option<RutStringHandle>, _>(
            "index.rut",
            "append_file",
            |(path, data)| {
                use std::io::Write as _;
                let mut f = match std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path.as_str())
                {
                    Ok(f) => f,
                    Err(e) => return Ok(Some(RutStringHandle::from(e.to_string()))),
                };
                Ok(match f.write_all(data.as_slice()).and_then(|_| f.flush()) {
                    Ok(()) => None,
                    Err(e) => Some(RutStringHandle::from(e.to_string())),
                })
            },
        )
        .sync_row::<(i32,), (), _>("index.rut", "exit", |(code,)| {
            if !record_exit("RUT_RGH_EXIT", code) {
                std::process::exit(code);
            }
            Ok(())
        })
        .build()
        .expect("rgh_host rust provider rows")
}

fn emit_line(env_var: &str, line: &str, to_stderr: bool) {
    if let Some(path) = std::env::var_os(env_var) {
        use std::io::Write as _;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let _ = writeln!(f, "{line}");
            let _ = f.flush();
        }
        return;
    }
    use std::io::Write as _;
    if to_stderr {
        eprintln!("{line}");
        let _ = std::io::stderr().flush();
    } else {
        println!("{line}");
        let _ = std::io::stdout().flush();
    }
}

fn record_exit(env_var: &str, code: i32) -> bool {
    if let Some(path) = std::env::var_os(env_var) {
        use std::io::Write as _;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let _ = writeln!(f, "{code}");
            let _ = f.flush();
        }
        return true;
    }
    false
}
