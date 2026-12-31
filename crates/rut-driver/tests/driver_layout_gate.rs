//! The driver's final layout gate: the staged-pipeline module graph is a
//! source contract. This walks `src/**/*.rs` at test time, strips comments
//! and string/char literals, and pins the required files, the absent old
//! paths, the stage owners' vocabulary, and the one-provider-file home.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Required files under `src/` — the one owner per stage.
const REQUIRED_FILES: [&str; 15] = [
    "key.rs",
    "jsonc.rs",
    "package/manifest/mod.rs",
    "package/lock.rs",
    "package/identity.rs",
    "package/files.rs",
    "package/module.rs",
    "package/provider_files.rs",
    "bundle/entry.rs",
    "bundle/zip.rs",
    "bundle/srczip.rs",
    "bundle/load.rs",
    "pack/tree.rs",
    "run/mod.rs",
    "program.rs",
];

/// Old paths that are deleted, never aliased.
const ABSENT_PATHS: [&str; 5] = [
    "bundle/manifest",
    "bundle/identity.rs",
    "bundle/files.rs",
    "package/manifest/expect.rs",
    "run/mount.rs",
];

/// Forbidden vocabulary in driver production source.
const ABSENT_TOKENS: [&str; 7] = [
    "fn normalize",
    "fn join",
    "bundle::manifest",
    "run::stage_srczip",
    "pub struct StagedPkg",
    "pub struct Compiled ",
    "normalize_key",
];

/// The two required type homes/names.
const REQUIRED_TOKENS: [(&str, &str); 2] = [
    ("pub struct CompiledRun", "run/mod.rs"),
    ("pub struct Key", "key.rs"),
];

/// The provider-file home's definitions — each occurs only in
/// `package/provider_files.rs`.
const PROVIDER_TOKENS: [&str; 4] = [
    "fn provider_files_from_entries",
    "fn validate_provider_files",
    "fn is_provider_channel_path",
    "struct ProviderFileRecord",
];

fn crate_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Every `.rs` file under `dir`, keyed by its `/`-separated relative path.
fn rs_files(dir: &Path, base: &Path) -> BTreeMap<String, PathBuf> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(at) = stack.pop() {
        for entry in std::fs::read_dir(&at).expect("read source dir") {
            let entry = entry.expect("source dir entry");
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let rel = path
                    .strip_prefix(base)
                    .expect("path under base")
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(rel, path);
            }
        }
    }
    out
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Strip line/block comments, raw/normal string literals, and char
/// literals — leaves production code tokens only (same discipline as
/// `purity_gate.rs`, plus literal contents are dropped so prose data
/// cannot shadow or fake a token).
fn strip(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    while i < n {
        // line comment — keep the newline for token separation
        if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'/' {
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // block comment (nested, like rustc)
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
        // raw string: r"..." / r#"..."# / br#"..."#
        let raw_start = if bytes[i] == b'r' && (i == 0 || !is_ident_byte(bytes[i - 1])) {
            Some(i)
        } else if bytes[i] == b'b'
            && i + 1 < n
            && bytes[i + 1] == b'r'
            && (i == 0 || !is_ident_byte(bytes[i - 1]))
        {
            Some(i + 1)
        } else {
            None
        };
        if let Some(r) = raw_start {
            let mut j = r + 1;
            let mut hashes = 0;
            while j < n && bytes[j] == b'#' {
                hashes += 1;
                j += 1;
            }
            if j < n && bytes[j] == b'"' {
                j += 1;
                'raw: while j < n {
                    if bytes[j] == b'"' {
                        let mut k = 0;
                        while k < hashes && j + 1 + k < n && bytes[j + 1 + k] == b'#' {
                            k += 1;
                        }
                        if k == hashes {
                            j += 1 + hashes;
                            break 'raw;
                        }
                    }
                    j += 1;
                }
                i = j;
                out.push_str("\"\"");
                continue;
            }
        }
        // normal string literal — its content is data, not a token
        if bytes[i] == b'"' {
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
            out.push_str("\"\"");
            continue;
        }
        // char literal — only when a closing quote is actually present
        // (so lifetimes like `'a` stay code)
        if bytes[i] == b'\'' && i + 1 < n {
            let single = i + 2 < n && bytes[i + 2] == b'\'';
            let escaped =
                bytes[i + 1] == b'\\' && (i + 3..(i + 12).min(n)).any(|j| bytes[j] == b'\'');
            let mut utf8_end = None;
            if !single && !escaped && bytes[i + 1] >= 0x80 {
                let ch = text[i + 1..].chars().next().expect("utf-8 char");
                let end = i + 1 + ch.len_utf8();
                if end < n && bytes[end] == b'\'' {
                    utf8_end = Some(end + 1);
                }
            }
            if single {
                i += 3;
                out.push_str("' '");
                continue;
            }
            if escaped {
                let mut j = i + 2;
                while j < n && bytes[j] != b'\'' {
                    j += 1;
                }
                if j + 1 < n {
                    i = j + 1;
                    out.push_str("' '");
                    continue;
                }
            }
            if let Some(end) = utf8_end {
                i = end;
                out.push_str("' '");
                continue;
            }
        }
        let c = text[i..].chars().next().expect("char at index");
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// The driver's stripped source, keyed by relative path.
fn driver_src() -> BTreeMap<String, String> {
    let root = crate_root().join("src");
    rs_files(&root, &root)
        .into_iter()
        .map(|(rel, path)| {
            let text = std::fs::read_to_string(&path).expect("read source file");
            (rel, strip(&text))
        })
        .collect()
}

fn hits<'a>(files: &'a BTreeMap<String, String>, token: &str) -> Vec<&'a str> {
    files
        .iter()
        .filter(|(_, text)| text.contains(token))
        .map(|(rel, _)| rel.as_str())
        .collect()
}

