//! The one-way interner law's mechanical gate: text may enter the
//! interner (`intern`/`lookup`), but no prod code in the compiler, the
//! engine, the IR or the LSP may read a name back out of an id, and no
//! name's spelling may be inspected as structure. The gate walks the
//! four src trees, strips comments, and refuses the shapes this plan
//! killed. The dependency line and the phase's API are the compile-time
//! half; this is the token half — prose changes cannot erode the law
//! invisibly.

use std::path::{Path, PathBuf};

/// The reverse-door and spelled-structure shapes: none may appear in
/// prod text after the last door is gone.
const FORBIDDEN: [&str; 10] = [
    "interner.name(",
    ".names()",
    "sym::text(",
    ".contains('<')",
    ".split_once('<')",
    ".starts_with('(')",
    ".strip_prefix('?')",
    ".strip_prefix(\"Future<\")",
    "\"#{\"",
    ".starts_with('#')",
];

/// Every `.rs` file under one of the four src trees.
fn src_files() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf();
    let mut out = Vec::new();
    for crate_name in ["rut-compiler", "rut-vm", "rut-ir", "rut-lsp"] {
        let start = root.join("crates").join(crate_name).join("src");
        let mut stack = vec![start];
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
    }
    out.sort();
    out
}

/// Strip line comments and block comments — everything left is prod
/// text. String literal content stays: a forbidden token inside a
/// literal would be a real hit.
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

#[test]
fn the_one_way_interner_law_holds() {
    let files = src_files();
    assert!(
        files.len() > 40,
        "the walk found the four crate trees: {:?}",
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
        "the one-way gate found reverse-door/spelled-structure shapes:\n{}",
        hits.join("\n")
    );
}
