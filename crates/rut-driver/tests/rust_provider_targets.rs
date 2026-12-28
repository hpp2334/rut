//! Rust host provider targets on `Compiled` and the neutral
//! `EngineInput` rust declaration lane: exact package `Spec`, compiled
//! demand row count, no artifact bytes, and rust + web-wasm coexistence.

use rut_driver::{Bundle, Manifest, Pkg, ProviderDecl, ProviderFileRecord, ProviderKind, Session};

fn rust_manifest(name: &str) -> Manifest {
    let mut m = Manifest::lib(name, &[]);
    m.host.providers.push(ProviderDecl::rust());
    m
}

fn compile_host_program(
    host_name: &str,
    host_src: &str,
    host_manifest: Manifest,
    host_files: Vec<ProviderFileRecord>,
    app_src: &str,
) -> (rut_driver::Compiled, rut_driver::bundle::Spec) {
    let host = Pkg::builder(host_name, host_src)
        .manifest(host_manifest)
        .provider_files(host_files)
        .build();
    let host_spec = host.spec().clone();
    let app = Pkg::builder("app", app_src)
        .manifest(Manifest::lib("app", &[host_name]))
        .build();
    let bundle = Bundle::builder().root("app").pkg(app).pkg(host).build();
    let compiled = Session::builder()
        .bundle(bundle)
        .build()
        .compile()
        .expect("the program compiles");
    assert!(compiled.diags().is_empty(), "{:?}", compiled.diags());
    (compiled, host_spec)
}

#[test]
fn rust_target_answers_exact_spec_and_compiled_demand_count() {
    let (compiled, spec) = compile_host_program(
        "myhost",
        "export host function ping(x: i32) -> i32;\n\
         export host function idle(x: i32) -> i32;\n",
        rust_manifest("myhost"),
        Vec::new(),
        "import { ping } from \"myhost\";\n\
         offer function main() -> i32 { return ping(41); }\n",
    );
    let targets = compiled.rust_provider_targets();
    assert_eq!(targets.len(), 1, "{targets:?}");
    assert_eq!(targets[0].package_name, "myhost");
    assert_eq!(targets[0].package_hash, spec.hash());
    assert_eq!(
        targets[0].row_count, 2,
        "both declared host rows are compiled demands for the exact Spec"
    );
    assert!(
        compiled.provider_targets().is_empty(),
        "a rust declaration has no artifact ProviderTarget row"
    );
    let input = compiled.into_engine_input().expect("engine input");
    assert!(
        input.providers.is_empty(),
        "a rust declaration has no artifact ProviderRecord"
    );
    assert_eq!(input.rust_declarations.len(), 1);
    let decl = &input.rust_declarations[0];
    assert_eq!(decl.package_name, "myhost");
    assert_eq!(decl.package_hash, spec.hash());
    assert_eq!(decl.abi, 1);
    assert_eq!(input.demands.len(), 2);
    assert!(input
        .demands
        .iter()
        .all(|d| d.package_hash == spec.hash() && d.package_name == "myhost"));
    input
        .validate_rust_declarations()
        .expect("clean rust declarations");
}

#[test]
fn mixed_rust_and_web_wasm_keeps_both_lanes() {
    let mut manifest = rust_manifest("mixed");
    manifest.host.providers.push(ProviderDecl {
        kind: ProviderKind::WebWasm,
        target: "wasm32-unknown-unknown".to_string(),
        artifact: "host/web-wasm/mixed.web.wasm".to_string(),
        abi: 1,
        imports: Vec::new(),
    });
    let bytes = b"web-wasm-provider-bytes".to_vec();
    let sha = rut_host::sha256(&bytes);
    let (compiled, spec) = compile_host_program(
        "mixed",
        "export host function ping(x: i32) -> i32;\n",
        manifest,
        vec![ProviderFileRecord {
            path: "host/web-wasm/mixed.web.wasm".to_string(),
            bytes: bytes.clone(),
        }],
        "import { ping } from \"mixed\";\n\
         offer function main() -> i32 { return ping(1); }\n",
    );
    let rust_targets = compiled.rust_provider_targets();
    assert_eq!(rust_targets.len(), 1);
    assert_eq!(rust_targets[0].package_name, "mixed");
    assert_eq!(rust_targets[0].package_hash, spec.hash());
    assert_eq!(rust_targets[0].row_count, 1);
    let targets = compiled.provider_targets();
    assert_eq!(targets.len(), 1, "only the web-wasm artifact is a target");
    assert_eq!(targets[0].package_name, "mixed");
    assert_eq!(targets[0].package_hash, spec.hash());
    assert_eq!(targets[0].kind, ProviderKind::WebWasm);
    assert_eq!(targets[0].artifact_path, "host/web-wasm/mixed.web.wasm");
    assert_eq!(targets[0].artifact_sha256, sha);
    let input = compiled.into_engine_input().expect("engine input");
    assert_eq!(input.providers.len(), 1);
    assert_eq!(input.providers[0].kind, ProviderKind::WebWasm);
    assert_eq!(input.providers[0].package_hash, spec.hash());
    assert_eq!(input.providers[0].artifact_bytes, bytes);
    assert_eq!(input.providers[0].artifact_sha256, sha);
    assert_eq!(input.rust_declarations.len(), 1);
    assert_eq!(input.rust_declarations[0].package_name, "mixed");
    assert_eq!(input.rust_declarations[0].package_hash, spec.hash());
    assert_eq!(input.rust_declarations[0].abi, 1);
    assert_eq!(input.demands.len(), 1);
    input
        .validate_rust_declarations()
        .expect("rust + web-wasm declarations coexist");
}

