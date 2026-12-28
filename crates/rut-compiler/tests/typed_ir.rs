//! Phase 2's source gate over the recorder's `Kind` rows: every
//! inventory variant is constructed by the body walk.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

#[allow(clippy::while_let_on_iterator)] // the scanner mutates its peekable in the body
fn code_only(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '/' && chars.peek() == Some(&'/') {
            while let Some(n) = chars.next() {
                if n == '\n' {
                    out.push('\n');
                    break;
                }
            }
        } else if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            let mut depth = 1usize;
            while let Some(n) = chars.next() {
                if n == '/' && chars.peek() == Some(&'*') {
                    chars.next();
                    depth += 1;
                } else if n == '*' && chars.peek() == Some(&'/') {
                    chars.next();
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
        } else if c == '"' {
            chars.next();
            while let Some(n) = chars.next() {
                if n == '\\' {
                    let _ = chars.next();
                    continue;
                }
                if n == '"' {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn kind_variants(ir_code: &str) -> BTreeSet<String> {
    let at = ir_code
        .find("pub(crate) enum Kind {")
        .expect("Kind enum present");
    let open = ir_code[at..].find('{').unwrap() + at;
    let bytes = ir_code.as_bytes();
    let mut depth = 0usize;
    let mut close = open;
    while close < bytes.len() {
        match bytes[close] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        close += 1;
    }
    let body = &ir_code[open + 1..close];
    let mut out = BTreeSet::new();
    for line in body.lines() {
        let line = line.trim();
        let name: String = line
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if name.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
            out.insert(name);
        }
    }
    out
}

fn rs_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).expect("read dir") {
            let path = entry.expect("entry").path();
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

#[test]
fn every_inventory_row_is_recorded_by_the_walk() {
    let src = root().join("src");
    let ir_code = code_only(&std::fs::read_to_string(src.join("typed/ir.rs")).expect("ir"));
    let variants = kind_variants(&ir_code);
    let mut all_body = String::new();
    for file in rs_files(&src.join("pkg/body")) {
        all_body.push_str(&code_only(
            &std::fs::read_to_string(&file).expect("read body file"),
        ));
        all_body.push('\n');
    }
    let mut missing = Vec::new();
    for v in &variants {
        if v == "RuntimeIntrinsic" {
            continue;
        }
        let needle = format!("Kind::{v}");
        if !all_body.contains(&needle) {
            missing.push(v.clone());
        }
    }
    assert!(
        missing.is_empty(),
        "these Kind rows have no Recorder construction in pkg/body: {missing:?}"
    );
    assert!(variants.contains("Assert"), "the Assert row is recorded");
    let placement =
        code_only(&std::fs::read_to_string(src.join("typed/placement.rs")).expect("placement"));
    assert!(
        placement.contains("Kind::RuntimeIntrinsic"),
        "the runtime intrinsic row is constructed by the placement pass"
    );
}
