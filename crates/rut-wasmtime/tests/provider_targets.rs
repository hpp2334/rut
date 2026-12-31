//! The neutral `EngineInput` rust declaration lane: exact package identity
//! with no artifact payload, alongside an artifact provider record for a
//! mixed rust + web-wasm package; validation refusals for non-rust kinds
//! and artifact/bytes presence.

mod common;

use common::*;
use rut_abi::provider::ProviderKind;
use rut_abi::shape::{Shape, TY_INT32};
use rut_host::{rust_declaration_from_record, EngineInput, ProviderRecord, RustProviderDecl};

const HASH: u64 = 0x0123_4567_89ab_cdef;

fn web_record() -> ProviderRecord {
    let bytes = b"web-provider-bytes".to_vec();
    let sha = rut_host::sha256(&bytes);
    ProviderRecord {
        package_name: "fixture".into(),
        package_hash: HASH,
        kind: ProviderKind::WebWasm,
        target: "wasm32-unknown-unknown".into(),
        artifact_path: "host/web-wasm/fixture.web.wasm".into(),
        abi: 1,
        imports: Vec::new(),
        artifact_sha256: sha,
        artifact_bytes: bytes,
    }
}

fn bare_rust_record() -> ProviderRecord {
    ProviderRecord {
        package_name: "fixture".into(),
        package_hash: HASH,
        kind: ProviderKind::Rust,
        target: String::new(),
        artifact_path: String::new(),
        abi: 1,
        imports: Vec::new(),
        artifact_sha256: [0u8; 32],
        artifact_bytes: Vec::new(),
    }
}

#[test]
fn engine_input_carries_rust_declaration_alongside_web_wasm_artifact() {
    let mut input = base_input(
        Vec::new(),
        Vec::new(),
        vec![demand(
            HASH,
            "index.rut",
            "ping",
            0,
            &[Shape::elem(TY_INT32)],
            Shape::elem(TY_INT32),
            false,
        )],
        vec![web_record()],
    );
    input.rust_declarations.push(RustProviderDecl {
        package_name: "fixture".into(),
        package_hash: HASH,
        abi: 1,
    });
    input
        .validate_rust_declarations()
        .expect("rust + web-wasm lanes coexist");
    assert_eq!(input.rust_declarations.len(), 1);
    let decl = &input.rust_declarations[0];
    assert_eq!(decl.package_name, "fixture");
    assert_eq!(decl.package_hash, HASH);
    assert_eq!(decl.abi, 1);
    assert_eq!(input.providers.len(), 1);
    assert_eq!(input.providers[0].kind, ProviderKind::WebWasm);
    assert_eq!(input.providers[0].package_hash, HASH);
}

#[test]
fn rust_declaration_validation_refuses_non_rust_kind_and_artifact_payloads() {
    let bare = bare_rust_record();
    let decl = rust_declaration_from_record(&bare).expect("bare rust record converts");
    assert_eq!(decl.package_name, "fixture");
    assert_eq!(decl.package_hash, HASH);
    assert_eq!(decl.abi, 1);

    let mut non_rust = bare.clone();
    non_rust.kind = ProviderKind::WebWasm;
    assert!(rust_declaration_from_record(&non_rust).is_err());

    let mut with_target = bare.clone();
    with_target.target = "wasm32-unknown-unknown".into();
    assert!(rust_declaration_from_record(&with_target).is_err());

    let mut with_path = bare.clone();
    with_path.artifact_path = "host/web-wasm/fixture.web.wasm".into();
    assert!(rust_declaration_from_record(&with_path).is_err());

    let mut with_bytes = bare.clone();
    with_bytes.artifact_bytes = vec![1, 2, 3];
    assert!(rust_declaration_from_record(&with_bytes).is_err());

    let mut with_sha = bare.clone();
    with_sha.artifact_sha256 = [7; 32];
    assert!(rust_declaration_from_record(&with_sha).is_err());

    let mut with_imports = bare.clone();
    with_imports.imports.push("browser:console".into());
    assert!(rust_declaration_from_record(&with_imports).is_err());

    let mut wrong_abi = bare.clone();
    wrong_abi.abi = 2;
    assert!(rust_declaration_from_record(&wrong_abi).is_err());
}

#[test]
fn engine_input_refuses_rust_in_artifact_lane_duplicates_and_bad_abi() {
    let mut input: EngineInput =
        base_input(Vec::new(), Vec::new(), Vec::new(), vec![bare_rust_record()]);
    let err = input
        .validate_rust_declarations()
        .expect_err("rust kind in the artifact provider lane is refused");
    assert!(err.contains("rust_declarations"), "{err}");

    input.providers.clear();
    input.rust_declarations = vec![
        RustProviderDecl {
            package_name: "fixture".into(),
            package_hash: HASH,
            abi: 1,
        },
        RustProviderDecl {
            package_name: "fixture".into(),
            package_hash: HASH,
            abi: 1,
        },
    ];
    let err = input
        .validate_rust_declarations()
        .expect_err("duplicate rust declaration is refused");
    assert!(err.contains("duplicate"), "{err}");

    input.rust_declarations.truncate(1);
    input.rust_declarations[0].abi = 2;
    assert!(input.validate_rust_declarations().is_err());
    input.rust_declarations[0].abi = 1;
    input.rust_declarations[0].package_name.clear();
    assert!(input.validate_rust_declarations().is_err());
}
