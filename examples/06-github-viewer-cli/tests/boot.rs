//! The built binary boots and reaches the brain's usage law (exit 2).

#[test]
fn the_binary_boots_no_args_is_usage_exit_two() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_rgh"))
        .output()
        .expect("run the built rgh");
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "stderr:\n{err}");
    assert!(err.contains("usage: rgh --repo="), "stderr:\n{err}");
}
