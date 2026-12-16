//! The one-stack law's mechanical gate: the register-file pool stays
//! dead, and the threaded call family never answers `Flow::Next` — a
//! crossing may relocate the one stack, and only `Redispatch` re-derives
//! the register base. Prose cannot erode either invisibly.

use std::path::{Path, PathBuf};

/// The retired register-file pool tokens: none may appear in prod text.
const FORBIDDEN: [&str; 3] = ["reg_pool", "take_regs", "put_regs"];

/// Every `.rs` file under `root`.
fn rs_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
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

/// Every `.rs` file under `crates/rut-vm/src`.
fn src_files() -> Vec<PathBuf> {
    rs_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"))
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
fn the_register_file_pool_stays_dead() {
    let files = src_files();
    assert!(
        files.len() > 40,
        "the walk found the rut-vm src tree: {:?}",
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
        "the one-stack gate found retired register-file pool tokens:\n{}",
        hits.join("\n")
    );
}

#[test]
fn the_threaded_call_family_never_answers_next() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/engine/threaded/call.rs");
    let text = std::fs::read_to_string(&path).expect("read threaded call.rs");
    let stripped = strip(&text);
    let mut seen = std::collections::BTreeSet::new();
    let mut hits: Vec<String> = Vec::new();
    for segment in stripped.split("pub(super) unsafe fn ").skip(1) {
        let name: String = segment
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if !matches!(
            name.as_str(),
            "t_call" | "t_call_i" | "t_call_fn" | "t_call_nat"
        ) {
            continue;
        }
        seen.insert(name.clone());
        if !segment.contains("Flow::Redispatch") {
            hits.push(format!(
                "{}: {name} never answers Flow::Redispatch",
                path.display()
            ));
        }
        if segment.contains("Flow::Next(") {
            hits.push(format!(
                "{}: {name} still answers Flow::Next(",
                path.display()
            ));
        }
    }
    for expected in ["t_call", "t_call_i", "t_call_fn", "t_call_nat"] {
        if !seen.contains(expected) {
            hits.push(format!(
                "{}: missing call-family body {expected}",
                path.display()
            ));
        }
    }
    assert!(
        hits.is_empty(),
        "the one-stack gate found crossing bodies that can reuse a relocated register window:\n{}",
        hits.join("\n")
    );
}

/// The one-op-body law's own gate: the second executor (the match
/// interpreter and its bail bridge) is gone, and no prod token may
/// resurrect it in either crate.
#[test]
fn the_second_engine_stays_dead() {
    let engine = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/engine");
    for retired in ["step.rs", "run.rs", "ops"] {
        let path = engine.join(retired);
        assert!(
            !path.exists(),
            "the one-op-body gate found a retired engine path: {}",
            path.display()
        );
    }

    const RETIRED: [&str; 4] = ["T_SLOW", "ThreadOut", "Bail", "step_one"];
    let mut hits: Vec<String> = Vec::new();
    for crate_name in ["rut-vm", "rut-vm-threaded"] {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join(crate_name)
            .join("src");
        let files = rs_files(&root);
        assert!(
            !files.is_empty(),
            "the walk found the {crate_name} src tree: {}",
            root.display()
        );
        for file in files {
            let text = std::fs::read_to_string(&file).expect("read src file");
            let stripped = strip(&text);
            for token in RETIRED {
                if stripped.contains(token) {
                    hits.push(format!("{}: {token}", file.display()));
                }
            }
        }
    }
    assert!(
        hits.is_empty(),
        "the one-op-body gate found retired bail/interpreter tokens:\n{}",
        hits.join("\n")
    );
}
