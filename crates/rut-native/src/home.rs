//! The env law's ONE home — the rut home directory as a HOST FACT.
//! `rut-driver` never reads env (its purity law: no fs, no net, no
//! walk, no `std::path`, no env — this crate is its counterpart), so
//! the conventional embedder depot's home
//! (`FileDepot::at(&mut fs, &rut_home_key()?)`) derives here and nowhere
//! else.

/// `$RUT_HOME` — the global rut home directory: the env override,
/// else `~/.rut` (`$HOME`; no `HOME` at all, the degenerate `.rut`
/// beside the working directory). A `String`, not a `Path` — the
/// driver's purity law; callers wrap it. Read per call: a caller (or
/// test fixture) that swaps the env mid-process is answered with the
/// world it now sees.
pub fn rut_home() -> String {
    if let Some(home) = std::env::var_os("RUT_HOME") {
        return home.to_string_lossy().into_owned();
    }
    match std::env::var_os("HOME") {
        Some(home) => format!("{}/.rut", home.to_string_lossy()),
        None => ".rut".into(),
    }
}

/// The rut home as a rooted [`rut_driver::Key`] — the host boundary
/// resolves the env string once against the current directory.
pub fn rut_home_key() -> std::io::Result<rut_driver::Key> {
    crate::source::resolve_cwd(std::path::Path::new(&rut_home()))
}
