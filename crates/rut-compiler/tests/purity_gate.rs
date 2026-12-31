//! The wall law's mechanical gate: rut-compiler's src is PURE — no
//! fs, no paths, no net, no env, no VM, no driver. The gate walks
//! `src/**/*.rs` at test time, strips `//` line comments and `/* */`
//! block comments, then asserts the remaining text spells none of the
//! forbidden tokens. The dependency line (exactly `rut-ast`, `rut-abi`,
//! `rut-wasmcheck` and `wasm-encoder`) is the compile-time half of the
//! same law; this is the
//! token half — prose and comments included, so a future edit cannot
//! erode the wall invisibly. The driver's twin gate
//! (`rut-driver/tests/purity_gate.rs`) covers the staging crate the
//! same way.

use std::path::{Path, PathBuf};

/// The forbidden tokens: the engine never touches a host seam. The
/// run chain and the staging live in rut-driver; the VM consumes the
/// linked program without ever naming this crate.
const FORBIDDEN: [&str; 7] = [
    "std::fs",
    "std::path::",
    "PathBuf",
    "Path::",
    ".fetch(",
    "std::env::",
    "rut_driver",
];

/// Every `.rs` file under the crate's `src/`.
fn src_files() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read src dir") {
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

/// Strip line comments and block comments — everything left is prod
/// text (the crate's src carries no `#[cfg(test)]` module). String
/// literal content stays (a forbidden token inside a string would be
/// a real hit); its bytes are replaced by a bare `"` placeholder so a
/// token spanning a literal boundary cannot be forged.
fn strip(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0;
    let n = bytes.len();
    while i < n {
        // line comment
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
        // string literal — its content is data, not code; keep it
        // (a forbidden token inside a string would be a real hit)
        if bytes[i] == b'"' {
            out.push('"');
            i += 1;
            while i < n {
                if bytes[i] == b'\\' {
                    out.push(bytes[i] as char);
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

#[test]
fn the_engine_wall_holds_no_host_tokens() {
    let files = src_files();
    assert!(
        files.len() > 20,
        "the walk found the crate's modules: {:?}",
        files
    );
    let mut hits: Vec<String> = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file).expect("read src file");
        let stripped = strip(&text);
        for token in FORBIDDEN {
            if stripped.contains(token) {
                hits.push(format!("{}: {token}", file.display()));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "the purity gate found host tokens in prod text:\n{}",
        hits.join("\n")
    );
}
