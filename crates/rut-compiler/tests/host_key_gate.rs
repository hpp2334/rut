//! The unified-host-key law's mechanical source gate: host identity is
//! the structured `HostKey { spec, module, name }`; no production code
//! may recover the retired string registration keys or the
//! `FuncCode.host` overload. The walk strips comments and refuses:
//!
//! - any `starts_with("reflect_")` special case;
//! - any string literal carrying the retired `builtin::` prefix;
//! - any `::` host-key `format!`/`split`/`push_str` composition;
//! - any `FuncCode`-style `host:` field / literal.
//!
//! The source trees walked are the engine crates and the package halves
//! (host crates + pure-rut package sources).

use std::path::{Path, PathBuf};

/// The workspace root (this test lives two levels under it).
fn workspace_root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::canonicalize(&root).expect("workspace root")
}

/// Every `.rs` file under a directory tree.
fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            rs_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Every source file under one `src/` tree (Rust and rut source).
fn src_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            src_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs" || e == "rut") {
            out.push(path);
        }
    }
}

fn walked_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for crate_name in ["rut-compiler", "rut-driver"] {
        rs_files(&root.join("crates").join(crate_name).join("src"), &mut out);
    }
    for pkg in ["ink", "http", "flow", "json", "sse"] {
        src_files(
            &root.join("pkgs").join(pkg).join("host").join("src"),
            &mut out,
        );
        src_files(
            &root.join("pkgs").join(pkg).join("rut").join("src"),
            &mut out,
        );
    }
    out.sort();
    out
}

/// Strip line and block comments, preserving string literals (a
/// forbidden token inside a literal is the real hit the gate wants).
fn strip(text: &str) -> String {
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
                    out.push('\\');
                    if i + 1 < n {
                        out.push(bytes[i + 1] as char);
                    }
                    i += 2;
                    continue;
                }
                let c = text[i..].chars().next().unwrap();
                out.push(c);
                i += c.len_utf8();
                if c == '"' {
                    break;
                }
            }
            continue;
        }
        let c = text[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// String literal contents in stripped source.
fn literals(code: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = code.as_bytes();
    let mut i = 0;
    let n = bytes.len();
    while i < n {
        if bytes[i] != b'"' {
            i += 1;
            continue;
        }
        i += 1;
        let mut lit = String::new();
        while i < n {
            if bytes[i] == b'\\' {
                if i + 1 < n {
                    lit.push(bytes[i + 1] as char);
                }
                i += 2;
                continue;
            }
            let c = code[i..].chars().next().unwrap();
            i += c.len_utf8();
            if c == '"' {
                break;
            }
            lit.push(c);
        }
        out.push(lit);
    }
    out
}

#[test]
fn the_host_key_law_holds_in_source() {
    let root = workspace_root();
    let files = walked_files(&root);
    assert!(
        files.len() > 100,
        "the walk found the engine and package source trees: {}",
        files.len()
    );
    let mut hits: Vec<String> = Vec::new();
    for file in &files {
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        let code = strip(&text);
        let rel = file
            .strip_prefix(&root)
            .expect("file under workspace root")
            .to_string_lossy()
            .replace('\\', "/");
        if code.contains("starts_with(\"reflect_\")") {
            hits.push(format!("{rel}: `starts_with(\"reflect_\")` special case"));
        }
        if code.contains("\"builtin::") {
            hits.push(format!("{rel}: `builtin::` registration literal"));
        }
        for token in [".split(\"::\")", ".split_once(\"::\")", "push_str(\"::\")"] {
            if code.contains(token) {
                hits.push(format!("{rel}: `::` host-key composition `{token}`"));
            }
        }
        if rel.ends_with(".rs") {
            for lit in literals(&code) {
                if lit.starts_with('{') && lit.contains("::") {
                    hits.push(format!("{rel}: `::` host-key format literal `{lit}`"));
                }
            }
        }
        if (code.contains("pub host:") || code.contains("pub host :"))
            && rel != "crates/rut-driver/src/package/manifest/data.rs"
        {
            hits.push(format!("{rel}: `FuncCode.host` field"));
        }
        if code.contains("host: Some(") || code.contains("host: None") {
            hits.push(format!("{rel}: `FuncCode.host` literal"));
        }
    }
    assert!(
        hits.is_empty(),
        "the host-key source gate found retired shapes:\n{}",
        hits.join("\n")
    );
}