#[test]
fn rust_declaration_without_demands_reports_a_zero_row_target() {
    let host = Pkg::builder(
        "idlehost",
        "export function helper() -> i32 { return 7; }\n",
    )
    .manifest(rust_manifest("idlehost"))
    .build();
    let spec = host.spec().clone();
    let app = Pkg::builder("app", "offer function main() -> i32 { return 7; }\n")
        .manifest(Manifest::lib("app", &["idlehost"]))
        .build();
    let bundle = Bundle::builder().root("app").pkg(app).pkg(host).build();
    let compiled = Session::builder()
        .bundle(bundle)
        .build()
        .compile()
        .expect("the program compiles");
    assert!(compiled.diags().is_empty(), "{:?}", compiled.diags());
    let targets = compiled.rust_provider_targets();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].package_name, "idlehost");
    assert_eq!(targets[0].package_hash, spec.hash());
    assert_eq!(targets[0].row_count, 0);
    let input = compiled.into_engine_input().expect("engine input");
    assert_eq!(input.rust_declarations.len(), 1);
    assert_eq!(input.rust_declarations[0].package_hash, spec.hash());
    assert!(input.demands.is_empty());
    input
        .validate_rust_declarations()
        .expect("zero-demand rust declaration is valid");
}

#[test]
fn pure_rut_has_no_provider_targets_or_rust_declarations() {
    let app = Pkg::builder("app", "offer function main() -> i32 { return 7; }\n")
        .manifest(Manifest::lib("app", &[]))
        .build();
    let bundle = Bundle::builder().root("app").pkg(app).build();
    let compiled = Session::builder()
        .bundle(bundle)
        .build()
        .compile()
        .expect("the program compiles");
    assert!(compiled.diags().is_empty(), "{:?}", compiled.diags());
    assert!(compiled.provider_targets().is_empty());
    assert!(compiled.rust_provider_targets().is_empty());
    let input = compiled.into_engine_input().expect("engine input");
    assert!(input.providers.is_empty());
    assert!(input.rust_declarations.is_empty());
    input
        .validate_rust_declarations()
        .expect("empty declarations are valid");
}

#[test]
fn wasi_and_native_provider_targets_stay_artifact_only() {
    let triple = rut_host::host_target_triple().to_string();
    let rows = vec![
        (
            ProviderKind::Wasi,
            "wasm32-wasip3".to_string(),
            "host/wasi/wasm32-wasip3/w.wasm".to_string(),
        ),
        (
            ProviderKind::Native,
            triple.clone(),
            format!("host/native/{triple}/w.so"),
        ),
    ];
    for (kind, target, artifact) in rows {
        let mut manifest = Manifest::lib("art", &[]);
        manifest.host.providers.push(ProviderDecl {
            kind,
            target,
            artifact: artifact.clone(),
            abi: 1,
            imports: Vec::new(),
        });
        let bytes = format!("artifact-{kind:?}").into_bytes();
        let sha = rut_host::sha256(&bytes);
        let (compiled, spec) = compile_host_program(
            "art",
            "export host function ping(x: i32) -> i32;\n",
            manifest,
            vec![ProviderFileRecord {
                path: artifact.clone(),
                bytes: bytes.clone(),
            }],
            "import { ping } from \"art\";\n\
             offer function main() -> i32 { return ping(1); }\n",
        );
        assert!(
            compiled.rust_provider_targets().is_empty(),
            "artifact kind {kind:?} adds no rust target"
        );
        let targets = compiled.provider_targets();
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].package_name, "art");
        assert_eq!(targets[0].package_hash, spec.hash());
        assert_eq!(targets[0].kind, kind);
        assert_eq!(targets[0].artifact_path, artifact);
        assert_eq!(targets[0].artifact_sha256, sha);
        let input = compiled.into_engine_input().expect("engine input");
        assert_eq!(input.providers.len(), 1);
        assert_eq!(input.providers[0].kind, kind);
        assert_eq!(input.providers[0].package_hash, spec.hash());
        assert_eq!(input.providers[0].artifact_bytes, bytes);
        assert!(input.rust_declarations.is_empty());
        input
            .validate_rust_declarations()
            .expect("artifact-only input has no rust declarations");
    }
}
