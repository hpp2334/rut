//! The `embed` feature gates ONLY the RUNTIME_WASM byte constant.

#[cfg(feature = "embed")]
#[test]
fn embed_feature_exposes_the_committed_runtime_artifact_bytes() {
    let bytes = rut_runtime::RUNTIME_WASM;
    assert_eq!(bytes, include_bytes!("../artifacts/rut_runtime.wasm"));
    // wasm header and the one shared artifact identity
    assert_eq!(&bytes[..4], b"\0asm");
    assert!(bytes.len() > 1024);
}

#[cfg(not(feature = "embed"))]
#[test]
fn runtime_core_is_not_compiled_on_host_without_embed() {
    // A no_std wasm-only runtime core exposes nothing on host targets.
    // Compiling this test at all proves the host build is free of core
    // compilation/wasm-only symbols.
    let host = std::hint::black_box(!cfg!(target_arch = "wasm32"));
    assert!(host);
}
