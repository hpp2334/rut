//! The env law's home suite, moved verbatim from `src/home.rs`'s
//! inline `mod tests` (the test-home law): the override, the default,
//! and the degenerate answer, through the public face.

use rut_native::rut_home;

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
