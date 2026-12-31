//! Source-shape gate for `rut-abi`: four one-way seams with a root-path facade.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn src_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn collect_files(root: &Path, dir: &Path, out: &mut BTreeSet<String>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
        .map(|entry| entry.expect("dir entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_files(root, &path, out);
        } else {
            let rel = path.strip_prefix(root).expect("under src");
            out.insert(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

fn source_files() -> Vec<(String, String)> {
    let root = src_root();
    let mut rels = BTreeSet::new();
    collect_files(&root, &root, &mut rels);
    rels.into_iter()
        .filter(|rel| rel.ends_with(".rs"))
        .map(|rel| {
            let text = fs::read_to_string(root.join(&rel))
                .unwrap_or_else(|e| panic!("read src/{rel}: {e}"));
            (rel, text)
        })
        .collect()
}

fn line_of(text: &str, needle: &str) -> Option<usize> {
    text.lines()
        .position(|line| line.contains(needle))
        .map(|i| i + 1)
}

#[test]
fn src_layout_is_the_four_seams() {
    let root = src_root();
    let mut actual = BTreeSet::new();
    collect_files(&root, &root, &mut actual);
    let expected: BTreeSet<String> = [
        "lib.rs",
        "wire/mod.rs",
        "wire/hash.rs",
        "wire/sig.rs",
        "wire/shape.rs",
        "wire/packet.rs",
        "guest/mod.rs",
        "guest/layout.rs",
        "guest/static_data.rs",
        "guest/thunks.rs",
        "runtime/mod.rs",
        "runtime/intrinsic.rs",
        "runtime/values.rs",
        "provider_abi/mod.rs",
        "provider_abi/provider.rs",
        "provider_abi/capabilities.rs",
        "provider_abi/refs.rs",
    ]
    .iter()
    .map(|rel| (*rel).to_owned())
    .collect();
    assert_eq!(
        actual, expected,
        "rut-abi src layout must be exactly the four seam directories plus lib.rs"
    );
    for old in [
        "features.rs",
        "hash.rs",
        "sig.rs",
        "shape.rs",
        "packet.rs",
        "layout.rs",
        "static_data.rs",
        "thunks.rs",
        "provider.rs",
        "capabilities.rs",
        "refs.rs",
    ] {
        assert!(
            !root.join(old).exists(),
            "old flat source file must be absent: src/{old}"
        );
    }
}

#[test]
fn lib_rs_is_a_private_seam_facade() {
    let lib = fs::read_to_string(src_root().join("lib.rs")).expect("read src/lib.rs");
    let lines: Vec<&str> = lib.lines().map(str::trim).collect();
    for expected in [
        "mod wire;",
        "mod guest;",
        "mod provider_abi;",
        "pub mod runtime;",
    ] {
        assert!(
            lines.contains(&expected),
            "lib.rs must declare `{expected}`"
        );
    }
    for expected in [
        "pub use wire::{hash, packet, shape, sig};",
        "pub use guest::{layout, static_data, thunks};",
        "pub use provider_abi::{capabilities, provider};",
        "pub use provider_abi::refs;",
    ] {
        assert!(
            lines.contains(&expected),
            "lib.rs must expose its root module path with `{expected}`"
        );
    }
    let refs_pos = lines
        .iter()
        .position(|line| *line == "pub use provider_abi::refs;")
        .expect("root refs re-export");
    assert_eq!(
        lines[refs_pos - 1],
        "#[cfg(feature = \"alloc\")]",
        "root refs re-export must stay behind cfg(feature = \"alloc\")"
    );
    for forbidden in [
        "pub mod wire;",
        "pub mod guest;",
        "pub mod provider_abi;",
        "pub mod wire {",
        "pub mod guest {",
        "pub mod provider_abi {",
    ] {
        assert!(
            !lines.iter().any(|line| line.starts_with(forbidden)),
            "lib.rs must keep `{forbidden}` private"
        );
    }
    assert!(
        !lines.iter().any(|line| line.starts_with("pub use crate::")),
        "lib.rs must not expose crate-internal seam paths"
    );
}

fn first_crate_segment(rest: &str) -> &str {
    rest.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .next()
        .unwrap_or("")
}

#[test]
fn seam_imports_are_one_way() {
    for (rel, text) in source_files() {
        let seam = rel.split('/').next().unwrap_or(&rel);
        for (idx, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            let Some(rest) = trimmed
                .strip_prefix("use crate::")
                .or_else(|| trimmed.strip_prefix("pub use crate::"))
            else {
                continue;
            };
            let seg = first_crate_segment(rest);
            let allowed = match seam {
                "wire" => false,
                "guest" => matches!(seg, "wire" | "guest"),
                "runtime" => matches!(seg, "wire" | "runtime"),
                "provider_abi" => matches!(seg, "wire" | "provider_abi"),
                "lib.rs" => true,
                _ => true,
            };
            assert!(
                allowed,
                "{rel}:{}: forbidden cross-seam import `crate::{seg}`",
                idx + 1
            );
        }
    }
}

const DELETED_SYMBOLS: &[&str] = &[
    "NAT_LOWERING",
    "nat_lowering",
    "NatLowering",
    "FLOAT_OPS",
    "ACCESSORS",
    "THUNK_SIGS",
    "POLL_FN",
    "WASM_TARGET_FEATURES",
    "COMMON_RUSTC_FLAGS",
    "IMPORT_MEMORY_FLAGS",
    "RUNTIME_LINK_FLAGS",
    "PROVIDER_LINK_FLAGS",
    "validate_static_data",
    "validate_static_header",
    "validate_wasm_result_block",
    "PROVIDER_EXPORTS",
    "is_rut_provider_api_export",
];

#[test]
fn deleted_symbols_are_absent_from_src() {
    for (rel, text) in source_files() {
        for symbol in DELETED_SYMBOLS {
            if let Some(line) = line_of(&text, symbol) {
                panic!("{rel}:{line}: deleted symbol `{symbol}` reappeared in src");
            }
        }
    }
}

#[test]
fn src_has_no_test_code() {
    for (rel, text) in source_files() {
        for needle in ["#[cfg(test)]", "#[test]"] {
            if let Some(line) = line_of(&text, needle) {
                panic!("{rel}:{line}: test-only marker `{needle}` in production source");
            }
        }
    }
}
