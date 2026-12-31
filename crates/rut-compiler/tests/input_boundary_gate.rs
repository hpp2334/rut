//! The compiler parsed-input boundary gate (initial): the package model is
//! the only parse home, the compiler consumes one static-dispatch input
//! trait (`PackageInput`) defined once in `src/input.rs`, and compiler
//! source holds no parser, no raw input rows, and no second package model.

use std::path::{Path, PathBuf};

fn crate_src(crate_name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .join("crates")
        .join(crate_name)
        .join("src")
}

fn rs_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(at) = stack.pop() {
        for entry in std::fs::read_dir(&at).expect("read src dir") {
            let entry = entry.expect("src dir entry");
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// Strip comments and string-literal content so prose cannot fake a token.
fn code_only(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0;
    let n = bytes.len();
    while i < n {
        if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'/' {
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
            let mut depth = 1;
            i += 2;
            while i < n && depth > 0 {
                if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && i + 1 < n && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            out.push(' ');
            continue;
        }
        if bytes[i] == b'"' {
            out.push('"');
            i += 1;
            while i < n {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.push('"');
            continue;
        }
        let c = text[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// Strip line/block comments but keep string contents so a source gate can
/// see duplicated runtime export names.
fn comment_free(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0;
    let n = bytes.len();
    while i < n {
        if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'/' {
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
            let mut depth = 1;
            i += 2;
            while i < n && depth > 0 {
                if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && i + 1 < n && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            out.push(' ');
            continue;
        }
        let c = text[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

#[test]
fn package_input_is_defined_once_in_input_rs() {
    let compiler = crate_src("rut-compiler");
    let mut defs = Vec::new();
    for path in rs_files(&compiler) {
        let rel = path
            .strip_prefix(&compiler)
            .expect("under compiler src")
            .to_string_lossy()
            .replace('\\', "/");
        let code = code_only(&std::fs::read_to_string(&path).expect("read compiler file"));
        if code.contains("trait PackageInput") {
            defs.push(rel);
        }
    }
    assert_eq!(
        defs,
        vec!["input.rs".to_string()],
        "PackageInput is defined once in input.rs"
    );
    let input =
        code_only(&std::fs::read_to_string(compiler.join("input.rs")).expect("read input.rs"));
    for method in [
        "fn spec(",
        "fn modules(",
        "fn names(",
        "fn deps(",
        "fn dev_deps(",
        "fn capabilities(",
        "fn declared_by(",
        "fn engine_builtin(",
    ] {
        assert!(input.contains(method), "PackageInput carries `{method}`");
    }
    assert!(
        !input.contains("dyn PackageInput"),
        "the input seam is static dispatch only (no trait objects)"
    );
}

#[test]
fn the_compiler_holds_no_parser_or_retired_input_row() {
    let compiler = crate_src("rut-compiler");
    let mut hits = Vec::new();
    for path in rs_files(&compiler) {
        let rel = path
            .strip_prefix(&compiler)
            .expect("under compiler src")
            .to_string_lossy()
            .replace('\\', "/");
        let code = code_only(&std::fs::read_to_string(&path).expect("read compiler file"));
        for token in [
            "Doc::parse(",
            "parse_with_recover(",
            "StagedPkg",
            "ModuleSource",
            "SpecLookup",
            "SpecEdge",
            "MidMiss",
            "stage_children",
            "resolve_graph",
            "own_edges",
            "own_edge_sites",
            "parse_doc",
            "serde_json",
            "Box<dyn PackageInput>",
            "LoadedPackages",
            "render_diags",
            "root_ast_json",
            "wasm_dump",
            "fn host_rows",
            "dump_of",
            "rut_wasmcheck",
        ] {
            if code.contains(token) {
                hits.push(format!("{rel}: `{token}`"));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "compiler src holds no parser/loader row:\n{}",
        hits.join("\n")
    );
}

#[test]
fn the_package_model_is_the_only_package_source_parse_home() {
    let driver = crate_src("rut-driver");
    let mut parse_hits = Vec::new();
    for path in rs_files(&driver) {
        let rel = path
            .strip_prefix(&driver)
            .expect("under driver src")
            .to_string_lossy()
            .replace('\\', "/");
        let code = code_only(&std::fs::read_to_string(&path).expect("read driver file"));
        if code.contains("Doc::parse(") || code.contains("parse_with_recover(") {
            parse_hits.push(rel);
        }
    }
    assert_eq!(
        parse_hits,
        vec!["package/module.rs".to_string()],
        "the package model's module parse entry is the one source parse home"
    );
    let module = code_only(
        &std::fs::read_to_string(driver.join("package/module.rs")).expect("read module.rs"),
    );
    assert!(
        module.contains("struct ParsedModule"),
        "the parsed source representation lives in package/module.rs"
    );
    assert!(
        module.contains("impl rut_compiler::PackageInput for PackageData"),
        "the package model implements PackageInput"
    );
}

#[test]
fn package_metadata_and_identity_parse_live_only_in_the_package_model() {
    let compiler = crate_src("rut-compiler");
    let rust_files = rs_files(&compiler);
    for gone in ["manifest.rs", "identity.rs"] {
        assert!(
            rust_files
                .iter()
                .all(|p| p.file_name().and_then(|n| n.to_str()) != Some(gone)),
            "the compiler carries no `{gone}` module"
        );
    }
    let mut hits = Vec::new();
    for path in rust_files {
        let rel = path
            .strip_prefix(&compiler)
            .expect("under compiler src")
            .to_string_lossy()
            .replace('\\', "/");
        let code = code_only(&std::fs::read_to_string(&path).expect("read compiler file"));
        for token in [
            "struct Manifest",
            "struct ManifestError",
            "struct Builtin {",
            "struct HostProviders",
            "struct ProviderDecl",
            "struct Version",
            "enum VersionRequest",
            "struct DepDescriptor",
            "struct BadSpec",
            "enum ProviderKind",
            "fn valid_version",
            "fn valid_version_request",
            "fn version_satisfies",
            "fn valid_registry_origin",
            "fn url_origin",
            "fn valid_pkg_name",
            "fn identity(",
            "fn parse_identity",
            "fn is_identity",
            "DEPS_DIR",
            "parse_manifest",
            "Spec::parse",
            "Spec::of",
        ] {
            if code.contains(token) {
                hits.push(format!("{rel}: `{token}`"));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "compiler src holds no manifest/identity/version parser or validator:\n{}",
        hits.join("\n")
    );
}

/// The intrinsic lowering view references the one canonical
/// `rut-abi::runtime::IntrinsicTable` catalog: the old `Native*`
/// vocabulary and `builtin_export` map are gone, `IntrinsicTable` exists
/// once in `keyed/intrinsic.rs`, and the lowering lane carries no second
/// runtime-export/signature list.
#[test]
fn intrinsic_lowering_view_uses_the_canonical_abi_catalog() {
    let compiler = crate_src("rut-compiler");
    let mut hits = Vec::new();
    for path in rs_files(&compiler) {
        let rel = path
            .strip_prefix(&compiler)
            .expect("under compiler src")
            .to_string_lossy()
            .replace('\\', "/");
        let code = code_only(&std::fs::read_to_string(&path).expect("read compiler file"));
        for token in [
            "NativeTable",
            "NativeEntry",
            "NativeId",
            "NativeShape",
            "SlotHost",
            "builtin_export",
        ] {
            if code.contains(token) {
                hits.push(format!("{rel}: `{token}`"));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "the retired intrinsic vocabulary survives in compiler src:\n{}",
        hits.join("\n")
    );
    assert!(
        !compiler.join("keyed/native.rs").exists() && compiler.join("keyed/intrinsic.rs").is_file(),
        "the lowering view lives in `keyed/intrinsic.rs`"
    );
    let mut table_defs = Vec::new();
    for path in rs_files(&compiler) {
        let rel = path
            .strip_prefix(&compiler)
            .expect("under compiler src")
            .to_string_lossy()
            .replace('\\', "/");
        let code = code_only(&std::fs::read_to_string(&path).expect("read compiler file"));
        if code.contains("struct IntrinsicTable") {
            table_defs.push(rel);
        }
    }
    assert_eq!(
        table_defs,
        vec!["keyed/intrinsic.rs".to_string()],
        "the compiler IntrinsicTable lowering view is defined once"
    );
    let intrinsic_src = comment_free(
        &std::fs::read_to_string(compiler.join("keyed/intrinsic.rs"))
            .expect("read keyed/intrinsic.rs"),
    );
    for token in [
        "rut_runtime_",
        "capture_stacktrace",
        "trace_len",
        "stacktrace.rut",
        "weak.rut",
        "reflect.rut",
        "codec.rut",
        "launcher.rut",
    ] {
        assert!(
            !intrinsic_src.contains(token),
            "keyed/intrinsic.rs duplicates ABI catalog data: `{token}`"
        );
    }
    // The lowering lane names runtime exports only through the ABI rows.
    for rel in ["wasm/lower.rs", "keyed/intrinsic.rs"] {
        let text = std::fs::read_to_string(compiler.join(rel)).expect("read compiler file");
        let text = comment_free(&text);
        for row in rut_abi::runtime::IntrinsicTable::get().rows() {
            let Some(export) = row.runtime_export() else {
                continue;
            };
            assert!(
                !text.contains(export),
                "{rel} duplicates the ABI intrinsic runtime export `{export}`"
            );
        }
    }
}

/// The no-destructor law: the compiler carries no marker, context,
/// per-type dispatch row, stage or wasm target for user teardown, and
/// the linked program has no such field. Comments count.
#[test]
fn compiler_carries_no_teardown_plumbing() {
    let compiler = crate_src("rut-compiler");
    let tokens: [(&str, &str); 9] = [
        ("Disposal", "Context"),
        ("DIS", "POSAL"),
        ("MARKER_DIS", "POSAL"),
        ("disposal_", "impls"),
        ("set_", "disposal"),
        ("validate_", "markers"),
        ("refuse_", "disposal_call"),
        ("TableTarget::", "Disposal"),
        ("DispatchRows.", "disposals"),
    ];
    let mut hits = Vec::new();
    for path in rs_files(&compiler) {
        let rel = path
            .strip_prefix(&compiler)
            .expect("under compiler src")
            .to_string_lossy()
            .replace('\\', "/");
        let text = std::fs::read_to_string(&path).expect("read compiler file");
        for (a, b) in tokens {
            let token = format!("{a}{b}");
            if text.contains(&token) {
                hits.push(format!("{rel}: `{token}`"));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "the compiler holds no retired teardown plumbing:\n{}",
        hits.join("\n")
    );
    let link = code_only(
        &std::fs::read_to_string(compiler.join("link/mod.rs")).expect("read link/mod.rs"),
    );
    let start = link.find("struct Linked").expect("Linked struct");
    let body = &link[start..];
    let end = body.find('}').expect("Linked body end");
    assert!(
        !body[..end].contains("disposal"),
        "the linked program carries no teardown field"
    );
}