#[test]
fn required_files_exist_and_old_paths_are_gone() {
    let root = crate_root().join("src");
    let missing: Vec<&str> = REQUIRED_FILES
        .iter()
        .copied()
        .filter(|rel| !root.join(rel).is_file())
        .collect();
    assert!(
        missing.is_empty(),
        "the staged-pipeline module owners are required:\n{}",
        missing.join("\n")
    );
    let present: Vec<&str> = ABSENT_PATHS
        .iter()
        .copied()
        .filter(|rel| root.join(rel).exists())
        .collect();
    assert!(
        present.is_empty(),
        "old module paths must be deleted, never aliased:\n{}",
        present.join("\n")
    );
}

#[test]
fn forbidden_tokens_are_gone_and_required_types_are_present() {
    let files = driver_src();
    let mut found = Vec::new();
    for token in ABSENT_TOKENS {
        for rel in hits(&files, token) {
            found.push(format!("{rel}: {token}"));
        }
    }
    assert!(
        found.is_empty(),
        "the layout gate found forbidden driver tokens:\n{}",
        found.join("\n")
    );
    for (token, home) in REQUIRED_TOKENS {
        let at = hits(&files, token);
        assert_eq!(
            at,
            vec![home],
            "`{token}` must be defined in {home}, found in {at:?}"
        );
    }
}

#[test]
fn the_source_zip_load_is_owned_by_bundle_load() {
    let files = driver_src();
    let load = files
        .get("bundle/load.rs")
        .expect("bundle/load.rs is the load lane");
    assert!(
        load.contains("fn load_srczip"),
        "bundle/load.rs declares load_srczip"
    );
    assert!(
        load.contains("fn load_package"),
        "bundle/load.rs declares load_package"
    );
    let program = files.get("program.rs").expect("program.rs");
    assert!(
        program.contains("crate::bundle::load::load_srczip"),
        "Bundle::parse calls bundle::load::load_srczip"
    );
    assert!(
        !files.contains_key("run/mount.rs"),
        "run has no mount module"
    );
}

#[test]
fn provider_file_home_is_singular() {
    let files = driver_src();
    for token in PROVIDER_TOKENS {
        let at = hits(&files, token);
        assert_eq!(
            at,
            vec!["package/provider_files.rs"],
            "`{token}` must occur only in package/provider_files.rs, found in {at:?}"
        );
    }
}

#[test]
fn parsed_input_is_the_one_package_seam() {
    let files = driver_src();
    assert!(
        hits(&files, "struct StagedPkg").is_empty(),
        "the retired StagedPkg row is gone from the driver"
    );
    let module = files
        .get("package/module.rs")
        .expect("package/module.rs is the parsed module model");
    assert!(
        module.contains("struct ParsedModule"),
        "the package model owns the parsed module representation"
    );
    assert!(
        module.contains("impl rut_compiler::PackageInput for PackageData"),
        "the package model implements the compiler input trait"
    );
    let compiler = crate_root().join("../rut-compiler/src");
    if compiler.is_dir() {
        let compiler_files = rs_files(&compiler, &compiler);
        for path in compiler_files.values() {
            let text = std::fs::read_to_string(path).expect("read compiler source");
            let code = strip(&text);
            assert!(
                !code.contains("struct StagedPkg") && !code.contains("struct ModuleSource"),
                "the compiler defines no retired input row: {}",
                path.display()
            );
        }
        let input = std::fs::read_to_string(compiler.join("input.rs")).expect("read input.rs");
        assert!(
            strip(&input).contains("pub trait PackageInput"),
            "rut-compiler/src/input.rs defines PackageInput"
        );
    }
}
