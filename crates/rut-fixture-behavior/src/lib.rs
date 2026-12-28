//! Shared effect-observation helpers for fixture providers. Provider
//! crates record observations here (or append to an env-named sink file)
//! so tests observe behavior through rows/files instead of static Rust
//! callbacks.

use std::sync::{Mutex, OnceLock};

fn effects() -> &'static Mutex<Vec<String>> {
    static LOG: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    LOG.get_or_init(|| Mutex::new(Vec::new()))
}

/// Record one effect line in the provider process's observation log.
pub fn record(msg: impl Into<String>) {
    effects().lock().unwrap().push(msg.into());
}

/// All recorded effects joined by newlines.
pub fn effects_text() -> String {
    effects().lock().unwrap().join("\n")
}

/// The last recorded effect, or empty when none.
pub fn last_effect() -> String {
    effects()
        .lock()
        .unwrap()
        .last()
        .cloned()
        .unwrap_or_default()
}

/// Clear the recorded effects.
pub fn reset() {
    effects().lock().unwrap().clear();
}

/// Append one line to the file named by `env_var` when set; otherwise
/// write it to the process stream (`stderr` chooses stderr). Used by the
/// print/rgh_host fixture rows to make effects observable in tests.
pub fn emit_line(env_var: &str, line: &str, to_stderr: bool) {
    #[cfg(not(target_os = "wasi"))]
    {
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
    }
    #[cfg(target_os = "wasi")]
    {
        let _ = env_var;
    }
    if to_stderr {
        eprintln!("{line}");
    } else {
        println!("{line}");
    }
}

/// Record an exit code into the env-named sink file when set; returns
/// true when the test sink absorbed it (caller returns normally), false
/// when the real process should exit.
pub fn record_exit(env_var: &str, code: i32) -> bool {
    #[cfg(not(target_os = "wasi"))]
    {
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
    }
    #[cfg(target_os = "wasi")]
    {
        let _ = (env_var, code);
    }
    false
}
