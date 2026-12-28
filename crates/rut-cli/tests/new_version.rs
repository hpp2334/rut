use rut_cli::logic::new::full_version;

/// `--version` carries the Cargo package version only — no pin tag suffix.
#[test]
fn version_is_the_cargo_version() {
    assert_eq!(full_version(), env!("CARGO_PKG_VERSION"));
}
