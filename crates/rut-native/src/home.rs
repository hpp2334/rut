//! The env law's ONE home — the rut home directory as a HOST FACT.
//! `rut-driver` never reads env (its purity law: no fs, no net, no
//! walk, no `std::path`, no env — this crate is its counterpart), so
//! the conventional embedder depot's home
//! (`FileDepot::at(&mut fs, &rut_home())`) derives here and nowhere else.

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

#[cfg(test)]
mod tests {
    use super::rut_home;

    #[test]
    // Env mutation is safe under nextest's one-process-per-test model
    // (the suite's runner): this test owns its process's environment.
    fn the_home_is_the_override_then_the_default() {
        std::env::set_var("RUT_HOME", "/store-home");
        assert_eq!(rut_home(), "/store-home");
        std::env::remove_var("RUT_HOME");
        std::env::set_var("HOME", "/users/rut");
        assert_eq!(rut_home(), "/users/rut/.rut");
        std::env::remove_var("HOME");
        // degenerate: no override, no home — beside the cwd
        assert_eq!(rut_home(), ".rut");
    }
}
