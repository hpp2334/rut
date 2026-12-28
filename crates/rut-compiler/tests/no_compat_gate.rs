//! The no-backward-compatibility law's mechanical gate: the repository
//! promises compatibility with no earlier version, name, layout, format,
//! API, wire field or behaviour. This walks every production source
//! tree (`crates/*/src`, `pkgs/*/rut/src`, `pkgs/*/host/src` and
//! `integrations/**/src`) — plus the fixture `src/` trees a test mounts
//! as packages — and fails naming file:line on the deleted compatibility
//! vocabulary and on the retired `deprecated` symbol-wire key.
//!
//! Fixture identifiers are not compatibility behaviour: the allowlist
//! names only the host-row fixtures whose `legacy_ping` row stays.

use std::path::{Path, PathBuf};

/// The fixture files whose `legacy_ping` identifier is a host-row
/// fixture, not compatibility behaviour. Workspace-relative, `/`-split.
const FIXTURE_IDENTIFIERS: [&str; 1] =
    ["crates/rut-testkit/tests/data/provider-fixtures/myhost/src/index.rut"];

/// The compatibility vocabulary and shapes: lowercased substrings
/// checked against every walked file's text (comments and strings
/// included — a comment keeping an old name alive is a compatibility
/// lane). `legacy` covers `cleanup_legacy`, `legacy_unpack` and
/// `legacy unpack`.
const FORBIDDEN: [&str; 12] = [
    "legacy",
    "cleanupremoved",
    "cleanupleft",
    "kept for older clients",
    "old name kept",
    "compat alias",
    "compat shim",
    "backward compat",
    "backwards compat",
    "backward-compat",
    "backwards-compat",
    "deprecated:",
];

/// The `deprecated` key as a serialized field name on the symbol wire.
const DEPRECATED_KEY_PATTERNS: [&str; 2] = ["\"deprecated\"", "'deprecated'"];

/// The workspace root: this crate sits two levels down.
fn workspace_root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::canonicalize(&root).expect("workspace root")
}

/// Directories never read: build artifacts, dependencies, generated
/// packages, the built book.
fn skipped(name: &str) -> bool {
    matches!(
        name,
        "node_modules" | "target" | "out" | "bin" | "pkg" | "dist-smoke" | "book" | ".git"
    )
}

/// Recursively collect every file under a `src/` directory.
fn collect_src_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.is_file() {
                out.push(path);
            }
        }
    }
}

/// Discover every `src/` directory under the walked roots, recursing
/// into a crate/package/integration tree until it finds one, and
/// skipping build and dependency directories.
fn find_src_dirs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if skipped(&name) {
            continue;
        }
        if name == "src" {
            collect_src_files(&path, out);
        } else {
            find_src_dirs(&path, out);
        }
    }
}

/// Every source file under the walked trees, path-sorted.
fn source_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for base in ["crates", "pkgs", "integrations"] {
        let dir = root.join(base);
        if dir.is_dir() {
            find_src_dirs(&dir, &mut out);
        }
    }
    out.sort();
    out
}

#[test]
fn the_no_backward_compatibility_law_holds() {
    let root = workspace_root();
    assert!(
        FIXTURE_IDENTIFIERS
            .iter()
            .any(|fixture| root.join(fixture).is_file()),
        "the fixture allowlist names no live host-row fixture home"
    );
    let files = source_files(&root);
    assert!(
        files.len() > 150,
        "the walk found the repository's source trees: {}",
        files.len()
    );
    let mut failures: Vec<String> = Vec::new();
    for file in &files {
        let rel = file
            .strip_prefix(&root)
            .expect("file under the workspace root")
            .to_string_lossy()
            .replace('\\', "/");
        if FIXTURE_IDENTIFIERS.contains(&rel.as_str()) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(file) else {
            continue; // binary or non-UTF-8 fixture; no source text to police
        };
        // `wasmtime::WasmFeatures::LEGACY_EXCEPTIONS` is the engine's
        // feature-off switch (a dependency API name, not a lane here).
        let masked = text.replace(
            "WasmFeatures::LEGACY_EXCEPTIONS",
            "WasmFeatures::               ",
        );
        let lower = masked.to_ascii_lowercase();
        for pattern in FORBIDDEN {
            let mut from = 0;
            while let Some(off) = lower[from..].find(pattern) {
                let at = from + off;
                let line = text[..at].matches('\n').count() + 1;
                failures.push(format!(
                    "{rel}:{line}: compatibility vocabulary `{pattern}`"
                ));
                from = at + pattern.len();
            }
        }
        for pattern in DEPRECATED_KEY_PATTERNS {
            let mut from = 0;
            while let Some(off) = lower[from..].find(pattern) {
                let at = from + off;
                let line = text[..at].matches('\n').count() + 1;
                failures.push(format!(
                    "{rel}:{line}: the retired symbol-wire `deprecated` key"
                ));
                from = at + pattern.len();
            }
        }
    }
    assert!(
        failures.is_empty(),
        "the no-backward-compatibility law: delete the compatibility lane \
         (an old input, name, layout, format or wire field is absent or an error):\n{}",
        failures.join("\n")
    );
}
